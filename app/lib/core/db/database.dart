import 'package:drift/drift.dart';

import 'tables.dart';

export 'tables.dart';

part 'database.g.dart';

/// Local SQLite database. Pure Dart (no Flutter imports) so the sync engine can run
/// in a plain VM test with `NativeDatabase.memory()`; the app opens it through
/// `connection.dart`.
@DriftDatabase(tables: [Books, UserBooks, ReadingSessions, UserSettings, SyncState])
class AppDatabase extends _$AppDatabase {
  AppDatabase(super.e);

  @override
  int get schemaVersion => 1;

  @override
  MigrationStrategy get migration => MigrationStrategy(
    onCreate: (m) => m.createAll(),
    beforeOpen: (details) async {
      // Never enforce FKs: pulls can deliver a session before its book.
      await customStatement('PRAGMA foreign_keys = OFF');
    },
  );

  static const _stateId = 0;

  Future<SyncStateRow> getSyncState() async {
    final row = await (select(syncState)..where((t) => t.id.equals(_stateId))).getSingleOrNull();
    if (row != null) return row;
    await into(syncState).insert(
      const SyncStateCompanion(id: Value(_stateId)),
      mode: InsertMode.insertOrIgnore,
    );
    return (select(syncState)..where((t) => t.id.equals(_stateId))).getSingle();
  }

  Stream<SyncStateRow?> watchSyncState() =>
      (select(syncState)..where((t) => t.id.equals(_stateId))).watchSingleOrNull();

  Future<void> updateSyncState(SyncStateCompanion changes) async {
    await getSyncState();
    await (update(syncState)..where((t) => t.id.equals(_stateId))).write(changes);
  }

  /// Persists HLC bounds without ever lowering them (writes may interleave).
  Future<void> saveHlc({int? lastIssued, int? maxSeen}) async {
    await getSyncState();
    if (lastIssued != null) {
      await customUpdate(
        'UPDATE sync_state SET last_issued = MAX(last_issued, ?) WHERE id = 0',
        variables: [Variable.withInt(lastIssued)],
        updates: {syncState},
      );
    }
    if (maxSeen != null) {
      await customUpdate(
        'UPDATE sync_state SET max_seen_remote = MAX(max_seen_remote, ?) WHERE id = 0',
        variables: [Variable.withInt(maxSeen)],
        updates: {syncState},
      );
    }
  }

  /// Deletes all user data (logout / account switch). HLC bounds survive so stamps
  /// stay monotonic on this device.
  Future<void> wipe() => transaction(() async {
    await delete(books).go();
    await delete(userBooks).go();
    await delete(readingSessions).go();
    await delete(userSettings).go();
    await updateSyncState(
      const SyncStateCompanion(
        cursor: Value(0),
        lastSyncAt: Value(null),
        ownerUserId: Value(null),
      ),
    );
  });

  /// Rows the server rejected (shown on the sync status screen).
  Stream<int> watchSyncErrorCount() {
    const sql = '''
SELECT
  (SELECT COUNT(*) FROM books WHERE sync_error IS NOT NULL) +
  (SELECT COUNT(*) FROM user_books WHERE sync_error IS NOT NULL) +
  (SELECT COUNT(*) FROM reading_sessions WHERE sync_error IS NOT NULL) +
  (SELECT COUNT(*) FROM user_settings WHERE sync_error IS NOT NULL) AS n''';
    return customSelect(
      sql,
      readsFrom: {books, userBooks, readingSessions, userSettings},
    ).watchSingle().map((r) => r.read<int>('n'));
  }

  Stream<int> watchDirtyCount() {
    const sql = '''
SELECT
  (SELECT COUNT(*) FROM books WHERE dirty = 1) +
  (SELECT COUNT(*) FROM user_books WHERE dirty = 1) +
  (SELECT COUNT(*) FROM reading_sessions WHERE dirty = 1) +
  (SELECT COUNT(*) FROM user_settings WHERE dirty = 1) AS n''';
    return customSelect(
      sql,
      readsFrom: {books, userBooks, readingSessions, userSettings},
    ).watchSingle().map((r) => r.read<int>('n'));
  }
}
