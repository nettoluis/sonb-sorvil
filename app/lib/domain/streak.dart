/// Reading streak and page statistics (docs/api.md "Sequência e páginas").
/// Pure functions over a map of local date (`yyyy-MM-dd`) -> pages read that day.
library;

import 'dart:math' as math;

import '../core/dates.dart';

class StreakInfo {
  const StreakInfo({
    required this.current,
    required this.readToday,
    required this.longest,
  });

  /// Consecutive days with reading, ending today (or yesterday if today is pending).
  final int current;
  final bool readToday;
  final int longest;

  /// The streak is still alive (it only breaks when a whole day passes without reading).
  bool get alive => current > 0;
}

bool _counts(Map<String, int> pages, String day) => (pages[day] ?? 0) > 0;

StreakInfo computeStreak(
  Map<String, int> pagesByDate, {
  required String today,
}) {
  final readToday = _counts(pagesByDate, today);
  var day = readToday ? today : addDays(today, -1);
  var current = 0;
  while (_counts(pagesByDate, day)) {
    current++;
    day = addDays(day, -1);
  }
  return StreakInfo(
    current: current,
    readToday: readToday,
    longest: math.max(longestStreak(pagesByDate), current),
  );
}

int longestStreak(Map<String, int> pagesByDate) {
  // Synced dates are not validated by the server: skip anything that isn't yyyy-MM-dd.
  final days =
      pagesByDate.entries
          .where((e) => e.value > 0 && tryParseDay(e.key) != null)
          .map((e) => e.key)
          .toList()
        ..sort();
  var best = 0;
  var run = 0;
  String? prev;
  for (final d in days) {
    run = (prev != null && daysBetween(prev, d) == 1) ? run + 1 : 1;
    best = math.max(best, run);
    prev = d;
  }
  return best;
}

class GoalProgress {
  const GoalProgress(this.pages, this.goal);
  final int pages;
  final int goal;
  double get fraction => goal <= 0 ? (pages > 0 ? 1 : 0) : pages / goal;
  bool get reached => goal > 0 && pages >= goal;
}

GoalProgress goalProgress(
  Map<String, int> pagesByDate, {
  required String today,
  required int goal,
}) => GoalProgress(pagesByDate[today] ?? 0, goal);

class HeatDay {
  const HeatDay(this.date, this.pages, {this.isFuture = false});
  final String date;
  final int pages;
  final bool isFuture;
}

/// [weeks] Monday-first columns ending with the current week; 7 cells per column,
/// column-major (index = week * 7 + weekday). Days after [today] are flagged future.
List<HeatDay> heatmap(
  Map<String, int> pagesByDate, {
  required String today,
  int weeks = 12,
}) {
  final weekday = parseDay(today).weekday; // 1 = Monday
  final start = addDays(today, -(weekday - 1) - 7 * (weeks - 1));
  return List.generate(weeks * 7, (i) {
    final d = addDays(start, i);
    return HeatDay(d, pagesByDate[d] ?? 0, isFuture: d.compareTo(today) > 0);
  });
}

/// Sum of pages in the inclusive date range.
int pagesBetween(Map<String, int> pagesByDate, String from, String to) {
  var total = 0;
  pagesByDate.forEach((d, p) {
    if (d.compareTo(from) >= 0 && d.compareTo(to) <= 0) total += p;
  });
  return total;
}
