import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../core/api/errors.dart';
import '../core/api/models.dart';
import '../core/sync/sync_engine.dart';
import 'auth_controller.dart';
import 'providers.dart';

/// `paused`: the session expired (refresh token rejected); nothing is sent until
/// the user logs in again.
enum SyncPhase { idle, syncing, error, paused }

class SyncStatus {
  const SyncStatus(this.phase, {this.error, this.offline = false});
  const SyncStatus.idle() : this(SyncPhase.idle);
  const SyncStatus.paused() : this(SyncPhase.paused, error: sessionExpiredMessage);

  final SyncPhase phase;
  final String? error;
  final bool offline;
}

/// Sync scheduler: runs the engine for every trigger (app start, login, resume,
/// connectivity regained, 3 s after the last local write, pull-to-refresh, every
/// 5 min in the foreground) and exposes the status. One run at a time; a trigger
/// during a run schedules one more run right after it. Paused while the session
/// is expired; resumes on re-login and when the server address changes.
class SyncController extends Notifier<SyncStatus> {
  static const debounce = Duration(seconds: 3);
  static const period = Duration(minutes: 5);

  Timer? _debounce;
  Timer? _periodic;
  Future<void>? _running;
  bool _again = false;

  @override
  SyncStatus build() {
    ref.onDispose(() {
      _debounce?.cancel();
      _periodic?.cancel();
    });
    ref.listen<AuthState>(authControllerProvider, (prev, next) {
      if (_expired(next)) {
        _debounce?.cancel();
        state = const SyncStatus.paused();
      } else if (prev is LoggedIn && next is LoggedIn) {
        // Re-login after an expired session, or a new server address: the
        // app-level "right after login" trigger only sees LoggedOut -> LoggedIn.
        if (prev.sessionExpired || prev.serverUrl != next.serverUrl) {
          state = const SyncStatus.idle();
          unawaited(syncNow());
        }
      }
    });
    return _expired(ref.read(authControllerProvider)) ? const SyncStatus.paused() : const SyncStatus.idle();
  }

  static bool _expired(AuthState a) => a is LoggedIn && a.sessionExpired;
  bool get _paused => _expired(ref.read(authControllerProvider));

  void notifyLocalWrite() {
    _debounce?.cancel();
    if (_paused) return;
    _debounce = Timer(debounce, syncNow);
  }

  void startForeground() => _periodic ??= Timer.periodic(period, (_) => syncNow());

  void stopForeground() {
    _periodic?.cancel();
    _periodic = null;
  }

  Future<void> syncNow() {
    if (_running != null) {
      _again = true;
      return _running!;
    }
    return _running = _loop().whenComplete(() => _running = null);
  }

  Future<void> _loop() async {
    if (_paused) {
      state = const SyncStatus.paused();
      return;
    }
    if (ref.read(syncEngineProvider) == null) return;
    state = const SyncStatus(SyncPhase.syncing);
    try {
      do {
        _again = false;
        // Re-read: a re-login or a new server address replaces the engine.
        final engine = ref.read(syncEngineProvider);
        if (engine == null) break;
        await engine.sync();
      } while (_again && ref.mounted && !_paused);
      if (ref.mounted) state = _paused ? const SyncStatus.paused() : const SyncStatus.idle();
    } on SyncSuperseded {
      // Logged out (or switched accounts) mid-sync: nothing went wrong.
      if (ref.mounted) state = const SyncStatus.idle();
    } on ApiException catch (e) {
      if (!ref.mounted) return;
      state = _paused
          ? const SyncStatus.paused()
          : SyncStatus(SyncPhase.error, error: describeError(e), offline: e.isOffline);
    } catch (e) {
      if (ref.mounted) state = SyncStatus(SyncPhase.error, error: 'Falha ao sincronizar: $e');
    }
  }

  /// Marks rows the server rejected as dirty again and syncs.
  Future<int> retryFailed() async {
    final engine = ref.read(syncEngineProvider);
    if (engine == null) return 0;
    final n = await engine.retryFailedRows();
    unawaited(syncNow());
    return n;
  }
}
