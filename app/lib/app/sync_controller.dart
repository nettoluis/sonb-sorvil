import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../core/api/errors.dart';
import '../core/api/models.dart';
import '../core/sync/sync_engine.dart';
import 'providers.dart';

enum SyncPhase { idle, syncing, error }

class SyncStatus {
  const SyncStatus(this.phase, {this.error, this.offline = false});
  const SyncStatus.idle() : this(SyncPhase.idle);

  final SyncPhase phase;
  final String? error;
  final bool offline;
}

/// Sync scheduler: runs the engine for every trigger (app start, login, resume,
/// connectivity regained, 3 s after the last local write, pull-to-refresh, every
/// 5 min in the foreground) and exposes the status. One run at a time; a trigger
/// during a run schedules one more run right after it.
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
    return const SyncStatus.idle();
  }

  void notifyLocalWrite() {
    _debounce?.cancel();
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
    final engine = ref.read(syncEngineProvider);
    if (engine == null) return;
    state = const SyncStatus(SyncPhase.syncing);
    try {
      do {
        _again = false;
        await engine.sync();
      } while (_again && ref.mounted);
      if (ref.mounted) state = const SyncStatus.idle();
    } on SyncSuperseded {
      // Logged out (or switched accounts) mid-sync: nothing went wrong.
      if (ref.mounted) state = const SyncStatus.idle();
    } on ApiException catch (e) {
      if (ref.mounted) state = SyncStatus(SyncPhase.error, error: describeError(e), offline: e.isOffline);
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
