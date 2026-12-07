import 'package:drift/drift.dart';

import '../core/clock.dart';
import '../core/dates.dart';
import '../core/db/database.dart';
import '../core/ids.dart';
import '../domain/reading_log.dart';
import '../domain/reading_status.dart';
import 'local_writer.dart';

class SessionWithBook {
  const SessionWithBook(this.session, this.book);
  final SessionRow session;
  final BookRow? book;
}

class SessionsRepository {
  SessionsRepository(this.db, this.writer, {this.clock = const SystemClock()});

  final AppDatabase db;
  final LocalWriter writer;
  final Clock clock;

  /// Local date -> pages read (non-deleted sessions). Drives streak, goal, heatmap
  /// and statistics. Sessions whose `date` is not a valid `yyyy-MM-dd` (synced
  /// rows: the server does not validate it) are left out instead of breaking them.
  Stream<Map<String, int>> watchPagesByDate() => db
      .customSelect(
        'SELECT date, SUM(pages) AS total FROM reading_sessions WHERE deleted = 0 GROUP BY date',
        readsFrom: {db.readingSessions},
      )
      .watch()
      .map(
        (rows) => {
          for (final r in rows)
            if (tryParseDay(r.read<String>('date')) != null) r.read<String>('date'): r.read<int>('total'),
        },
      );

  Stream<List<SessionWithBook>> watchForBook(String bookId) => _watch(
    db.readingSessions.bookId.equals(bookId) & db.readingSessions.deleted.equals(false),
  );

  Stream<List<SessionWithBook>> watchRecent({int limit = 50}) =>
      _watch(db.readingSessions.deleted.equals(false), limit: limit);

  Stream<List<SessionWithBook>> _watch(Expression<bool> where, {int? limit}) {
    final q = db.select(db.readingSessions).join([
      leftOuterJoin(db.books, db.books.id.equalsExp(db.readingSessions.bookId)),
    ])
      ..where(where)
      ..orderBy([OrderingTerm.desc(db.readingSessions.date), OrderingTerm.desc(db.readingSessions.createdAt)]);
    if (limit != null) q.limit(limit);
    return q.watch().map(
      (rows) => [for (final r in rows) SessionWithBook(r.readTable(db.readingSessions), r.readTableOrNull(db.books))],
    );
  }

  /// "Registrar leitura": creates a manual session dated [date] (local
  /// `yyyy-MM-dd`) and advances the shelf entry's `current_page`, in one
  /// transaction. Throws [LogError] for invalid input.
  Future<SessionRow> logReading({
    required String userId,
    required String bookId,
    required LogMode mode,
    required int value,
    required String date,
  }) async {
    final sessionId = newId();
    await writer.run((tx) async {
      final ubId = userBookId(userId, bookId);
      final entry = await (db.select(db.userBooks)..where((t) => t.id.equals(ubId))).getSingleOrNull();
      final book = await (db.select(db.books)..where((t) => t.id.equals(bookId))).getSingleOrNull();
      final alive = entry != null && !entry.deleted;
      final log = computeLogEntry(
        mode: mode,
        value: value,
        currentPage: alive ? entry.currentPage : 0,
        pageCount: book?.pageCount,
      );
      await tx.putSession(
        ReadingSessionsCompanion.insert(
          id: sessionId,
          bookId: bookId,
          date: date,
          pages: log.pages,
          startPage: Value(log.startPage),
          endPage: Value(log.endPage),
          source: 'manual',
          createdAt: clock.nowMs(),
          modifiedAt: 0,
        ),
      );
      final startReading = !alive || entry.status == ReadingStatus.wantToRead.wire;
      final base = alive
          ? entry.toCompanion(true)
          : UserBooksCompanion.insert(id: ubId, bookId: bookId, status: ReadingStatus.reading.wire, modifiedAt: 0);
      await tx.putUserBook(
        base.copyWith(
          currentPage: Value(log.newCurrentPage),
          deleted: const Value(false),
          status: startReading ? Value(ReadingStatus.reading.wire) : base.status,
          startedOn: (!alive || entry.startedOn == null) ? Value(date) : base.startedOn,
        ),
      );
    });
    return (db.select(db.readingSessions)..where((t) => t.id.equals(sessionId))).getSingle();
  }

  Future<void> deleteSession(String id) => writer.run((tx) async {
    final s = await (db.select(db.readingSessions)..where((t) => t.id.equals(id))).getSingleOrNull();
    if (s == null) return;
    await tx.putSession(s.toCompanion(true).copyWith(deleted: const Value(true)));
  });
}
