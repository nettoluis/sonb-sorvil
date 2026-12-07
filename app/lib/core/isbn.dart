/// ISBN helpers (docs/api.md "ISBN"). Pure Dart.
library;

final _separators = RegExp(r'[\s-]');
final _digits13 = RegExp(r'^\d{13}$');
final _isbn10 = RegExp(r'^\d{9}[\dXx]$');

/// Normalizes user input to an ISBN-13: strips hyphens/spaces, accepts ISBN-10
/// (with `X`/`x` check digit) and converts it. Returns null when invalid.
String? normalizeIsbn(String raw) {
  final s = raw.replaceAll(_separators, '');
  if (_isbn10.hasMatch(s)) {
    if (!_isbn10ChecksumOk(s)) return null;
    final body = '978${s.substring(0, 9)}';
    return body + _isbn13CheckDigit(body).toString();
  }
  if (_digits13.hasMatch(s)) {
    if (!(s.startsWith('978') || s.startsWith('979'))) return null;
    if (_isbn13CheckDigit(s.substring(0, 12)) != _digit(s, 12)) return null;
    return s;
  }
  return null;
}

/// True for a scanned EAN-13 that is a valid ISBN (978/979 prefix + checksum).
bool isIsbnBarcode(String code) =>
    _digits13.hasMatch(code) && normalizeIsbn(code) == code;

/// ISBN-10 form of a 978-prefixed ISBN-13, or null (979 has no ISBN-10).
String? isbn13To10(String isbn13) {
  if (!_digits13.hasMatch(isbn13) || !isbn13.startsWith('978')) return null;
  final body = isbn13.substring(3, 12);
  var sum = 0;
  for (var i = 0; i < 9; i++) {
    sum += _digit(body, i) * (10 - i);
  }
  final check = (11 - sum % 11) % 11;
  return body + (check == 10 ? 'X' : check.toString());
}

int _digit(String s, int i) => s.codeUnitAt(i) - 48;

bool _isbn10ChecksumOk(String s) {
  var sum = 0;
  for (var i = 0; i < 10; i++) {
    final c = s[i];
    final v = (i == 9 && (c == 'X' || c == 'x')) ? 10 : _digit(s, i);
    sum += v * (10 - i);
  }
  return sum % 11 == 0;
}

int _isbn13CheckDigit(String first12) {
  var sum = 0;
  for (var i = 0; i < 12; i++) {
    sum += _digit(first12, i) * (i.isEven ? 1 : 3);
  }
  return (10 - sum % 10) % 10;
}
