import 'package:drift/drift.dart' show driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/hlc.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/local_writer.dart';
import 'package:sorvil/data/shelf_repository.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/features/logging/log_reading_sheet.dart';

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

  testWidgets('log_after_midnight_uses_new_day', (tester) async {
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
      await ShelfRepository(db, writer).setStatus(
        userId: user.id,
        bookId: bookId,
        status: ReadingStatus.reading,
        today: '2026-12-01',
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
        child: MaterialApp(
          home: Scaffold(
            body: Builder(
              builder: (context) => TextButton(
                onPressed: () => showLogReadingSheet(context, bookId: bookId),
                child: const Text('Abrir'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('Abrir'));
    await settle(tester);
    expect(find.text('Hoje, 07/12/2026'), findsOneWidget);

    // The sheet stays open across midnight; the date was not picked by hand.
    clock.set(DateTime(2026, 12, 8, 0, 5));
    await tester.enterText(find.byType(TextField), '12');
    await tester.tap(find.text('Salvar'));
    await settle(tester);

    final sessions = (await tester.runAsync(() => db.select(db.readingSessions).get()))!;
    expect(sessions.single.pages, 12);
    expect(sessions.single.date, '2026-12-08');

    await tester.pumpWidget(const SizedBox());
    await closeDb(tester, db);
  });
}
