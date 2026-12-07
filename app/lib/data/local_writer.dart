import 'package:drift/drift.dart';

import '../core/db/database.dart';
import '../core/hlc.dart';

/// The single path for local (user-originated) writes: every row put through a
/// [LocalTx] gets a fresh HLC `modified_at`, `dirty = true` and its `sync_error`
/// cleared; after the transaction commits the sync scheduler is poked (debounced),
/// unless the write asks not to (see [run]).
class LocalWriter {
  LocalWriter(this.db, this.hlc, {this.onWrite});

  final AppDatabase db;
  final Hlc hlc;

  /// Called after each commit (the sync scheduler's debounce).
  void Function()? onWrite;

  /// [scheduleSync] false: the rows are still stamped and dirty, but no sync is
  /// scheduled; they go with the next one (for frequent, low-value writes such as
  /// the reader position on every page turn).
  Future<T> run<T>(Future<T> Function(LocalTx tx) body, {bool scheduleSync = true}) async {
    final result = await db.transaction(() => body(LocalTx(db, hlc)));
    if (scheduleSync) onWrite?.call();
    return result;
  }
}

/// Stamped writes; only valid inside [LocalWriter.run] (or another transaction that
/// wants local-change semantics, such as the sync engine's ISBN repoint).
class LocalTx {
  LocalTx(this.db, this.hlc);

  final AppDatabase db;
  final Hlc hlc;

  Future<int> putBook(BooksCompanion row) async {
    final stamp = await hlc.next();
    await db.into(db.books).insertOnConflictUpdate(
      row.copyWith(modifiedAt: Value(stamp), dirty: const Value(true), syncError: const Value(null)),
    );
    return stamp;
  }

  Future<int> putUserBook(UserBooksCompanion row) async {
    final stamp = await hlc.next();
    await db.into(db.userBooks).insertOnConflictUpdate(
      row.copyWith(modifiedAt: Value(stamp), dirty: const Value(true), syncError: const Value(null)),
    );
    return stamp;
  }

  Future<int> putSession(ReadingSessionsCompanion row) async {
    final stamp = await hlc.next();
    await db.into(db.readingSessions).insertOnConflictUpdate(
      row.copyWith(modifiedAt: Value(stamp), dirty: const Value(true), syncError: const Value(null)),
    );
    return stamp;
  }

  Future<int> putSettings(UserSettingsCompanion row) async {
    final stamp = await hlc.next();
    await db.into(db.userSettings).insertOnConflictUpdate(
      row.copyWith(modifiedAt: Value(stamp), dirty: const Value(true), syncError: const Value(null)),
    );
    return stamp;
  }

  /// Re-stamps an existing row unchanged so it gets pushed again.
  Future<void> touch(String table, String id) async {
    final stamp = await hlc.next();
    await db.customUpdate(
      'UPDATE $table SET modified_at = ?, dirty = 1, sync_error = NULL WHERE id = ?',
      variables: [Variable.withInt(stamp), Variable.withString(id)],
      updates: {
        switch (table) {
          'books' => db.books,
          'user_books' => db.userBooks,
          'reading_sessions' => db.readingSessions,
          _ => db.userSettings,
        },
      },
      updateKind: UpdateKind.update,
    );
  }
}
