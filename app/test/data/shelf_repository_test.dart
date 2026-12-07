import 'package:drift/drift.dart' show Value;
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/features/reader/reader_session.dart';

import '../support/device.dart';
import '../support/fake_sync_server.dart';

const userA = '01890a5d-ac96-774b-bcce-b302099a8057';
const loc = '{"c":4,"b":2,"o":10}';

void main() {
  late Device d;
  late String bookId;
  setUp(() async {
    d = Device(userId: userA, api: FakeSyncApi(FakeSyncServer(), userA));
    bookId = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Livro', pageCount: 200));
    await d.shelf.setStatus(userId: userA, bookId: bookId, status: ReadingStatus.reading, today: '2026-12-01');
    await d.shelf.setCurrentPage(userId: userA, bookId: bookId, page: 20);
  });
  tearDown(() => d.close());

  test('checkpoint_after_debounced_save_updates_current_page', () async {
    // The 2 s debounce already stored the position the reader exits at.
    await d.shelf.saveReaderPosition(userId: userA, bookId: bookId, locator: loc, progress: 0.25);
    await d.shelf.recordReaderCheckpoint(
      userId: userA,
      bookId: bookId,
      locator: loc,
      progress: 0.25,
      pages: 30,
      currentPage: 50,
      date: '2026-12-07',
      createdAt: 0,
    );
    final entry = (await d.shelf.getEntry(userA, bookId))!;
    expect(entry.currentPage, 50);
    expect((entry.readerLocator, entry.readerProgress), (loc, 0.25));
  });

  test('opening and closing without moving keeps a page logged by hand', () async {
    await d.shelf.saveReaderPosition(userId: userA, bookId: bookId, locator: loc, progress: 0.25);
    await d.shelf.setCurrentPage(userId: userA, bookId: bookId, page: 80); // "Li até a página 80"

    // Reopened at the saved position and closed right away: the tracker
    // reports no current page, so the manual one stays.
    final cp = ReaderSessionTracker(startProgress: 0.25, pageCount: 200).checkpoint(0.25);
    expect(cp.recordsSession, isFalse);
    expect(cp.currentPage, isNull);
    await d.shelf.recordReaderCheckpoint(
      userId: userA,
      bookId: bookId,
      locator: loc,
      progress: 0.25,
      pages: 0,
      currentPage: cp.currentPage,
      date: '2026-12-07',
      createdAt: 0,
    );
    expect((await d.shelf.getEntry(userA, bookId))!.currentPage, 80);
  });

  test('position_only_write_does_not_schedule_sync', () async {
    await d.db.update(d.db.userBooks).write(const UserBooksCompanion(dirty: Value(false))); // as after a push
    final stamp = (await d.shelf.getEntry(userA, bookId))!.modifiedAt;
    final pokes = d.writes;

    // Debounced position save (every page turn): stamped and dirty, no sync poke.
    await d.shelf.saveReaderPosition(userId: userA, bookId: bookId, locator: loc, progress: 0.25);
    expect(d.writes, pokes, reason: 'no sync request per page turn');
    final saved = (await d.shelf.getEntry(userA, bookId))!;
    expect((saved.readerLocator, saved.readerProgress), (loc, 0.25));
    expect(saved.dirty, isTrue, reason: 'still pushed by the next sync');
    expect(saved.modifiedAt, greaterThan(stamp));

    // The exit / pause checkpoint does schedule the sync.
    await d.shelf.recordReaderCheckpoint(
      userId: userA,
      bookId: bookId,
      locator: loc,
      progress: 0.25,
      pages: 0,
      date: '2026-12-07',
      createdAt: 0,
    );
    expect(d.writes, pokes + 1);
  });
}
