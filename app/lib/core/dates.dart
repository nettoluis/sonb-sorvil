/// Local calendar dates as `yyyy-MM-dd` strings (the contract's `date` format) and
/// pt-BR display helpers. Arithmetic is done on UTC midnights to dodge DST.
library;

String _two(int v) => v.toString().padLeft(2, '0');

/// The device-local calendar date of [t] (a session at 23:59 belongs to that day).
String localDateString(DateTime t) {
  final l = t.isUtc ? t.toLocal() : t;
  return '${l.year.toString().padLeft(4, '0')}-${_two(l.month)}-${_two(l.day)}';
}

final _dayPattern = RegExp(r'^(\d{4})-(\d{2})-(\d{2})$');

/// Parses a `yyyy-MM-dd` calendar date into a UTC midnight; null for anything
/// else (e.g. `2026-12-7`, `2026-02-30`). Use it for dates that came from sync:
/// the server does not validate their format.
DateTime? tryParseDay(String day) {
  final m = _dayPattern.firstMatch(day);
  if (m == null) return null;
  final (y, mo, d) = (int.parse(m[1]!), int.parse(m[2]!), int.parse(m[3]!));
  final t = DateTime.utc(y, mo, d);
  return t.year == y && t.month == mo && t.day == d ? t : null;
}

/// Parses `yyyy-MM-dd` into a UTC midnight (for day arithmetic on dates known to
/// be valid, such as today). Throws [FormatException] otherwise.
DateTime parseDay(String day) => tryParseDay(day) ?? (throw FormatException('not a yyyy-MM-dd date', day));

String dayString(DateTime utcMidnight) =>
    '${utcMidnight.year.toString().padLeft(4, '0')}-${_two(utcMidnight.month)}-${_two(utcMidnight.day)}';

String addDays(String day, int days) => dayString(parseDay(day).add(Duration(days: days)));

/// Whole days from [a] to [b] (positive when b is later).
int daysBetween(String a, String b) => parseDay(b).difference(parseDay(a)).inDays;

/// `dd/MM/yyyy` for display (global UI rule).
String formatDay(String day) {
  final p = day.split('-');
  if (p.length != 3) return day;
  return '${p[2]}/${p[1]}/${p[0]}';
}

String formatDateTime(DateTime t) {
  final l = t.toLocal();
  return '${_two(l.day)}/${_two(l.month)}/${l.year} ${_two(l.hour)}:${_two(l.minute)}';
}

const monthsShortPt = [
  'jan', 'fev', 'mar', 'abr', 'mai', 'jun', 'jul', 'ago', 'set', 'out', 'nov', 'dez', //
];

const weekdaysInitialPt = ['S', 'T', 'Q', 'Q', 'S', 'S', 'D']; // Monday first
