const _words = [
  'leitura', 'de', 'um', 'livro', 'Capitu', 'olhos', 'ressaca', 'Bentinho', 'e', 'o', //
  'seminário', 'mar', 'casa', 'Matacavalos', 'tarde', 'ação', 'memória', 'a', 'da', 'velhice',
];

/// Deterministic pseudo-prose of roughly [chars] UTF-16 units.
String prose(int chars, {int seed = 1}) {
  final b = StringBuffer();
  var i = seed;
  while (b.length < chars) {
    i = (i * 1103515245 + 12345) & 0x7fffffff;
    b.write(_words[i % _words.length]);
    b.write(i % 13 == 0 ? '. ' : ' ');
  }
  return b.toString().trimRight();
}
