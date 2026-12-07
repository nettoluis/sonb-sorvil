/// `user_books.status` values with pt-BR labels.
enum ReadingStatus {
  reading('reading', 'Lendo'),
  wantToRead('want_to_read', 'Quero ler'),
  finished('finished', 'Lidos'),
  abandoned('abandoned', 'Abandonados');

  const ReadingStatus(this.wire, this.tabLabel);

  final String wire;
  final String tabLabel;

  static ReadingStatus? fromWire(String? s) {
    for (final v in values) {
      if (v.wire == s) return v;
    }
    return null;
  }

  String get singular => switch (this) {
    reading => 'Lendo',
    wantToRead => 'Quero ler',
    finished => 'Lido',
    abandoned => 'Abandonado',
  };
}
