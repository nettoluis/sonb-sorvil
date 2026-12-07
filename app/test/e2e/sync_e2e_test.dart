// End-to-end sync test against a REAL sorvil-server (plan: Tarefa 5).
//
// Run:
//   cargo run -p sorvil-server   (with a temp DATABASE_URL)  # in another terminal
//   SORVIL_E2E_URL=http://127.0.0.1:8080 flutter test test/e2e
//
// Skipped when SORVIL_E2E_URL is not set.
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/api/client.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/auth/session.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/domain/reading_log.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/domain/streak.dart';

import '../support/device.dart';

final String? baseUrl = Platform.environment['SORVIL_E2E_URL'];

const day = '2026-12-06';

/// A valid, run-unique ISBN-13 so the test also works against a reused server DB
/// (the catalog is shared and keyed by ISBN-derived ids).
final String isbn = () {
  final digits = '978${DateTime.now().microsecondsSinceEpoch % 1000000000}'
      .padRight(12, '0')
      .substring(0, 12);
  var sum = 0;
  for (var i = 0; i < 12; i++) {
    sum += int.parse(digits[i]) * (i.isEven ? 1 : 3);
  }
  return '$digits${(10 - sum % 10) % 10}';
}();

class Account {
  Account(this.auth);
  final AuthResponse auth;
  String get userId => auth.user.id;

  /// A new "phone" for this account: its own session, dio client and in-memory DB.
  Device device({DateTime? now}) {
    final session = SessionHolder(
      MemoryTokenStore(),
      StoredSession(
        user: auth.user,
        serverUrl: baseUrl!,
        accessToken: auth.accessToken,
        refreshToken: auth.refreshToken,
      ),
    );
    final client = ApiClient(baseUrl: baseUrl!, session: session);
    return Device(userId: userId, api: client.sync, now: now);
  }
}

Future<Account> register(String tag) async {
  final api = publicAuthApi(baseUrl!);
  final email = '$tag-${DateTime.now().microsecondsSinceEpoch}@e2e.test';
  return Account(
    await api.register(
      email: email,
      password: 'senha-forte-123',
      displayName: tag,
    ),
  );
}

Future<Account> login(Account a) async {
  final api = publicAuthApi(baseUrl!);
  return Account(
    await api.login(email: a.auth.user.email, password: 'senha-forte-123'),
  );
}

Map<String, int> pagesByDate(List<SessionRow> sessions) {
  final m = <String, int>{};
  for (final s in sessions.where((s) => !s.deleted)) {
    m[s.date] = (m[s.date] ?? 0) + s.pages;
  }
  return m;
}

void main() {
  final skip = baseUrl == null ? 'SORVIL_E2E_URL not set' : null;

  test(
    'two_devices_converge_with_clock_skew_and_shared_catalog',
    () async {
      final alice = await register('alice');
      final aliceOnB = await login(alice);
      final bob = await register('bob');

      final a = alice.device(now: DateTime(2026, 12, 6, 20, 0));
      final b = aliceOnB.device(
        now: DateTime(2026, 12, 6, 20, 10),
      ); // clock 10 min ahead
      final c = bob.device(now: DateTime(2026, 12, 6, 20, 0));
      addTearDown(() async {
        await a.close();
        await b.close();
        await c.close();
      });

      // A: adds a book by ISBN, starts it and logs 30 pages.
      final bookId = await a.books.createBook(
        createdBy: alice.userId,
        draft: BookDraft(
          title: 'Livro E2E',
          authors: const ['Autora'],
          isbn13: isbn,
          pageCount: 300,
        ),
      );
      expect(bookId, bookIdForIsbn(isbn));
      await a.shelf.setStatus(
        userId: alice.userId,
        bookId: bookId,
        status: ReadingStatus.reading,
        today: day,
      );
      await a.sessions.logReading(
        userId: alice.userId,
        bookId: bookId,
        mode: LogMode.pages,
        value: 30,
        date: day,
      );
      await a.engine.sync();

      // B: first sync pulls everything A pushed.
      await b.engine.sync();
      expect((await b.book(bookId))?.title, 'Livro E2E');
      expect(pagesByDate(await b.allSessions())[day], 30);

      // Concurrent offline edits: B logs 10 pages and finishes the book; A (later in
      // real time, but its clock is behind) abandons it.
      await b.sessions.logReading(
        userId: alice.userId,
        bookId: bookId,
        mode: LogMode.pages,
        value: 10,
        date: day,
      );
      await b.shelf.setStatus(
        userId: alice.userId,
        bookId: bookId,
        status: ReadingStatus.finished,
        today: day,
      );
      a.clock.advance(const Duration(minutes: 2));
      await a.shelf.setStatus(
        userId: alice.userId,
        bookId: bookId,
        status: ReadingStatus.abandoned,
        today: day,
      );

      await b.engine.sync();
      await a.engine.sync();
      await b.engine.sync();

      final ubId = userBookId(alice.userId, bookId);
      final ubA = await a.userBook(ubId);
      final ubB = await b.userBook(ubId);
      // Converged: same status on both devices (LWW picks one of the concurrent edits).
      expect(ubA!.status, ubB!.status);
      expect([
        ReadingStatus.finished.wire,
        ReadingStatus.abandoned.wire,
      ], contains(ubA.status));
      expect(ubA.modifiedAt, ubB.modifiedAt);
      // Sessions are append-only: nothing lost.
      expect(pagesByDate(await a.allSessions())[day], 40);
      expect(pagesByDate(await b.allSessions())[day], 40);
      expect(
        computeStreak(pagesByDate(await a.allSessions()), today: day).current,
        computeStreak(pagesByDate(await b.allSessions()), today: day).current,
      );

      // Causality: A has now SEEN B's row (stamped by a clock 10 min ahead). A new
      // edit on A must win even though A's wall clock is behind.
      await a.shelf.setStatus(
        userId: alice.userId,
        bookId: bookId,
        status: ReadingStatus.reading,
        today: day,
      );
      await a.engine.sync();
      await b.engine.sync();
      expect((await a.userBook(ubId))!.status, ReadingStatus.reading.wire);
      expect((await b.userBook(ubId))!.status, ReadingStatus.reading.wire);

      // Nothing left dirty after a full round.
      for (final d in [a, b]) {
        expect((await d.allBooks()).where((r) => r.dirty), isEmpty);
        expect((await d.allUserBooks()).where((r) => r.dirty), isEmpty);
        expect((await d.allSessions()).where((r) => r.dirty), isEmpty);
      }

      // Friend: shared catalog is visible, Alice's shelf and sessions are not.
      await c.engine.sync();
      expect((await c.book(bookId))?.title, 'Livro E2E');
      expect(await c.allUserBooks(), isEmpty);
      expect(await c.allSessions(), isEmpty);

      // Friend adds the same ISBN "offline" (same derived id) and edits the title:
      // a single catalog row everywhere, last writer wins.
      c.clock.advance(const Duration(hours: 1));
      final cBookId = await c.books.createBook(
        createdBy: bob.userId,
        draft: BookDraft(title: 'ignored: already in catalog', isbn13: isbn),
      );
      expect(cBookId, bookId);
      await c.books.updateBook(
        bookId,
        BookDraft(
          title: 'Livro E2E (2ª ed.)',
          authors: const ['Autora'],
          isbn13: isbn,
          pageCount: 320,
        ),
      );
      await c.engine.sync();
      await a.engine.sync();
      expect((await a.allBooks()).where((r) => r.isbn13 == isbn).length, 1);
      expect((await a.book(bookId))?.title, 'Livro E2E (2ª ed.)');
      expect((await c.allBooks()).where((r) => r.syncError != null), isEmpty);
    },
    skip: skip,
    timeout: const Timeout(Duration(minutes: 2)),
  );
}
