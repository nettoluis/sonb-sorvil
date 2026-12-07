import 'package:drift/drift.dart' show Value, driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/dates.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/hlc.dart';
import 'package:sorvil/data/local_writer.dart';
import 'package:sorvil/data/sessions_repository.dart';
import 'package:sorvil/domain/streak.dart';
import 'package:sorvil/features/stats/stats_screen.dart';
import 'package:sorvil/ui/charts.dart';

const user = ApiUser(id: 'u1', email: 'ana@exemplo.com', displayName: 'Ana Souza');

/// Lets real async work (drift queries) run between fake-time pumps.
Future<void> settle(WidgetTester tester, {int rounds = 10}) async {
  for (var i = 0; i < rounds; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 5)));
    await tester.pump(const Duration(milliseconds: 50));
  }
}

/// Closes [db] from the fake-async zone: drift work started there waits on fake
/// time, so awaiting the close inside `runAsync` would hang.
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

  test('tryParseDay accepts only real yyyy-MM-dd dates', () {
    expect(tryParseDay('2026-12-07'), DateTime.utc(2026, 12, 7));
    expect(tryParseDay('2024-02-29'), DateTime.utc(2024, 2, 29));
    for (final bad in ['', 'ontem', '2026-12-7', '2026-13-01', '2026-02-30', '2026-12-07T10:00', '12/07/2026']) {
      expect(tryParseDay(bad), isNull, reason: bad);
    }
  });

  testWidgets('malformed_dates_are_ignored_in_stats_and_streak', (tester) async {
    final clock = FakeClock(DateTime(2026, 12, 7, 20));
    final db = AppDatabase(NativeDatabase.memory());
    final writer = LocalWriter(db, Hlc(db, clock));
    // Rows as pulled from the server, which does not validate date formats.
    await tester.runAsync(() async {
      var n = 0;
      Future<void> session(String date, int pages) => db.into(db.readingSessions).insert(
        ReadingSessionsCompanion.insert(
          id: 's${n++}',
          bookId: 'b1',
          date: date,
          pages: pages,
          source: 'manual',
          createdAt: 0,
          modifiedAt: 1,
        ),
      );
      await session('2026-12-06', 10);
      await session('2026-12-07', 5);
      for (final bad in ['ontem', '2026-12-7', '2026-13-01', '2026-02-30', '']) {
        await session(bad, 100);
      }
      Future<void> finished(String id, String? finishedOn) => db.into(db.userBooks).insert(
        UserBooksCompanion.insert(
          id: id,
          bookId: id,
          status: 'finished',
          finishedOn: Value(finishedOn),
          modifiedAt: 1,
        ),
      );
      await finished('f1', '2026-11-20');
      await finished('f2', 'dez');
      await finished('f3', '2026/12');
    });

    // The data layer skips the malformed sessions; streak math works on the rest.
    final byDate = (await tester.runAsync(
      () => SessionsRepository(db, writer, clock: clock).watchPagesByDate().first,
    ))!;
    expect(byDate, {'2026-12-06': 10, '2026-12-07': 5});
    final streak = computeStreak(byDate, today: '2026-12-07');
    expect((streak.current, streak.longest), (2, 2));

    tester.view.physicalSize = const Size(400, 1600); // the whole screen, chart included
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          databaseProvider.overrideWithValue(db),
          clockProvider.overrideWithValue(clock),
          apiClientProvider.overrideWithValue(null),
          currentUserProvider.overrideWithValue(user),
          localWriterProvider.overrideWithValue(writer),
        ],
        child: const MaterialApp(home: StatsScreen()),
      ),
    );
    await settle(tester);

    expect(tester.takeException(), isNull);
    Finder tile(String value, String label) =>
        find.ancestor(of: find.text(value), matching: find.ancestor(of: find.text(label), matching: find.byType(Card)));
    expect(tile('2', 'dias seguidos'), findsOneWidget);
    expect(tile('15', 'páginas no total'), findsOneWidget, reason: 'malformed sessions are not counted');
    expect(find.textContaining('Você leu em 2 dias'), findsOneWidget);
    // Books finished per month: only the valid finished_on counts.
    expect(find.text('dez/2026: 0 livros concluídos'), findsOneWidget);
    final bars = tester.getRect(find.descendant(of: find.byType(SimpleBars), matching: find.byType(CustomPaint)));
    await tester.tapAt(Offset(bars.left + bars.width * 4.5 / 6, bars.center.dy)); // nov
    await tester.pump();
    expect(find.text('nov/2026: 1 livro concluído'), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    await closeDb(tester, db);
  });
}
