import 'package:drift/drift.dart' show Value;
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/features/reader/reader_session.dart';

import '../../support/device.dart';
import '../../support/fake_sync_server.dart';

const userA = '01890a5d-ac96-774b-bcce-b302099a8057';

void main() {
  test('reader_session_pages_from_progress_delta', () async {
    // With the catalog page count: round(Δprogress × page_count).
    expect(readerSessionPages(progressAtOpen: 0.10, progressNow: 0.25, pageCount: 200, virtualPagesForward: 99), 30);
    expect(readerSessionPages(progressAtOpen: 0.10, progressNow: 0.1024, pageCount: 200, virtualPagesForward: 3), 0);
    expect(readerSessionPages(progressAtOpen: 0.50, progressNow: 0.45, pageCount: 200, virtualPagesForward: 0), -10);
    // Without it: the reader's virtual pages turned forward.
    expect(readerSessionPages(progressAtOpen: 0.1, progressNow: 0.9, pageCount: null, virtualPagesForward: 7), 7);
    expect(readerSessionPages(progressAtOpen: 0.1, progressNow: 0.9, pageCount: 0, virtualPagesForward: 2), 2);

    // Tracker: the baseline moves only when a session is recorded.
    var now = DateTime(2026, 12, 7, 20);
    final t = ReaderSessionTracker(startProgress: 0.10, pageCount: 200, now: () => now);
    now = now.add(const Duration(minutes: 10));
    t.pause(); // background time does not count as reading
    now = now.add(const Duration(hours: 2));
    t.resume();
    now = now.add(const Duration(minutes: 5));
    final cp = t.checkpoint(0.25);
    expect(cp.pages, 30);
    expect(cp.recordsSession, isTrue);
    expect((cp.startPage, cp.endPage, cp.currentPage), (20, 50, 50));
    expect(cp.durationSec, 15 * 60);
    expect(t.baseline, 0.25);
    // Pause → resume → exit with no further reading: nothing more to record.
    expect(t.checkpoint(0.25).recordsSession, isFalse);
    // Paging back does not move the baseline: re-reading up to it counts nothing.
    expect(t.checkpoint(0.20).recordsSession, isFalse);
    expect(t.baseline, 0.25);
    expect(t.checkpoint(0.26).pages, 2);

    final virtual = ReaderSessionTracker(startProgress: 0.5, pageCount: null, now: () => now)
      ..pageTurned(1)
      ..pageTurned(1)
      ..pageTurned(1)
      ..pageTurned(-1);
    final v = virtual.checkpoint(0.52);
    expect(v.pages, 2);
    expect(v.currentPage, isNull);
    expect(virtual.virtualPagesForward, 0);

    // Persistence: session (source reader) + position + current_page, one transaction.
    final d = Device(userId: userA, api: FakeSyncApi(FakeSyncServer(), userA));
    addTearDown(d.close);
    final bookId = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Livro', pageCount: 200));
    await d.shelf.setStatus(userId: userA, bookId: bookId, status: ReadingStatus.wantToRead, today: '2026-12-01');
    await d.shelf.markOpenedInReader(userId: userA, bookId: bookId, today: '2026-12-07');
    var entry = (await d.userBook(userBookId(userA, bookId)))!;
    expect(entry.status, ReadingStatus.reading.wire, reason: 'opening from "quero ler" starts the book');
    expect(entry.startedOn, '2026-12-07');

    await d.shelf.recordReaderCheckpoint(
      userId: userA,
      bookId: bookId,
      locator: '{"c":4,"b":2,"o":10}',
      progress: 0.25,
      pages: cp.pages,
      startPage: cp.startPage,
      endPage: cp.endPage,
      currentPage: cp.currentPage,
      durationSec: cp.durationSec,
      date: '2026-12-07',
      createdAt: now.millisecondsSinceEpoch,
    );
    final sessions = await d.allSessions();
    expect(sessions, hasLength(1));
    final s = sessions.single;
    expect((s.source, s.pages, s.date, s.startPage, s.endPage, s.durationSec), ('reader', 30, '2026-12-07', 20, 50, 900));
    expect(s.dirty, isTrue);
    entry = (await d.userBook(userBookId(userA, bookId)))!;
    expect(entry.readerLocator, '{"c":4,"b":2,"o":10}');
    expect(entry.readerProgress, 0.25);
    expect(entry.currentPage, 50);

    // pages <= 0: no session; an unchanged position writes nothing at all.
    final writes = d.writes;
    final before = entry.modifiedAt;
    await d.shelf.recordReaderCheckpoint(
      userId: userA,
      bookId: bookId,
      locator: '{"c":4,"b":2,"o":10}',
      progress: 0.25,
      pages: 0,
      currentPage: 50,
      date: '2026-12-07',
      createdAt: 0,
    );
    expect(await d.allSessions(), hasLength(1));
    expect((await d.userBook(userBookId(userA, bookId)))!.modifiedAt, before);
    expect(d.writes, writes + 1, reason: 'one (empty) transaction');

    // A book already being read keeps its status and start date.
    await d.db.update(d.db.userBooks).write(const UserBooksCompanion(startedOn: Value('2026-11-01')));
    await d.shelf.markOpenedInReader(userId: userA, bookId: bookId, today: '2026-12-08');
    expect((await d.userBook(userBookId(userA, bookId)))!.startedOn, '2026-11-01');
  });
}
