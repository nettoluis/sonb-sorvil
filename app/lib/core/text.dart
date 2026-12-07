/// Case- and accent-insensitive matching for local search. Pure Dart.
library;

const _from = 'áàâãäåçéèêëíìîïñóòôõöúùûüýÿ';
const _to = 'aaaaaaceeeeiiiinooooouuuuyy';

String foldForSearch(String s) {
  final lower = s.toLowerCase();
  final out = StringBuffer();
  for (final rune in lower.runes) {
    final ch = String.fromCharCode(rune);
    final i = _from.indexOf(ch);
    out.write(i >= 0 ? _to[i] : ch);
  }
  return out.toString();
}

/// Up to two initials for a cover placeholder ("O Senhor dos Anéis" -> "SA").
String titleInitials(String title) {
  const stop = {'o', 'a', 'os', 'as', 'um', 'uma', 'de', 'do', 'da', 'dos', 'das', 'e', 'the', 'of'};
  final words = title
      .split(RegExp(r'\s+'))
      .where((w) => w.isNotEmpty && RegExp(r'[\p{L}\p{N}]', unicode: true).hasMatch(w))
      .toList();
  final significant = words.where((w) => !stop.contains(w.toLowerCase())).toList();
  final pick = significant.isNotEmpty ? significant : words;
  if (pick.isEmpty) return '?';
  String first(String w) => String.fromCharCode(w.runes.firstWhere((r) {
    final c = String.fromCharCode(r);
    return RegExp(r'[\p{L}\p{N}]', unicode: true).hasMatch(c);
  }, orElse: () => w.runes.first)).toUpperCase();
  return pick.length == 1 ? first(pick[0]) : '${first(pick[0])}${first(pick[1])}';
}

/// Stable small hash (FNV-1a) used to pick placeholder colors.
int stableHash(String s) {
  var h = 0x811c9dc5;
  for (final c in s.codeUnits) {
    h ^= c;
    h = (h * 0x01000193) & 0xffffffff;
  }
  return h;
}
