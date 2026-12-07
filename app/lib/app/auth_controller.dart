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

  /// "Sair": revoke the refresh token (best effort), forget the tokens and wipe
  /// the local database.
  Future<void> logout() async {
    final holder = ref.read(sessionHolderProvider);
    final session = holder.current;
    final url = serverUrl;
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
