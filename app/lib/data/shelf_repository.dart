import 'package:drift/drift.dart';

import '../core/db/database.dart';
import '../core/ids.dart';
import '../domain/reading_status.dart';
import 'local_writer.dart';

/// A shelf entry with its book (the book may not have arrived yet during a pull).
class ShelfEntry {
  const ShelfEntry(this.entry, this.book);
  final UserBookRow entry;
  final BookRow? book;

  String get title => book?.title ?? 'Livro sincronizando…';
  int? get pageCount => book?.pageCount;

  double? get progress {
    final total = book?.pageCount;
    if (total == null || total <= 0) return null;
    return (entry.currentPage / total).clamp(0.0, 1.0);
  }
}

class ShelfRepository {
  ShelfRepository(this.db, this.writer);

  final AppDatabase db;
  final LocalWriter writer;

  Stream<List<ShelfEntry>> watchByStatus(ReadingStatus status) {
    final q = db.select(db.userBooks).join([
      leftOuterJoin(db.books, db.books.id.equalsExp(db.userBooks.bookId)),
    ])
      ..where(db.userBooks.deleted.equals(false) & db.userBooks.status.equals(status.wire))
      ..orderBy([OrderingTerm.desc(db.userBooks.modifiedAt)]);
    return q.watch().map(
      (rows) => [for (final r in rows) ShelfEntry(r.readTable(db.userBooks), r.readTableOrNull(db.books))],
    );
  }

  /// All non-deleted entries (for statistics).
  Stream<List<UserBookRow>> watchAll() =>
      (db.select(db.userBooks)..where((t) => t.deleted.equals(false))).watch();

  Stream<UserBookRow?> watchEntry(String userId, String bookId) {
    final id = userBookId(userId, bookId);
    return (db.select(db.userBooks)..where((t) => t.id.equals(id) & t.deleted.equals(false)))
        .watchSingleOrNull();
  }

  Future<UserBookRow?> getEntry(String userId, String bookId) {
    final id = userBookId(userId, bookId);
    return (db.select(db.userBooks)..where((t) => t.id.equals(id))).getSingleOrNull();
  }

  /// Moves a book to [status], creating the entry if needed. Starting sets
  /// `started_on` (once); finishing sets `finished_on` and the last page.
  Future<void> setStatus({
    required String userId,
    required String bookId,
    required ReadingStatus status,
    required String today,
  }) => writer.run((tx) async {
    final current = await getEntry(userId, bookId);
    final book = await (db.select(db.books)..where((t) => t.id.equals(bookId))).getSingleOrNull();
    final alive = current != null && !current.deleted;
    var c = alive
        ? current.toCompanion(true)
        : UserBooksCompanion.insert(
            id: userBookId(userId, bookId),
            bookId: bookId,
            status: status.wire,
            modifiedAt: 0,
          );
    c = c.copyWith(status: Value(status.wire), deleted: const Value(false));
    switch (status) {
      case ReadingStatus.reading:
        if (!alive || current.startedOn == null) c = c.copyWith(startedOn: Value(today));
        if (alive && current.status == ReadingStatus.finished.wire) {
          c = c.copyWith(finishedOn: const Value(null)); // re-reading
        }
      case ReadingStatus.finished:
        c = c.copyWith(finishedOn: Value(today));
        if (!alive || current.startedOn == null) c = c.copyWith(startedOn: Value(today));
        final total = book?.pageCount;
        if (total != null && total > 0) c = c.copyWith(currentPage: Value(total));
      case ReadingStatus.wantToRead:
      case ReadingStatus.abandoned:
        break;
    }
    await tx.putUserBook(c);
  });

  Future<void> setCurrentPage({required String userId, required String bookId, required int page}) =>
      _update(userId, bookId, (c) => c.copyWith(currentPage: Value(page < 0 ? 0 : page)));

  Future<void> setRating({required String userId, required String bookId, int? rating}) =>
      _update(userId, bookId, (c) => c.copyWith(rating: Value(rating)));

  Future<void> setNotes({required String userId, required String bookId, String? notes}) =>
      _update(userId, bookId, (c) => c.copyWith(notes: Value(notes)));

  Future<void> setDates({
    required String userId,
    required String bookId,
    String? startedOn,
    String? finishedOn,
  }) => _update(userId, bookId, (c) => c.copyWith(startedOn: Value(startedOn), finishedOn: Value(finishedOn)));

  Future<void> removeFromShelf({required String userId, required String bookId}) =>
      _update(userId, bookId, (c) => c.copyWith(deleted: const Value(true)));

  Future<void> _update(
    String userId,
    String bookId,
    UserBooksCompanion Function(UserBooksCompanion) change,
  ) => writer.run((tx) async {
    final current = await getEntry(userId, bookId);
    if (current == null || current.deleted) return;
    await tx.putUserBook(change(current.toCompanion(true)));
  });
}
