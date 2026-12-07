import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/core/clock.dart';

void main() {
  testWidgets('today_provider_refreshes_at_midnight', (tester) async {
    final clock = FakeClock(DateTime(2026, 12, 7, 23, 59));
    await tester.pumpWidget(
      ProviderScope(
        overrides: [clockProvider.overrideWithValue(clock)],
        child: MaterialApp(home: Consumer(builder: (_, ref, _) => Text(ref.watch(todayProvider)))),
      ),
    );
    expect(find.text('2026-12-07'), findsOneWidget);

    // The app stays in the foreground: wall clock and timers move together.
    Future<void> elapse(Duration d) async {
      clock.advance(d);
      await tester.pump(d);
      await tester.pump();
    }

    await elapse(const Duration(seconds: 30));
    expect(find.text('2026-12-07'), findsOneWidget);
    await elapse(const Duration(seconds: 31)); // 00:00:01
    expect(find.text('2026-12-08'), findsOneWidget);
    // Re-armed for the next midnight.
    await elapse(const Duration(hours: 24));
    expect(find.text('2026-12-09'), findsOneWidget);
  });
}
