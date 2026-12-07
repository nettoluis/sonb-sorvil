import 'package:drift/native.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/hlc.dart';

void main() {
  test('hlc_monotonic_with_clock_going_backwards', () async {
    final db = AppDatabase(NativeDatabase.memory());
    addTearDown(db.close);
    final clock = FakeClock(DateTime.fromMillisecondsSinceEpoch(10000));
    final hlc = Hlc(db, clock);

    expect(await hlc.next(), 10000);
    expect(await hlc.next(), 10001, reason: 'same ms -> last + 1');

    clock.set(DateTime.fromMillisecondsSinceEpoch(5000)); // clock jumps back
    expect(await hlc.next(), 10002);

    await hlc.observe(50000); // a remote device is ahead
    expect(await hlc.next(), 50001);
    await hlc.observe(100); // older remote values never lower the bound
    expect(await hlc.next(), 50002);

    clock.set(DateTime.fromMillisecondsSinceEpoch(90000));
    expect(await hlc.next(), 90000, reason: 'wall clock ahead wins');

    // Persisted: a fresh instance (app restart) with a clock behind still moves forward.
    clock.set(DateTime.fromMillisecondsSinceEpoch(1000));
    final restarted = Hlc(db, clock);
    expect(await restarted.next(), 90001);

    // Concurrent callers never get the same value.
    final values = await Future.wait(List.generate(20, (_) => restarted.next()));
    expect(values.toSet().length, 20);
  });
}
