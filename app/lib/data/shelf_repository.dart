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

  /// Pages read over the page count; without a page count, the e-book reader's
  /// progress (if the book was read in the app).
  double? get progress {
    final total = book?.pageCount;
    if (total == null || total <= 0) return entry.readerProgress?.clamp(0.0, 1.0);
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

  // ------------------------------------------------------------- e-book reader

  /// Debounced reader position (synced as `reader_locator` / `reader_progress`).
  /// Runs on every page turn, so it does not schedule a sync of its own: the row
  /// goes with the next one (the exit / pause checkpoint schedules it).
  Future<void> saveReaderPosition({
    required String userId,
    required String bookId,
    required String locator,
    required double progress,
  }) => writer.run((tx) async {
    final current = await getEntry(userId, bookId);
    if (current == null || current.deleted) return;
    if (current.readerLocator == locator && current.readerProgress == progress) return;
    await tx.putUserBook(
      current.toCompanion(true).copyWith(readerLocator: Value(locator), readerProgress: Value(progress)),
    );
  }, scheduleSync: false);

  /// Opening a book in the reader starts it: no entry or "want to read" becomes
  /// "reading" with `started_on` (kept if already set).
  Future<void> markOpenedInReader({required String userId, required String bookId, required String today}) =>
      writer.run((tx) async {
        final current = await getEntry(userId, bookId);
        final alive = current != null && !current.deleted;
        if (alive && current.status != ReadingStatus.wantToRead.wire) return;
        final base = current != null
            ? current.toCompanion(true)
            : UserBooksCompanion.insert(
                id: userBookId(userId, bookId),
                bookId: bookId,
                status: ReadingStatus.reading.wire,
                modifiedAt: 0,
              );
        await tx.putUserBook(
          base.copyWith(
            status: Value(ReadingStatus.reading.wire),
            deleted: const Value(false),
            startedOn: (alive && current.startedOn != null) ? base.startedOn : Value(today),
            finishedOn: alive ? base.finishedOn : const Value(null),
          ),
        );
      });

  /// Reader exit / pause, in one transaction: the automatic session (only when
  /// [pages] > 0, `source = reader`), the position and, when [currentPage] is
  /// given, `current_page`. The reader passes [currentPage] only when it moved
  /// since it opened (or since the previous checkpoint): the debounced
  /// [saveReaderPosition] has usually stored this position already, so the row
  /// cannot tell whether the reader moved. Writes nothing when nothing changed.
  Future<void> recordReaderCheckpoint({
    required String userId,
    required String bookId,
    required String locator,
    required double progress,
    required int pages,
    int? startPage,
    int? endPage,
    int? currentPage,
    int? durationSec,
    required String date,
    required int createdAt,
  }) => writer.run((tx) async {
    if (pages > 0) {
      await tx.putSession(
        ReadingSessionsCompanion.insert(
          id: newId(),
          bookId: bookId,
          date: date,
          pages: pages,
          startPage: Value(startPage),
          endPage: Value(endPage),
          durationSec: Value(durationSec),
          source: 'reader',
          createdAt: createdAt,
          modifiedAt: 0,
        ),
      );
    }
    final current = await getEntry(userId, bookId);
    if (current == null || current.deleted) return;
    final moved = current.readerLocator != locator || current.readerProgress != progress;
    final page = currentPage ?? current.currentPage;
    if (!moved && page == current.currentPage) return;
    await tx.putUserBook(
      current.toCompanion(true).copyWith(
        readerLocator: Value(locator),
        readerProgress: Value(progress),
        currentPage: Value(page),
      ),
    );
  });

  /// Links an imported e-book file to the user's entry, creating it as "reading"
  /// when missing. A file different from the recorded one resets the position.
  Future<void> linkEbook({
    required String userId,
    required String bookId,
    required String hash,
    required String today,
  }) => writer.run((tx) async {
    final current = await getEntry(userId, bookId);
    final alive = current != null && !current.deleted;
    if (alive && current.ebookHash == hash) return;
    var c = alive
        ? current.toCompanion(true)
        : (current?.toCompanion(true) ??
                  UserBooksCompanion.insert(
                    id: userBookId(userId, bookId),
                    bookId: bookId,
                    status: ReadingStatus.reading.wire,
                    modifiedAt: 0,
                  ))
              .copyWith(
                status: Value(ReadingStatus.reading.wire),
                deleted: const Value(false),
                startedOn: Value(today),
                finishedOn: const Value(null),
              );
    c = c.copyWith(ebookHash: Value(hash));
    if (current?.ebookHash != hash) {
      c = c.copyWith(readerLocator: const Value(null), readerProgress: const Value(null));
    }
    await tx.putUserBook(c);
  });

  /// The book whose (live) entry already points at the file [hash].
  Future<String?> bookIdForEbookHash(String hash) async {
    final row = await (db.select(db.userBooks)
          ..where((t) => t.ebookHash.equals(hash) & t.deleted.equals(false))
          ..limit(1))
        .getSingleOrNull();
    return row?.bookId;
  }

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
