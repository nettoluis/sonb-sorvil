import 'dart:ui' show Size;

import 'package:drift/drift.dart' show Value;
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/features/reader/ebook_engine.dart';
import 'package:sorvil/features/reader/locator.dart';
import 'package:sorvil/features/reader/paginator.dart';
import 'package:sorvil/features/reader/reader_controller.dart';
import 'package:sorvil/features/reader/reader_session.dart';

import '../../support/device.dart';
import '../../support/fake_ebook_engine.dart';
import '../../support/fake_sync_server.dart';
import '../../support/prose.dart';

const userA = '01890a5d-ac96-774b-bcce-b302099a8057';

/// Page turns through the progress [stops] (each consecutive pair is one turn).
void turnPages(ReaderSessionTracker t, List<double> stops) {
  for (var i = 1; i < stops.length; i++) {
    t.pageTurned(stops[i] >= stops[i - 1] ? 1 : -1, stops[i - 1], stops[i]);
  }
}

/// Eight chapters of prose: dozens of reader pages.
FakeEbookDocument longBook() => FakeEbookDocument(
  info: EbookInfo(
    format: 'epub',
    title: 'Longo',
    toc: [for (var i = 0; i < 8; i++) TocItem(title: 'Capítulo ${i + 1}', level: 1, section: i)],
    sectionCount: 8,
  ),
  sections: [
    for (var i = 0; i < 8; i++)
      EbookSection(
        index: i,
        blocks: [
          EbookBlock.heading(1, [EbookSpan('Capítulo ${i + 1}')]),
          EbookBlock.paragraph([EbookSpan(prose(6000, seed: i + 1))]),
        ],
      ),
  ],
);

/// A real controller wired to a tracker the way the reader screen does.
Future<(ReaderController, ReaderSessionTracker)> openReader({
  ReaderLocator initial = ReaderLocator.start,
  int? pageCount = 200,
}) async {
  final doc = longBook();
  ReaderSessionTracker? tracker;
  final c = ReaderController(
    doc: doc,
    charCounts: await doc.sectionCharCounts(),
    initial: initial,
    onPageTurn: (delta, from, to) => tracker!.pageTurned(delta, from, to),
  );
  addTearDown(c.dispose);
  await c.setSpec(const LayoutSpec(pageSize: Size(320, 480), fontSize: 16, lineHeight: 1.5));
  return (c, tracker = ReaderSessionTracker(startProgress: c.progress, pageCount: pageCount));
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized(); // text layout for the paginator

  test('reader_session_pages_from_progress_delta', () async {
    // With the catalog page count: round(Δprogress × page_count), where Δprogress
    // sums page turns only.
    expect(readerSessionPages(progressRead: 0.15, pageCount: 200, virtualPagesForward: 99), 30);
    expect(readerSessionPages(progressRead: 0.0024, pageCount: 200, virtualPagesForward: 3), 0);
    expect(readerSessionPages(progressRead: -0.05, pageCount: 200, virtualPagesForward: 0), -10);
    // Without it: the reader's virtual pages turned forward.
    expect(readerSessionPages(progressRead: 0.8, pageCount: null, virtualPagesForward: 7), 7);
    expect(readerSessionPages(progressRead: 0.8, pageCount: 0, virtualPagesForward: 2), 2);

    // Tracker: what was read moves the baseline only when a session is recorded.
    var now = DateTime(2026, 12, 7, 20);
    final t = ReaderSessionTracker(startProgress: 0.10, pageCount: 200, now: () => now);
    turnPages(t, [0.10, 0.15, 0.20, 0.25]);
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
    // Pause → resume → exit with no further reading: nothing more to record.
    expect(t.checkpoint(0.25).recordsSession, isFalse);
    // Paging back does not move the baseline: re-reading up to it counts nothing.
    turnPages(t, [0.25, 0.20]);
    expect(t.checkpoint(0.20).recordsSession, isFalse);
    turnPages(t, [0.20, 0.23, 0.26]);
    expect(t.checkpoint(0.26).pages, 2);

    final virtual = ReaderSessionTracker(startProgress: 0.5, pageCount: null, now: () => now);
    turnPages(virtual, [0.50, 0.51, 0.52, 0.53, 0.52]);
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

  test('slider_jump_then_exit_records_only_turned_pages', () async {
    final (c, t) = await openReader();
    expect(c.progress, 0);
    await c.goToProgress(0.5); // slider: not reading
    final afterJump = c.progress;
    expect(afterJump, closeTo(0.5, 0.05));
    await c.next();
    await c.next();
    final cp = t.checkpoint(c.progress);
    expect(cp.pages, ((c.progress - afterJump) * 200).round());
    expect(cp.pages, inInclusiveRange(1, 20), reason: 'two page turns, not the ~100 pages jumped over');
    // The range starts where the reading did.
    expect((cp.startPage, cp.endPage), ((afterJump * 200).round(), (c.progress * 200).round()));
    expect(cp.currentPage, (c.progress * 200).round());

    // Without a page count: virtual pages, likewise only the turns.
    final (c2, t2) = await openReader(pageCount: null);
    await c2.goToProgress(0.5);
    await c2.next();
    await c2.next();
    expect(t2.checkpoint(c2.progress).pages, 2);
  });

  test('jump_back_does_not_drop_previous_reading', () async {
    final (c, t) = await openReader(initial: const ReaderLocator(3, 0, 0));
    final start = c.progress;
    for (var i = 0; i < 5; i++) {
      await c.next();
    }
    final read = c.progress - start;
    expect(read, greaterThan(0));
    // Back to the first chapter through the TOC: what was read still counts.
    await c.goToToc(c.info.toc.first);
    expect(c.progress, 0);
    final cp = t.checkpoint(c.progress);
    expect(cp.pages, (read * 200).round());
    expect(cp.pages, greaterThan(0));
    expect((cp.startPage, cp.endPage), (null, null), reason: 'not one contiguous run of pages');
    expect(cp.currentPage, 0, reason: 'the bookmark follows the reader');

    // An internal link jump forward does not count either; turning on does.
    expect(c.openLink('sorvil://section/6'), isTrue);
    await c.goToSection(6, null); // let the link's jump land
    final atLink = c.progress;
    await c.next();
    expect(t.checkpoint(c.progress).pages, ((c.progress - atLink) * 200).round());
  });
}
