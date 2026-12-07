import 'dart:convert';

import 'package:drift/drift.dart' hide isNull, isNotNull;
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/core/sync/sync_engine.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/domain/reading_log.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/domain/streak.dart';

import '../support/device.dart';
import '../support/fake_sync_server.dart';

const userA = '01890a5d-ac96-774b-bcce-b302099a8057';
const userB = '01890a5d-ac96-774b-bcce-b302099a8058';

JsonMap bookJson(String id, String title, {int mod = 1000, String createdBy = userB, String? isbn13}) => {
  'id': id,
  'modified_at': mod,
  'deleted': false,
  'isbn13': isbn13,
  'isbn10': null,
  'title': title,
  'subtitle': null,
  'authors': ['Machado de Assis'],
  'publisher': null,
  'published_year': null,
  'page_count': 200,
  'language': 'pt',
  'cover_url': null,
  'description': null,
  'created_by': createdBy,
};

JsonMap userBookJson(String bookId, {String user = userA, String status = 'reading', int mod = 1000, int page = 0}) => {
  'id': userBookId(user, bookId),
  'modified_at': mod,
  'deleted': false,
  'book_id': bookId,
  'status': status,
  'current_page': page,
  'started_on': null,
  'finished_on': null,
  'rating': null,
  'notes': null,
  'ebook_hash': null,
  'reader_locator': null,
  'reader_progress': null,
};

JsonMap sessionJson(String id, String bookId, {int pages = 10, int mod = 1000}) => {
  'id': id,
  'modified_at': mod,
  'deleted': false,
  'book_id': bookId,
  'date': '2026-12-01',
  'pages': pages,
  'start_page': null,
  'end_page': null,
  'duration_sec': null,
  'source': 'manual',
  'created_at': mod,
};

Future<int> errorCount(Device d) => d.db.watchSyncErrorCount().first;
Future<int> dirtyCount(Device d) => d.db.watchDirtyCount().first;

void main() {
  late FakeSyncServer server;
  late FakeSyncApi api;
  late Device d;

  void setUpDevice({int pageSize = 500, int maxBatch = 500}) {
    server = FakeSyncServer(pageSize: pageSize);
    api = FakeSyncApi(server, userA);
    d = Device(userId: userA, api: api, maxBatch: maxBatch);
  }

  tearDown(() => d.close());

  test('sync_push_clears_dirty_only_if_unchanged', () async {
    setUpDevice();
    final id1 = await d.books.createBook(
      createdBy: userA,
      draft: const BookDraft(title: 'Dom Casmurro', isbn13: '9780306406157'),
    );
    final id2 = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Memórias'));
    api.onRequest = (req) async {
      api.onRequest = null;
      expect(req.changes[SyncTableName.books].length, 2);
      // The user edits a pushed row while the request is in flight.
      await d.books.updateBook(id2, const BookDraft(title: 'Memórias Póstumas'));
    };

    await d.engine.sync();

    final b1 = (await d.book(id1))!;
    final b2 = (await d.book(id2))!;
    expect(b1.dirty, isFalse);
    expect(b2.dirty, isTrue, reason: 'modified_at changed after the push');
    expect(b2.title, 'Memórias Póstumas', reason: 'the echo of the older version must not win');
    expect(server.row('books', id2)!['title'], 'Memórias');

    await d.engine.sync();
    expect((await d.book(id2))!.dirty, isFalse);
    expect(server.row('books', id2)!['title'], 'Memórias Póstumas');
  });

  test('sync_pull_respects_local_dirty_newer', () async {
    setUpDevice();
    server.seed('books', bookJson('bx', 'X'));
    server.seed('user_books', userBookJson('bx', status: 'reading', mod: 1000), owner: userA);
    server.seed('books', bookJson('by', 'Y'));
    server.seed('user_books', userBookJson('by', status: 'reading', mod: 1000), owner: userA);

    api.onRequest = (req) async {
      api.onRequest = null;
      // While the pull is in flight: a newer local edit of X and a stale local edit of Y.
      await d.db.into(d.db.userBooks).insert(
        userBookFromCompanion(userBookJson('bx', status: 'finished', mod: 5000), dirty: true),
      );
      await d.db.into(d.db.userBooks).insert(
        userBookFromCompanion(userBookJson('by', status: 'abandoned', mod: 500), dirty: true),
      );
    };
    await d.engine.sync();

    final x = (await d.userBook(userBookId(userA, 'bx')))!;
    expect(x.status, 'finished', reason: 'local dirty and newer: keep it');
    expect(x.dirty, isTrue);
    final y = (await d.userBook(userBookId(userA, 'by')))!;
    expect(y.status, 'reading', reason: 'remote newer than local dirty: remote wins');
    expect(y.dirty, isFalse);

    await d.engine.sync();
    expect(server.row('user_books', userBookId(userA, 'bx'))!['status'], 'finished');
    expect((await d.userBook(userBookId(userA, 'bx')))!.dirty, isFalse);
  });

  test('sync_echo_of_own_rows_is_idempotent', () async {
    setUpDevice();
    final bookId = await d.books.createBook(
      createdBy: userA,
      draft: const BookDraft(title: 'Quincas Borba', authors: ['Machado de Assis'], pageCount: 280),
    );
    await d.sessions.logReading(userId: userA, bookId: bookId, mode: LogMode.untilPage, value: 40, date: '2026-12-06');
    await d.settings.setDailyGoal(userA, 25);

    Future<List<Object>> dump() async => [
      for (final b in await d.allBooks()) b.copyWith(dirty: false),
      for (final u in await d.allUserBooks()) u.copyWith(dirty: false),
      for (final s in await d.allSessions()) s.copyWith(dirty: false),
      for (final s in await d.db.select(d.db.userSettings).get()) s.copyWith(dirty: false),
    ];
    final before = await dump();

    await d.engine.sync();
    expect(server.requests.single['changes']['books'], hasLength(1));
    final afterFirst = await dump();
    expect(afterFirst, before, reason: 'echo of own rows changes nothing');
    expect(await dirtyCount(d), 0);

    // Replaying the whole history (cursor reset) is a no-op too.
    await d.db.updateSyncState(const SyncStateCompanion(cursor: Value(0)));
    await d.engine.sync();
    expect(await dump(), before);
    expect(await dirtyCount(d), 0);
    expect(await d.cursor(), server.seq);
  });

  test('sync_cursor_advances_after_commit_only', () async {
    setUpDevice();
    for (var i = 0; i < 3; i++) {
      server.seed('books', bookJson('remote-$i', 'Remoto $i'));
    }
    final localId = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Local'));
    d.engine.debugBeforeCommit = () async => throw StateError('disk full');

    await expectLater(d.engine.sync(), throwsStateError);
    expect(await d.cursor(), 0);
    expect((await d.allBooks()).map((b) => b.id), [localId], reason: 'pulled rows rolled back');
    expect((await d.book(localId))!.dirty, isTrue, reason: 'push ack rolled back too');
    expect(d.engine.isRunning, isFalse);

    d.engine.debugBeforeCommit = null;
    await d.engine.sync();
    expect(await d.cursor(), server.seq);
    expect(await d.allBooks(), hasLength(4));
    expect(await dirtyCount(d), 0);
  });

  test('sync_paginates_until_has_more_false', () async {
    setUpDevice(pageSize: 10);
    for (var i = 0; i < 35; i++) {
      server.seed('books', bookJson('b$i', 'Livro $i'));
    }
    final report = await d.engine.sync();
    expect(report.requests, 4);
    expect([for (final r in server.requests) r['cursor']], [0, 10, 20, 30]);
    expect(await d.allBooks(), hasLength(35));
    expect(await d.cursor(), 35);

    // Nothing new: a single request.
    final again = await d.engine.sync();
    expect(again.requests, 1);
  });

  test('sync_pushes_books_before_dependents_across_batches', () async {
    setUpDevice(maxBatch: 5);
    final bookIds = <String>[];
    for (var i = 0; i < 7; i++) {
      bookIds.add(await d.books.createBook(createdBy: userA, draft: BookDraft(title: 'Livro $i', pageCount: 100)));
    }
    for (final id in bookIds.take(6)) {
      await d.shelf.setStatus(userId: userA, bookId: id, status: ReadingStatus.wantToRead, today: '2026-12-06');
    }
    for (final id in bookIds.take(4)) {
      await d.sessions.logReading(userId: userA, bookId: id, mode: LogMode.pages, value: 3, date: '2026-12-06');
    }
    await d.settings.setDailyGoal(userA, 30);
    expect(await dirtyCount(d), 7 + 6 + 4 + 1);

    await d.engine.sync();

    final pushedInOrder = <String>[];
    for (final r in server.requests) {
      final changes = r['changes'] as Map;
      var n = 0;
      for (final t in SyncTableName.all) {
        for (final _ in changes[t] as List) {
          pushedInOrder.add(t);
          n++;
        }
      }
      expect(n, lessThanOrEqualTo(5));
    }
    expect(pushedInOrder, hasLength(18));
    final lastBook = pushedInOrder.lastIndexOf('books');
    final firstDependent = pushedInOrder.indexWhere((t) => t != 'books');
    expect(lastBook, lessThan(firstDependent), reason: 'all dirty books go before dependents');
    expect(server.requests.length, greaterThanOrEqualTo(4));
    expect(await errorCount(d), 0);
    expect(await dirtyCount(d), 0);
    expect(server.tables['reading_sessions'], hasLength(4));
    expect(server.tables['user_books'], hasLength(6));
  });

  test('batches_split_by_encoded_size', () async {
    setUpDevice();
    const cap = 16 * 1024;
    final engine = SyncEngine(db: d.db, api: api, hlc: d.hlc, userId: userA, clock: d.clock, maxBatchBytes: cap);
    // ~6 KB of UTF-8 per book (accents are 2 bytes each): 12 of them fit in 500
    // rows but not in one 16 KiB body.
    final description = 'Sinopse longa com acentuação: é, ç, ã. ' * 135;
    final bookIds = <String>[];
    for (var i = 0; i < 12; i++) {
      bookIds.add(
        await d.books.createBook(
          createdBy: userA,
          draft: BookDraft(title: 'Livro $i', pageCount: 100, description: description),
        ),
      );
    }
    for (final id in bookIds) {
      await d.shelf.setStatus(userId: userA, bookId: id, status: ReadingStatus.reading, today: '2026-12-06');
    }

    await engine.sync();

    final pushedInOrder = <String>[];
    for (final r in server.requests) {
      expect(utf8.encode(jsonEncode(r)).length, lessThanOrEqualTo(cap), reason: 'request body over the cap');
      final changes = r['changes'] as Map;
      for (final t in SyncTableName.all) {
        for (final _ in changes[t] as List) {
          pushedInOrder.add(t);
        }
      }
    }
    expect(server.requests.length, greaterThanOrEqualTo(6), reason: 'two books per request');
    expect(pushedInOrder, hasLength(24));
    expect(pushedInOrder.lastIndexOf('books'), lessThan(pushedInOrder.indexOf('user_books')));
    expect(server.tables['books'], hasLength(12));
    expect(server.tables['user_books'], hasLength(12));
    expect(await dirtyCount(d), 0);
    expect(await errorCount(d), 0);

    // A single row bigger than the cap still goes (alone) instead of blocking the queue.
    await d.books.createBook(
      createdBy: userA,
      draft: BookDraft(title: 'Enorme', description: 'x' * (cap * 2)),
    );
    await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Pequeno'));
    final before = server.requests.length;
    await engine.sync();
    expect(server.requests.length - before, 2);
    expect(await dirtyCount(d), 0);
  });

  test('conflict_with_server_row_overwrites_local', () async {
    setUpDevice();
    server.seed('books', bookJson('theirs', 'Do outro usuário', createdBy: userB));
    await d.engine.sync();
    await d.books.deleteBook('theirs'); // only the creator may delete
    expect((await d.book('theirs'))!.deleted, isTrue);

    await d.engine.sync();

    final b = (await d.book('theirs'))!;
    expect(b.deleted, isFalse);
    expect(b.dirty, isFalse);
    expect(b.syncError, isNull);
    expect(b.title, 'Do outro usuário');
    expect(server.row('books', 'theirs')!['deleted'], isFalse);
  });

  test('conflict_without_server_row_sets_sync_error', () async {
    setUpDevice();
    await d.writer.run((tx) async {
      await tx.putBook(
        BooksCompanion.insert(
          id: newId(),
          title: 'ISBN errado',
          createdBy: userA,
          modifiedAt: 0,
          isbn13: const Value('9780306406158'),
        ),
      );
      await tx.putSession(
        ReadingSessionsCompanion.insert(
          id: 'orphan',
          bookId: 'no-such-book',
          date: '2026-12-06',
          pages: 5,
          source: 'manual',
          createdAt: 1,
          modifiedAt: 0,
        ),
      );
    });

    await d.engine.sync();

    final b = (await d.allBooks()).single;
    expect(b.dirty, isFalse);
    expect(b.syncError, 'invalid_isbn');
    final s = (await d.session('orphan'))!;
    expect(s.dirty, isFalse);
    expect(s.syncError, 'missing_book');
    expect(await errorCount(d), 2);

    // A later successful push clears the error.
    await d.writer.run((tx) => tx.putBook(b.toCompanion(true).copyWith(isbn13: const Value(null))));
    await d.engine.sync();
    expect((await d.allBooks()).single.syncError, isNull);
    expect(await errorCount(d), 1);
  });

  test('isbn_exists_conflict_repoints_and_merges_user_books', () async {
    setUpDevice();
    const isbn = '9780306406157';
    final canonical = bookIdForIsbn(isbn);
    server.seed('books', bookJson(canonical, 'Canônico', isbn13: isbn, createdBy: userB));
    server.seed('user_books', userBookJson(canonical, status: 'want_to_read', mod: 1000), owner: userA);
    await d.engine.sync();

    // Offline: a manual book (random id), shelved and read, later gets the same ISBN.
    final dup = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Duplicado', pageCount: 300));
    await d.sessions.logReading(userId: userA, bookId: dup, mode: LogMode.untilPage, value: 50, date: '2026-12-06');
    await d.books.updateBook(dup, const BookDraft(title: 'Duplicado', pageCount: 300, isbn13: isbn));

    await d.engine.sync();

    final dupRow = (await d.book(dup))!;
    expect(dupRow.deleted, isTrue, reason: 'duplicate book deleted (tombstone)');
    expect(dupRow.dirty, isFalse);
    expect(dupRow.isbn13, isNull);
    expect(await d.books.findByIsbn13(isbn), isNotNull);
    expect((await d.books.findByIsbn13(isbn))!.id, canonical);
    final merged = (await d.userBook(userBookId(userA, canonical)))!;
    expect(merged.status, 'reading', reason: 'newer local entry wins the merge');
    expect(merged.currentPage, 50);
    expect(merged.bookId, canonical);
    expect(merged.deleted, isFalse);
    expect(merged.dirty, isFalse);
    final old = await d.userBook(userBookId(userA, dup));
    expect(old == null || old.deleted, isTrue);
    final sessions = await d.allSessions();
    expect(sessions, hasLength(1));
    expect(sessions.single.bookId, canonical);
    expect(sessions.single.dirty, isFalse);
    expect(sessions.single.syncError, isNull);
    expect(await errorCount(d), 0);
    expect(await dirtyCount(d), 0);

    expect(server.row('user_books', userBookId(userA, canonical))!['current_page'], 50);
    expect(server.row('reading_sessions', sessions.single.id)!['book_id'], canonical);
    expect(server.row('books', dup)!['deleted'], isTrue);
    expect(server.row('books', dup)!['isbn13'], isNull);
  });

  test('isbn_exists on a manual book that was already synced deletes it on the server', () async {
    setUpDevice();
    const isbn = '9780306406157';
    final canonical = bookIdForIsbn(isbn);
    server.seed('books', bookJson(canonical, 'Canônico', isbn13: isbn, createdBy: userB));
    final manual = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Manual'));
    await d.shelf.setStatus(userId: userA, bookId: manual, status: ReadingStatus.reading, today: '2026-12-06');
    await d.engine.sync();
    expect(server.row('books', manual)!['deleted'], isFalse);

    await d.books.updateBook(manual, const BookDraft(title: 'Manual', isbn13: isbn));
    await d.engine.sync();

    expect(server.row('books', manual)!['deleted'], isTrue);
    expect(server.row('user_books', userBookId(userA, manual))!['deleted'], isTrue);
    expect(server.row('user_books', userBookId(userA, canonical))!['status'], 'reading');
    expect(await errorCount(d), 0);
    expect(await dirtyCount(d), 0);
  });

  test('repoint_after_pull_preserves_newer_remote_user_book', () async {
    setUpDevice();
    const isbn = '9780306406157';
    final canonical = bookIdForIsbn(isbn);
    server.seed('books', bookJson(canonical, 'Canônico', isbn13: isbn, createdBy: userB));
    await d.engine.sync();

    // 20:00 — offline, a manual book (random id) is shelved here.
    final dup = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Duplicado', pageCount: 300));
    await d.shelf.setStatus(userId: userA, bookId: dup, status: ReadingStatus.reading, today: '2026-12-06');
    // 20:01 — another device finishes the canonical book (not pulled here yet).
    final otherDeviceEdit = DateTime(2026, 12, 6, 20, 1).millisecondsSinceEpoch;
    server.seed(
      'user_books',
      userBookJson(canonical, status: 'finished', page: 300, mod: otherDeviceEdit),
      owner: userA,
    );
    // 20:02 — the manual book gets the canonical ISBN; then this device syncs.
    d.clock.advance(const Duration(minutes: 2));
    await d.books.updateBook(dup, const BookDraft(title: 'Duplicado', pageCount: 300, isbn13: isbn));

    await d.engine.sync();

    final merged = (await d.userBook(userBookId(userA, canonical)))!;
    expect(merged.status, 'finished', reason: 'the newer remote entry (pulled in the same response) wins the merge');
    expect(merged.currentPage, 300);
    expect(server.row('user_books', userBookId(userA, canonical))!['status'], 'finished');
    expect(server.row('user_books', userBookId(userA, canonical))!['current_page'], 300);
    final old = await d.userBook(userBookId(userA, dup));
    expect(old == null || old.deleted, isTrue);
    expect(await dirtyCount(d), 0);
  });

  test('isbn_exists_on_others_book_keeps_server_row', () async {
    setUpDevice();
    const isbn = '9780306406157';
    final canonical = bookIdForIsbn(isbn);
    server.seed('books', bookJson(canonical, 'Canônico', isbn13: isbn, createdBy: userB));
    server.seed('books', bookJson('theirs', 'Manual da Bia', createdBy: userB));
    await d.engine.sync();
    await d.shelf.setStatus(userId: userA, bookId: 'theirs', status: ReadingStatus.reading, today: '2026-12-06');
    await d.engine.sync();

    // A edits B's manual book and gives it an ISBN that the canonical book already has.
    await d.books.updateBook('theirs', const BookDraft(title: 'Manual da Bia', isbn13: isbn, pageCount: 200));
    await d.engine.sync();

    // The book stays live on the server and is never pulled again (seq <= cursor):
    // the local copy must be the server's, not deleted.
    final theirs = (await d.book('theirs'))!;
    expect(theirs.deleted, isFalse);
    expect(theirs.isbn13, isNull, reason: 'server_row is the remote truth');
    expect(theirs.dirty, isFalse);
    expect(theirs.syncError, isNull);
    expect(server.row('books', 'theirs')!['deleted'], isFalse);
    expect(server.row('books', 'theirs')!['isbn13'], isNull);
    // A's own rows still move to the canonical book.
    expect(server.row('user_books', userBookId(userA, canonical))!['status'], 'reading');
    expect(await errorCount(d), 0);
    expect(await dirtyCount(d), 0);

    // Without server_row (B's book never reached the server): keep the row, flag it.
    const isbn2 = '9780804429573';
    server.seed('books', bookJson(bookIdForIsbn(isbn2), 'Outro canônico', isbn13: isbn2, createdBy: userB));
    await d.engine.sync();
    await d.writer.run(
      (tx) => tx.putBook(
        BooksCompanion.insert(
          id: 'never-synced',
          title: 'Da Bia, só aqui',
          createdBy: userB,
          modifiedAt: 0,
          isbn13: const Value(isbn2),
        ),
      ),
    );
    await d.engine.sync();
    final kept = (await d.book('never-synced'))!;
    expect(kept.deleted, isFalse);
    expect(kept.syncError, 'isbn_exists');
    expect(kept.dirty, isFalse);
  });

  test('another user\'s row is forbidden without server_row and flagged locally', () async {
    setUpDevice();
    server.seed('books', bookJson('b1', 'Livro'));
    server.seed('reading_sessions', sessionJson('their-session', 'b1'), owner: userB);
    await d.writer.run(
      (tx) => tx.putSession(
        ReadingSessionsCompanion.insert(
          id: 'their-session',
          bookId: 'b1',
          date: '2026-12-06',
          pages: 3,
          source: 'manual',
          createdAt: 1,
          modifiedAt: 0,
        ),
      ),
    );
    await d.engine.sync();
    final s = (await d.session('their-session'))!;
    expect(s.syncError, 'forbidden');
    expect(s.dirty, isFalse);
  });

  test('session_before_book_in_pull_is_kept', () async {
    setUpDevice(pageSize: 1);
    server.seed('books', bookJson('b1', 'Primeira versão'));
    server.seed('reading_sessions', sessionJson('s1', 'b1'), owner: userA);
    server.seed('books', bookJson('b1', 'Segunda versão', mod: 2000)); // book moves to a later seq

    var checked = false;
    api.onRequest = (req) async {
      if (req.cursor == 2) {
        // Page 1 (the session) is committed; its book has not arrived yet.
        expect(await d.session('s1'), isNotNull);
        expect(await d.book('b1'), isNull);
        final forBook = await d.sessions.watchForBook('b1').first;
        expect(forBook.single.book, isNull);
        checked = true;
      }
    };
    await d.engine.sync();

    expect(checked, isTrue);
    expect((await d.session('s1'))!.bookId, 'b1');
    expect((await d.book('b1'))!.title, 'Segunda versão');
  });

  test('two devices with skewed clocks converge', () async {
    server = FakeSyncServer();
    final apiA = FakeSyncApi(server, userA);
    final apiB = FakeSyncApi(server, userA);
    d = Device(userId: userA, api: apiA);
    final b = Device(userId: userA, api: apiB, now: DateTime(2026, 12, 6, 20, 10)); // 10 min ahead
    addTearDown(b.close);

    const isbn = '9780804429573';
    final bookA = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'O Alienista', isbn13: isbn, pageCount: 100));
    await d.sessions.logReading(userId: userA, bookId: bookA, mode: LogMode.pages, value: 30, date: '2026-12-06');
    // B is offline: same ISBN (same derived id), 10 pages the same day, then finishes it.
    final bookB = await b.books.createBook(createdBy: userA, draft: const BookDraft(title: 'O alienista', isbn13: isbn, pageCount: 100));
    expect(bookB, bookA);
    await b.sessions.logReading(userId: userA, bookId: bookB, mode: LogMode.pages, value: 10, date: '2026-12-06');
    await b.shelf.setStatus(userId: userA, bookId: bookB, status: ReadingStatus.finished, today: '2026-12-06');

    await d.engine.sync();
    await b.engine.sync();
    await d.engine.sync();

    Future<List<Object>> state(Device x) async => [
      for (final r in await x.allBooks()) r.copyWith(dirty: false),
      for (final r in await x.allUserBooks()) r.copyWith(dirty: false),
      ...((await x.allSessions())..sort((p, q) => p.id.compareTo(q.id))).map((r) => r.copyWith(dirty: false)),
    ];
    expect(await state(d), await state(b));
    final pagesA = await d.sessions.watchPagesByDate().first;
    expect(pagesA['2026-12-06'], 40);
    expect((await d.shelf.getEntry(userA, bookA))!.status, 'finished');
    expect(
      computeStreak(pagesA, today: '2026-12-06').current,
      computeStreak(await b.sessions.watchPagesByDate().first, today: '2026-12-06').current,
    );
  });

  test('exchange_in_flight_during_wipe_is_discarded', () async {
    setUpDevice();
    await d.db.updateSyncState(const SyncStateCompanion(ownerUserId: Value(userA)));
    for (var i = 0; i < 3; i++) {
      server.seed('books', bookJson('remote-$i', 'Remoto $i'));
    }

    // "Sair" while the request is on the wire: nothing of it may land in the wiped DB.
    api.onRequest = (_) async {
      api.onRequest = null;
      await wipeLocalData(d.db);
    };
    await expectLater(d.engine.sync(), throwsA(isA<SyncSuperseded>()));
    expect(await d.allBooks(), isEmpty);
    expect(await d.cursor(), 0);

    // Same with a re-login as the same user (owner restored, fresh DB): the old
    // exchange would set a cursor past rows this DB never got.
    await d.db.updateSyncState(const SyncStateCompanion(ownerUserId: Value(userA)));
    await d.engine.sync();
    expect(await d.cursor(), server.seq);
    server.seed('books', bookJson('remote-3', 'Remoto 3'));
    api.onRequest = (_) async {
      api.onRequest = null;
      await wipeLocalData(d.db);
      await d.db.updateSyncState(const SyncStateCompanion(ownerUserId: Value(userA)));
    };
    await expectLater(d.engine.sync(), throwsA(isA<SyncSuperseded>()));
    expect(await d.allBooks(), isEmpty);
    expect(await d.cursor(), 0);

    // Another account now owns the DB: this engine must not even push.
    await d.db.updateSyncState(const SyncStateCompanion(ownerUserId: Value(userB)));
    final calls = api.calls;
    await expectLater(d.engine.sync(), throwsA(isA<SyncSuperseded>()));
    expect(api.calls, calls);
  });

  test('sync is single-flight', () async {
    setUpDevice();
    await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'A'));
    final f1 = d.engine.sync();
    final f2 = d.engine.sync();
    expect(identical(f1, f2), isTrue);
    await Future.wait([f1, f2]);
    expect(api.calls, 1);
  });
}

UserBooksCompanion userBookFromCompanion(JsonMap j, {required bool dirty}) => UserBooksCompanion.insert(
  id: j['id'] as String,
  bookId: j['book_id'] as String,
  status: j['status'] as String,
  modifiedAt: j['modified_at'] as int,
  dirty: Value(dirty),
);
