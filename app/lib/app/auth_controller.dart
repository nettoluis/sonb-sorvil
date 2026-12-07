import 'dart:async';

import 'package:drift/drift.dart' show Value;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../core/api/client.dart';
import '../core/api/models.dart';
import '../core/auth/session.dart';
import '../core/db/database.dart';
import '../core/sync/sync_engine.dart';
import 'providers.dart';

sealed class AuthState {
  const AuthState();
}

class LoggedOut extends AuthState {
  const LoggedOut({this.serverUrl, this.notice});

  /// Last server used (prefills the login form).
  final String? serverUrl;

  /// Why we are here, e.g. "session expired".
  final String? notice;
}

class LoggedIn extends AuthState {
  const LoggedIn(this.user, this.serverUrl, {this.sessionExpired = false});
  final ApiUser user;
  final String serverUrl;

  /// The server rejected the refresh token. The app stays usable on local data;
  /// sync is paused until the user logs in again (same server and e-mail).
  final bool sessionExpired;
}

/// Shown while [LoggedIn.sessionExpired] (banner, sync indicator, settings).
const sessionExpiredMessage = 'Sessão expirada — entre de novo para sincronizar';

/// Checks another server address for the current account (overridden in tests).
final serverProbeProvider = Provider<Future<ServerProbe> Function(String rawUrl, StoredSession session)>(
  (ref) => probeServer,
);

enum ServerChange {
  /// Same account there: new address saved, session and local data kept.
  changed,

  /// Another account answers there: only logout + wipe can switch to it.
  otherAccount,

  /// That server rejected the session (unknown there, or expired).
  notRecognized,
}

class AuthController extends Notifier<AuthState> {
  @override
  AuthState build() {
    final boot = ref.read(bootstrapProvider);
    final s = boot.session;
    return s != null
        ? LoggedIn(s.user, s.serverUrl, sessionExpired: s.expired)
        : LoggedOut(serverUrl: boot.lastServerUrl);
  }

  String? get serverUrl => switch (state) {
    LoggedIn s => s.serverUrl,
    LoggedOut s => s.serverUrl,
  };

  Future<void> login({required String serverUrl, required String email, required String password}) async {
    final base = normalizeServerUrl(serverUrl) ?? (throw const ApiException(ApiErrorKind.badUrl));
    final resp = await ref.read(authApiFactoryProvider)(base).login(email: email.trim(), password: password);
    await _establish(base, resp);
  }

  Future<void> register({
    required String serverUrl,
    required String email,
    required String password,
    required String displayName,
    String? inviteCode,
  }) async {
    final base = normalizeServerUrl(serverUrl) ?? (throw const ApiException(ApiErrorKind.badUrl));
    final resp = await ref
        .read(authApiFactoryProvider)(base)
        .register(
          email: email.trim(),
          password: password,
          displayName: displayName.trim(),
          inviteCode: inviteCode?.trim(),
        );
    await _establish(base, resp);
  }

  Future<void> _establish(String base, AuthResponse resp) async {
    final db = ref.read(databaseProvider);
    final owner = (await db.getSyncState()).ownerUserId;
    if (owner != resp.user.id) {
      // Never mix accounts. Also covers owner == null (after logout), in case a
      // sync that was in flight during the logout wrote rows after the wipe.
      // Re-login as the same user (expired session) keeps unsynced local data.
      await wipeLocalData(db);
    }
    await db.updateSyncState(SyncStateCompanion(ownerUserId: Value(resp.user.id)));
    await ref
        .read(sessionHolderProvider)
        .save(
          StoredSession(
            user: resp.user,
            serverUrl: base,
            accessToken: resp.accessToken,
            refreshToken: resp.refreshToken,
          ),
        );
    await ref.read(tokenStoreProvider).writeServerUrl(base);
    state = LoggedIn(resp.user, base);
  }

  /// "Mudar endereço do servidor" (a LAN server's IP changes with DHCP): checks
  /// the new address (`/health`, then `/v1/me` with the current tokens, refreshed
  /// there if needed). Same account: saves the new URL and keeps the session and
  /// the local data. Otherwise nothing changes and the caller decides. Throws
  /// [ApiException] for an invalid or unreachable address.
  Future<({ServerChange result, String baseUrl})> changeServerAddress(String rawUrl) async {
    final holder = ref.read(sessionHolderProvider);
    final current = holder.current;
    if (state is! LoggedIn || current == null) throw StateError('not logged in');
    final probe = await ref.read(serverProbeProvider)(rawUrl, current);
    final user = probe.user;
    if (user == null) return (result: ServerChange.notRecognized, baseUrl: probe.baseUrl);
    if (user.id != current.user.id) return (result: ServerChange.otherAccount, baseUrl: probe.baseUrl);

    final latest = holder.current;
    if (latest == null || latest.user.id != user.id) throw const ApiException(ApiErrorKind.cancelled);
    // A refresh there rotated the tokens (the old refresh token is now revoked).
    final rotated = probe.session.refreshToken != current.refreshToken;
    final tokens = rotated ? probe.session : latest;
    await holder.save(
      StoredSession(
        user: user,
        serverUrl: probe.baseUrl,
        accessToken: tokens.accessToken,
        refreshToken: tokens.refreshToken,
      ),
    );
    await ref.read(tokenStoreProvider).writeServerUrl(probe.baseUrl);
    state = LoggedIn(user, probe.baseUrl);
    return (result: ServerChange.changed, baseUrl: probe.baseUrl);
  }

  /// Use [baseUrl] from now on, but log in again there first (the session was
  /// not recognized, or already expired). Local data stays; logging in as the
  /// same account keeps it, another account wipes it (owner guard).
  Future<void> reloginAt(String baseUrl) async {
    final s = state;
    final holder = ref.read(sessionHolderProvider);
    final current = holder.current;
    if (s is! LoggedIn || current == null) return;
    await holder.save(current.withServer(baseUrl).markExpired());
    state = LoggedIn(s.user, baseUrl, sessionExpired: true);
  }

  /// "Sair": revoke the refresh token (best effort), forget the tokens and wipe
  /// the local database. [nextServerUrl] prefills the login form (switching servers).
  Future<void> logout({String? nextServerUrl}) async {
    final holder = ref.read(sessionHolderProvider);
    final session = holder.current;
    final url = nextServerUrl ?? serverUrl;
    if (session != null) {
      final api = ref.read(apiClientProvider)?.auth ?? ref.read(authApiFactoryProvider)(session.serverUrl);
      try {
        await api.logout(session.refreshToken).timeout(const Duration(seconds: 5));
      } catch (_) {
        // Offline: the refresh token simply expires on the server.
      }
    }
    await holder.clear();
    await wipeLocalData(ref.read(databaseProvider));
    state = LoggedOut(serverUrl: url);
  }

  /// The refresh token was rejected. Not a logout: the app keeps working on the
  /// local data (which may hold unsynced changes) and sync pauses; logging in
  /// again as the same user keeps everything and resumes syncing.
  Future<void> sessionExpired() async {
    final s = state;
    if (s is! LoggedIn || s.sessionExpired) return;
    final holder = ref.read(sessionHolderProvider);
    final current = holder.current;
    // The interceptor already flagged it; this covers any other caller.
    if (current != null && !current.expired) await holder.replaceIf(current, current.markExpired());
    state = LoggedIn(s.user, s.serverUrl, sessionExpired: true);
  }
}
