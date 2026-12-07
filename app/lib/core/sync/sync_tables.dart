// Generic per-table operations the sync engine needs, over the four synced tables.
import 'package:drift/drift.dart';

import '../api/models.dart';
import '../db/database.dart';
import 'row_codec.dart';

class LocalMeta {
  const LocalMeta(this.modifiedAt, this.dirty, this.deleted);
  final int modifiedAt;
  final bool dirty;
  final bool deleted;
}

class PushRow {
  const PushRow(this.table, this.id, this.modifiedAt, this.json);
  final String table;
  final String id;
  final int modifiedAt;
  final JsonMap json;
}

class SyncTableAdapter<T extends SyncColumns, R> {
  SyncTableAdapter(this.db, this.table, this._toJson, this._fromJson);

  final AppDatabase db;
  final TableInfo<T, R> table;
  final JsonMap Function(R) _toJson;
  final Insertable<R> Function(JsonMap) _fromJson;

  /// SQL table name == contract table name.
  String get name => table.actualTableName;

  Future<List<PushRow>> dirtyRows() async {
    final rows = await (db.select(table)..where((t) => t.dirty.equals(true))).get();
    return [
      for (final r in rows)
        () {
          final j = _toJson(r);
          return PushRow(name, j['id'] as String, j['modified_at'] as int, j);
        }(),
    ];
  }

  Future<LocalMeta?> meta(String id) async {
    final row = await db
        .customSelect(
          'SELECT modified_at, dirty, deleted FROM $name WHERE id = ?',
          variables: [Variable.withString(id)],
          readsFrom: {table},
        )
        .getSingleOrNull();
    if (row == null) return null;
    return LocalMeta(row.read<int>('modified_at'), row.read<bool>('dirty'), row.read<bool>('deleted'));
  }

  /// Writes a remote row as-is and marks it clean.
  Future<void> upsertRemote(JsonMap json) => db.into(table).insertOnConflictUpdate(_fromJson(json));

  /// Push acknowledged: clean only if nobody changed the row since it was sent.
  Future<void> clearDirtyIf(String id, int pushedModifiedAt) => db.customUpdate(
    'UPDATE $name SET dirty = 0, sync_error = NULL WHERE id = ? AND modified_at = ? AND dirty = 1',
    variables: [Variable.withString(id), Variable.withInt(pushedModifiedAt)],
    updates: {table},
    updateKind: UpdateKind.update,
  );

  Future<void> setSyncError(String id, String reason, {required bool clearDirty}) => db.customUpdate(
    clearDirty
        ? 'UPDATE $name SET sync_error = ?, dirty = 0 WHERE id = ?'
        : 'UPDATE $name SET sync_error = ? WHERE id = ?',
    variables: [Variable.withString(reason), Variable.withString(id)],
    updates: {table},
    updateKind: UpdateKind.update,
  );

  /// Drops a local-only row the server will never accept.
  Future<void> forget(String id) => db.customUpdate(
    'DELETE FROM $name WHERE id = ?',
    variables: [Variable.withString(id)],
    updates: {table},
    updateKind: UpdateKind.delete,
  );

  /// Ids of rows the server rejected earlier.
  Future<List<String>> idsWithSyncError() async {
    final rows = await db
        .customSelect('SELECT id FROM $name WHERE sync_error IS NOT NULL', readsFrom: {table})
        .get();
    return [for (final r in rows) r.read<String>('id')];
  }
}

/// The four adapters, in push order.
class SyncTables {
  SyncTables(AppDatabase db)
    : books = SyncTableAdapter(db, db.books, bookToJson, bookFromJson),
      userBooks = SyncTableAdapter(db, db.userBooks, userBookToJson, userBookFromJson),
      sessions = SyncTableAdapter(db, db.readingSessions, sessionToJson, sessionFromJson),
      settings = SyncTableAdapter(db, db.userSettings, settingsToJson, settingsFromJson);

  final SyncTableAdapter<$BooksTable, BookRow> books;
  final SyncTableAdapter<$UserBooksTable, UserBookRow> userBooks;
  final SyncTableAdapter<$ReadingSessionsTable, SessionRow> sessions;
  final SyncTableAdapter<$UserSettingsTable, SettingsRow> settings;

  List<SyncTableAdapter<SyncColumns, Object?>> get ordered => [books, userBooks, sessions, settings];

  SyncTableAdapter<SyncColumns, Object?>? byName(String name) => switch (name) {
    SyncTableName.books => books,
    SyncTableName.userBooks => userBooks,
    SyncTableName.readingSessions => sessions,
    SyncTableName.userSettings => settings,
    _ => null,
  };
}
