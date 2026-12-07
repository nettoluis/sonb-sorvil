import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;

import 'package:drift/drift.dart';
import 'package:meta/meta.dart';

import '../../data/local_writer.dart';
import '../api/apis.dart';
import '../api/models.dart';
import '../clock.dart';
import '../db/database.dart';
import '../hlc.dart';
import '../ids.dart';
import 'sync_tables.dart';

class SyncReport {
  int requests = 0;
  int pushed = 0;
  int pulled = 0;
  int conflicts = 0;

  @override
  String toString() => 'SyncReport(requests: $requests, pushed: $pushed, pulled: $pulled, conflicts: $conflicts)';
}

/// The local data changed hands (logout, account switch) while a sync was in
/// flight; its response was discarded. Not an error to show.
class SyncSuperseded implements Exception {
  const SyncSuperseded();
  @override
  String toString() => 'SyncSuperseded';
}

/// Generation of each database's contents, bumped by [wipeLocalData]. In memory:
/// after a restart no exchange can be in flight.
final _generations = Expando<int>('sorvil.localDataGeneration');

int localDataGeneration(AppDatabase db) => _generations[db] ?? 0;

/// Logout / account switch: invalidates in-flight syncs, then wipes the data.
Future<void> wipeLocalData(AppDatabase db) {
  _generations[db] = localDataGeneration(db) + 1;
  return db.wipe();
}

class _Batch {
  _Batch(this.rows);
  final List<PushRow> rows;

  SyncChanges get changes {
    final c = SyncChanges();
    for (final r in rows) {
      c[r.table].add(r.json);
    }
    return c;
  }

  int? pushedModifiedAt(String table, String id) {
    for (final r in rows) {
      if (r.table == table && r.id == id) return r.modifiedAt;
    }
    return null;
  }
}

/// Client side of `POST /v1/sync` (docs/api.md "Cliente").
///
/// Pure Dart: construct it with any [SyncApi] (fake or dio-based) and any drift
/// executor, e.g. `AppDatabase(NativeDatabase.memory())` in a VM test.
class SyncEngine {
  SyncEngine({
    required this.db,
    required this.api,
    required this.hlc,
    required this.userId,
    this.clock = const SystemClock(),
    this.maxBatch = 500,
    this.maxBatchBytes = defaultMaxBatchBytes,
  }) : tables = SyncTables(db);

  /// The server rejects bodies over 5 MiB (413); stay well below it.
  static const defaultMaxBatchBytes = 2 * 1024 * 1024;

  /// Room for `{"cursor":…,"changes":{"books":[],…}}` around the rows.
  static const _envelopeBytes = 256;

  final AppDatabase db;
  final SyncApi api;
  final Hlc hlc;
  final String userId;
  final Clock clock;
  final int maxBatch;
  final int maxBatchBytes;
  final SyncTables tables;

  /// Test hook: runs inside each response's transaction, right before commit.
  @visibleForTesting
  Future<void> Function()? debugBeforeCommit;

  Future<SyncReport>? _inFlight;
  bool _createdLocalChanges = false;

  bool get isRunning => _inFlight != null;

  /// Single-flight: concurrent callers share the running sync.
  Future<SyncReport> sync() => _inFlight ??= _run().whenComplete(() => _inFlight = null);

  Future<SyncReport> _run() async {
    final report = SyncReport();
    // Conflict resolution (ISBN repoint) creates new local changes; push them in
    // another round of the same run. Bounded to avoid ping-pong.
    for (var round = 0; round < 4; round++) {
      _createdLocalChanges = false;
      final batches = await _collectBatches();
      if (batches.isEmpty) batches.add(_Batch(const []));
      var resp = await _exchange(batches.first, report);
      for (final b in batches.skip(1)) {
        resp = await _exchange(b, report);
      }
      while (resp.hasMore) {
        resp = await _exchange(_Batch(const []), report);
      }
      if (!_createdLocalChanges) break;
    }
    await db.updateSyncState(SyncStateCompanion(lastSyncAt: Value(clock.nowMs())));
    return report;
  }

  /// All dirty rows, books first, split into requests of at most [maxBatch] rows
  /// and [maxBatchBytes] of JSON. Order is kept, so every dirty book still goes
  /// before its dependents; a single row bigger than the cap goes alone.
  Future<List<_Batch>> _collectBatches() async {
    final batches = <_Batch>[];
    var rows = <PushRow>[];
    var bytes = _envelopeBytes;
    for (final t in tables.ordered) {
      for (final r in await t.dirtyRows()) {
        final size = utf8.encode(jsonEncode(r.json)).length + 1; // + the comma
        if (rows.isNotEmpty && (rows.length >= maxBatch || bytes + size > maxBatchBytes)) {
          batches.add(_Batch(rows));
          rows = [];
          bytes = _envelopeBytes;
        }
        rows.add(r);
        bytes += size;
      }
    }
    if (rows.isNotEmpty) batches.add(_Batch(rows));
    return batches;
  }

  Future<SyncResponse> _exchange(_Batch batch, SyncReport report) async {
    final generation = localDataGeneration(db);
    final state = await db.getSyncState();
    final owner = state.ownerUserId;
    if (owner != null && owner != userId) throw const SyncSuperseded();
    final resp = await api.sync(SyncRequest(cursor: state.cursor, changes: batch.changes));
    report
      ..requests += 1
      ..pushed += batch.rows.length
      ..pulled += resp.changes.length
      ..conflicts += resp.conflicts.length;

    // Everything from one response is applied atomically, cursor included: the
    // cursor only moves forward if the local transaction commits.
    await db.transaction(() async {
      // Transactions are serialized, so this check holds until the commit: if the
      // data changed hands while the request was in flight (logout, even followed
      // by a login as the same user), the response belongs to the old data.
      final now = await db.getSyncState();
      if (localDataGeneration(db) != generation || now.ownerUserId != owner) {
        throw const SyncSuperseded();
      }
      await hlc.observe(resp.serverTime);

      // 1. Push acknowledged.
      final conflicted = {for (final c in resp.conflicts) '${c.table}/${c.id}'};
      for (final r in batch.rows) {
        if (!conflicted.contains('${r.table}/${r.id}')) {
          await tables.byName(r.table)!.clearDirtyIf(r.id, r.modifiedAt);
        }
      }

      // 2. The pulled page, before any conflict handling: an ISBN repoint
      // restamps rows with a fresh HLC, so it must merge against the newest
      // remote rows (e.g. the canonical user_book edited on another device).
      for (final table in SyncTableName.all) {
        final adapter = tables.byName(table)!;
        for (final row in resp.changes[table]) {
          await _applyRemote(adapter, row);
        }
      }

      // 3. Conflicts: plain ones first; ISBN repoints last so they can re-dirty
      // rows that a `missing_book` conflict of the same batch just marked as failed.
      final ordered = [
        ...resp.conflicts.where((c) => c.reason != 'isbn_exists'),
        ...resp.conflicts.where((c) => c.reason == 'isbn_exists'),
      ];
      for (final c in ordered) {
        await _resolveConflict(c, batch);
      }

      await db.updateSyncState(SyncStateCompanion(cursor: Value(math.max(state.cursor, resp.cursor))));
      await debugBeforeCommit?.call();
    });
    return resp;
  }

  /// Pull rule: apply if there is no local row, or it is clean, or the remote is newer.
  Future<void> _applyRemote(SyncTableAdapter<SyncColumns, Object?> adapter, JsonMap row) async {
    final id = row['id'] as String;
    final remoteMod = jsonInt(row['modified_at']);
    await hlc.observe(remoteMod);
    final local = await adapter.meta(id);
    if (local == null || !local.dirty || remoteMod > local.modifiedAt) {
      await adapter.upsertRemote(row);
    }
  }

  Future<void> _resolveConflict(SyncConflict c, _Batch batch) async {
    final adapter = tables.byName(c.table);
    if (adapter == null) return;
    final serverRow = c.serverRow;
    if (serverRow != null) await hlc.observe(jsonInt(serverRow['modified_at']));

    final local = await adapter.meta(c.id);
    final pushedMod = batch.pushedModifiedAt(c.table, c.id);
    // If the user edited the row while the request was in flight, keep that newer
    // edit dirty: it is pushed (and judged) on the next round.
    final unchanged = local != null && local.modifiedAt == pushedMod;

    // `server_row` here is the duplicate's own stored row (never the canonical
    // book, which arrives through the pull).
    if (c.reason == 'isbn_exists' && c.table == SyncTableName.books && c.canonicalId != null) {
      if (c.canonicalId != c.id) {
        await _repointDuplicateBook(c.id, c.canonicalId!, serverRow: serverRow, unchanged: unchanged);
        _createdLocalChanges = true;
      }
      return;
    }

    if (serverRow != null) {
      if (local == null || unchanged) await adapter.upsertRemote(serverRow);
      return;
    }
    if (local == null) return;
    if (local.deleted && c.reason == 'missing_book') {
      // A deletion of something the server never had: nothing to sync.
      await adapter.forget(c.id);
      return;
    }
    await adapter.setSyncError(c.id, c.reason, clearDirty: unchanged);
  }

  /// `isbn_exists`: move everything from the duplicate book to the canonical one.
  Future<void> _repointDuplicateBook(
    String dupId,
    String canonicalId, {
    required JsonMap? serverRow,
    required bool unchanged,
  }) async {
    final tx = LocalTx(db, hlc);
    final shelf = await (db.select(db.userBooks)
          ..where((t) => t.bookId.equals(dupId) & t.deleted.equals(false)))
        .get();
    for (final old in shelf) {
      final newId = userBookId(userId, canonicalId);
      final existing = await (db.select(db.userBooks)..where((t) => t.id.equals(newId))).getSingleOrNull();
      if (existing == null || old.modifiedAt > existing.modifiedAt) {
        await tx.putUserBook(
          old.toCompanion(true).copyWith(id: Value(newId), bookId: Value(canonicalId), deleted: const Value(false)),
        );
      } else {
        await tx.putUserBook(existing.toCompanion(true));
      }
      await tx.putUserBook(old.toCompanion(true).copyWith(deleted: const Value(true)));
    }
    final sessions = await (db.select(db.readingSessions)..where((t) => t.bookId.equals(dupId))).get();
    for (final s in sessions) {
      await tx.putSession(s.toCompanion(true).copyWith(bookId: Value(canonicalId)));
    }
    final dup = await (db.select(db.books)..where((t) => t.id.equals(dupId))).getSingleOrNull();
    if (dup != null && dup.createdBy == userId) {
      // Delete it everywhere: push a tombstone (the server skips ISBN checks for
      // deleted rows). The ISBN is stripped so the tombstone can never collide
      // with the canonical book in any uniqueness check.
      await tx.putBook(
        dup.toCompanion(true).copyWith(
          deleted: const Value(true),
          isbn13: const Value(null),
          isbn10: const Value(null),
        ),
      );
    } else if (!unchanged) {
      // Edited again while the request was in flight: judged on the next round.
    } else if (serverRow != null) {
      // Someone else's book: only they may delete it. It stays live on the server
      // and is never pulled again (its seq is behind the cursor), so the server's
      // version replaces our rejected edit.
      await tables.books.upsertRemote(serverRow);
    } else {
      await tables.books.setSyncError(dupId, 'isbn_exists', clearDirty: true);
    }
  }

  /// Re-queues rows the server rejected (after the user fixed the cause).
  Future<int> retryFailedRows() async {
    var n = 0;
    await db.transaction(() async {
      final tx = LocalTx(db, hlc);
      for (final t in tables.ordered) {
        for (final id in await t.idsWithSyncError()) {
          await tx.touch(t.name, id);
          n++;
        }
      }
    });
    return n;
  }
}
