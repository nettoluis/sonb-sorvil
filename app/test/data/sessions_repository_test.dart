import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/domain/reading_log.dart';
import 'package:sorvil/domain/reading_status.dart';

import '../support/device.dart';
import '../support/fake_sync_server.dart';

const userA = '01890a5d-ac96-774b-bcce-b302099a8057';

void main() {
  late Device d;
  setUp(() => d = Device(userId: userA, api: FakeSyncApi(FakeSyncServer(), userA)));
  tearDown(() => d.close());

  test('log_until_page_computes_delta_and_updates_current_page', () async {
    final bookId = await d.books.createBook(
      createdBy: userA,
      draft: const BookDraft(title: 'Grande Sertão: Veredas', pageCount: 300),
    );
    await d.shelf.setStatus(userId: userA, bookId: bookId, status: ReadingStatus.reading, today: '2026-12-01');
    await d.shelf.setCurrentPage(userId: userA, bookId: bookId, page: 50);
    final writesBefore = d.writes;

    final s = await d.sessions.logReading(
      userId: userA,
      bookId: bookId,
      mode: LogMode.untilPage,
      value: 80,
      date: '2026-12-06',
    );
    expect(s.pages, 30);
    expect(s.startPage, 50);
    expect(s.endPage, 80);
    expect(s.source, 'manual');
    expect(s.date, '2026-12-06');
    expect(s.dirty, isTrue);
    expect(s.id[14], '7', reason: 'session ids are uuid v7');
    final entry = await d.shelf.getEntry(userA, bookId);
    expect(entry!.currentPage, 80);
    expect(entry.dirty, isTrue);
    expect(entry.modifiedAt, greaterThan(s.modifiedAt), reason: 'each write gets its own HLC stamp');
    expect(d.writes, writesBefore + 1, reason: 'one transaction, one sync poke');

    // Must move forward and stay within the book.
    await expectLater(
      d.sessions.logReading(userId: userA, bookId: bookId, mode: LogMode.untilPage, value: 80, date: '2026-12-06'),
      throwsA(isA<LogError>()),
    );
    await expectLater(
      d.sessions.logReading(userId: userA, bookId: bookId, mode: LogMode.untilPage, value: 301, date: '2026-12-06'),
      throwsA(isA<LogError>()),
    );
    expect((await d.allSessions()).length, 1, reason: 'failed logs write nothing');

    // "Li N páginas" also advances the bookmark.
    final s2 = await d.sessions.logReading(
      userId: userA,
      bookId: bookId,
      mode: LogMode.pages,
      value: 12,
      date: '2026-12-06',
    );
    expect(s2.pages, 12);
    expect((await d.shelf.getEntry(userA, bookId))!.currentPage, 92);
    final byDate = await d.sessions.watchPagesByDate().first;
    expect(byDate['2026-12-06'], 42);
  });

  test('logging a book not on the shelf starts reading it', () async {
    final bookId = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Avulso'));
    await d.sessions.logReading(userId: userA, bookId: bookId, mode: LogMode.pages, value: 5, date: '2026-12-05');
    final entry = await d.shelf.getEntry(userA, bookId);
    expect(entry!.status, 'reading');
    expect(entry.startedOn, '2026-12-05');
    expect(entry.currentPage, 5);
  });
}
