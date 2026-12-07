import 'package:drift/drift.dart' show Value, driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/hlc.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/local_writer.dart';
import 'package:sorvil/features/book/book_detail_screen.dart';

const user = ApiUser(id: 'u1', email: 'ana@exemplo.com', displayName: 'Ana Souza');

/// Lets real async work (drift transactions) run between fake-time pumps.
Future<void> settle(WidgetTester tester, {int rounds = 10}) async {
  for (var i = 0; i < rounds; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 5)));
    await tester.pump(const Duration(milliseconds: 50));
  }
}

/// Closes [db] from the fake-async zone: drift work started there (by a tap)
/// waits on fake time, so awaiting the close inside `runAsync` would hang.
Future<void> closeDb(WidgetTester tester, AppDatabase db) async {
  var closed = false;
  db.close().whenComplete(() => closed = true);
  for (var i = 0; i < 200 && !closed; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 5)));
    await tester.pump(const Duration(milliseconds: 10));
  }
  expect(closed, isTrue);
}

void main() {
  setUpAll(() => driftRuntimeOptions.dontWarnAboutMultipleDatabases = true);

  testWidgets('status changes after midnight use the new day', (tester) async {
    final clock = FakeClock(DateTime(2026, 12, 7, 23, 58));
    final db = AppDatabase(NativeDatabase.memory());
    final hlc = Hlc(db, clock);
    final writer = LocalWriter(db, hlc);
    late String bookId;
    await tester.runAsync(() async {
      bookId = await BooksRepository(db, writer, hlc).createBook(
        createdBy: user.id,
        draft: const BookDraft(title: 'Dom Casmurro', pageCount: 200),
      );
    });

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          databaseProvider.overrideWithValue(db),
          clockProvider.overrideWithValue(clock),
          apiClientProvider.overrideWithValue(null),
          currentUserProvider.overrideWithValue(user),
          localWriterProvider.overrideWithValue(writer),
        ],
        child: MaterialApp(home: BookDetailScreen(bookId: bookId)),
      ),
    );
    await settle(tester);
    Future<UserBookRow> entry() async => (await tester.runAsync(
      () => (db.select(db.userBooks)..where((t) => t.id.equals(userBookId(user.id, bookId)))).getSingle(),
    ))!;

    // The screen was built before midnight and is still open.
    clock.set(DateTime(2026, 12, 8, 0, 5));
    await tester.tap(find.text('Começar a ler'));
    await settle(tester);
    expect((await entry()).startedOn, '2026-12-08');

    clock.set(DateTime(2026, 12, 8, 0, 10));
    await tester.tap(find.text('Concluir'));
    await settle(tester);
    expect((await entry()).finishedOn, '2026-12-08');

    await tester.pumpWidget(const SizedBox());
    await closeDb(tester, db);
  });

  testWidgets('malformed or future synced dates still open the date picker', (tester) async {
    final clock = FakeClock(DateTime(2026, 12, 7, 20));
    final db = AppDatabase(NativeDatabase.memory());
    final hlc = Hlc(db, clock);
    final writer = LocalWriter(db, hlc);
    late String bookId;
    await tester.runAsync(() async {
      bookId = await BooksRepository(db, writer, hlc).createBook(
        createdBy: user.id,
        draft: const BookDraft(title: 'Dom Casmurro', pageCount: 200),
      );
      // As pulled from the server, which does not validate date formats.
      await db.into(db.userBooks).insert(
        UserBooksCompanion.insert(
          id: userBookId(user.id, bookId),
          bookId: bookId,
          status: 'finished',
          startedOn: const Value('ontem'),
          finishedOn: const Value('2099-01-01'),
          modifiedAt: 1,
        ),
      );
    });

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          databaseProvider.overrideWithValue(db),
          clockProvider.overrideWithValue(clock),
          apiClientProvider.overrideWithValue(null),
          currentUserProvider.overrideWithValue(user),
          localWriterProvider.overrideWithValue(writer),
        ],
        child: MaterialApp(home: BookDetailScreen(bookId: bookId)),
      ),
    );
    await settle(tester);

    for (final (chip, title) in [('Início: ontem', 'Começou a ler em'), ('Fim: 01/01/2099', 'Terminou em')]) {
      await tester.tap(find.text(chip));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.text(title), findsOneWidget, reason: 'picker opened at today');
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
    }

    await tester.pumpWidget(const SizedBox());
    await closeDb(tester, db);
  });
}
