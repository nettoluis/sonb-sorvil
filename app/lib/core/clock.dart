/// Injectable wall clock so time-dependent logic (HLC, "today") is testable.
abstract class Clock {
  const Clock();
  DateTime now();
  int nowMs() => now().millisecondsSinceEpoch;
}

class SystemClock extends Clock {
  const SystemClock();
  @override
  DateTime now() => DateTime.now();
}

class FakeClock extends Clock {
  FakeClock(this._now);
  DateTime _now;
  @override
  DateTime now() => _now;
  void set(DateTime value) => _now = value;
  void advance(Duration d) => _now = _now.add(d);
}
