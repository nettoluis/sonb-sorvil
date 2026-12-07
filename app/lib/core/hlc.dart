import 'dart:math' as math;

import 'clock.dart';
import 'db/database.dart';

/// HLC-lite clock for `modified_at` (docs/api.md "Cliente / Relógio"):
/// `next = max(now_ms, last_issued + 1, max_seen_remote + 1)`, persisted in `sync_state`.
///
/// Values are kept in memory after the first load; every change is written through
/// (inside the caller's drift transaction when there is one).
class Hlc {
  Hlc(this._db, [this._clock = const SystemClock()]);

  final AppDatabase _db;
  final Clock _clock;
  Future<void>? _loading;
  int _lastIssued = 0;
  int _maxSeen = 0;

  Future<void> _ensureLoaded() => _loading ??= () async {
    final s = await _db.getSyncState();
    _lastIssued = math.max(_lastIssued, s.lastIssued);
    _maxSeen = math.max(_maxSeen, s.maxSeenRemote);
  }();

  /// A strictly increasing timestamp for a local write.
  Future<int> next() async {
    await _ensureLoaded();
    // Synchronous from here: concurrent callers can't observe the same value.
    final v = math.max(_clock.nowMs(), math.max(_lastIssued + 1, _maxSeen + 1));
    _lastIssued = v;
    await _db.saveHlc(lastIssued: v);
    return v;
  }

  /// Records a remote timestamp (`server_time` or any received `modified_at`).
  Future<void> observe(int remoteMs) async {
    await _ensureLoaded();
    if (remoteMs <= _maxSeen) return;
    _maxSeen = remoteMs;
    await _db.saveHlc(maxSeen: remoteMs);
  }
}
