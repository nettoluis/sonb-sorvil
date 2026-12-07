import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/dates.dart';
import 'package:sorvil/domain/streak.dart';

void main() {
  test('streak_counts_consecutive_days', () {
    final pages = {
      '2026-12-01': 5,
      '2026-12-02': 10,
      '2026-12-03': 1,
      '2026-12-04': 12,
    };
    final s = computeStreak(pages, today: '2026-12-04');
    expect(s.current, 4);
    expect(s.readToday, isTrue);
    expect(s.alive, isTrue);
  });

  test('streak_alive_if_read_yesterday_not_today', () {
    final pages = {'2026-12-02': 3, '2026-12-03': 7};
    final s = computeStreak(pages, today: '2026-12-04');
    expect(s.current, 2);
    expect(s.readToday, isFalse);
    expect(s.alive, isTrue);
  });

  test('streak_broken_after_gap', () {
    final pages = {'2026-12-01': 3, '2026-12-02': 7};
    final s = computeStreak(pages, today: '2026-12-04');
    expect(s.current, 0);
    expect(s.alive, isFalse);
    // Days with 0 pages do not count either.
    final s2 = computeStreak({
      '2026-12-03': 0,
      '2026-12-04': 0,
    }, today: '2026-12-04');
    expect(s2.current, 0);
    // Month and year boundaries are consecutive days.
    final s3 = computeStreak({
      '2025-12-31': 1,
      '2026-01-01': 1,
    }, today: '2026-01-01');
    expect(s3.current, 2);
  });

  test('longest_streak', () {
    final pages = {
      '2026-10-01': 1,
      '2026-10-02': 1,
      '2026-10-03': 1,
      '2026-10-05': 1,
      '2026-11-28': 1,
      '2026-11-29': 1,
      '2026-11-30': 1,
      '2026-12-01': 1,
      '2026-12-02': 0,
    };
    expect(longestStreak(pages), 4);
    expect(longestStreak({}), 0);
    expect(computeStreak(pages, today: '2026-12-02').longest, 4);
  });

  test('session_at_2359_counts_for_that_day', () {
    final lateNight = DateTime(2026, 12, 6, 23, 59, 30);
    expect(localDateString(lateNight), '2026-12-06');
    final pages = {localDateString(lateNight): 15};
    // Just after midnight the streak is still alive thanks to yesterday.
    final nextMorning = DateTime(2026, 12, 7, 0, 1);
    final s = computeStreak(pages, today: localDateString(nextMorning));
    expect(s.current, 1);
    expect(s.readToday, isFalse);
    expect(s.alive, isTrue);
  });

  test('today pages vs goal and 12-week heatmap', () {
    final pages = {'2026-12-06': 12, '2026-12-01': 30, '2026-09-01': 99};
    final g = goalProgress(pages, today: '2026-12-06', goal: 20);
    expect(g.pages, 12);
    expect(g.fraction, closeTo(0.6, 1e-9));
    final heat = heatmap(pages, today: '2026-12-06', weeks: 12);
    expect(heat.length, 12 * 7);
    // Columns are Monday-based weeks; 2026-12-06 is a Sunday, the last cell.
    expect(heat.last.date, '2026-12-06');
    expect(heat.last.pages, 12);
    expect(heat.first.date, '2026-09-14');
    expect(heat.where((d) => d.isFuture), isEmpty);
    final mid = heatmap(pages, today: '2026-12-02', weeks: 12);
    expect(mid.last.date, '2026-12-06');
    expect(mid.last.isFuture, isTrue);
    expect(mid.firstWhere((d) => d.date == '2026-12-01').pages, 30);
  });

  test('longest_streak_ignores_malformed_dates', () {
    final pages = {
      '2026-12-01': 5,
      '2026-12-02': 3,
      'lixo': 9,
      '2026-13-40': 2,
      '2026-12-03': 1,
    };
    expect(longestStreak(pages), 3);
    expect(computeStreak(pages, today: '2026-12-03').current, 3);
  });
}
