/// The e-book engine as the reader sees it: a pure-Dart model of the normalized
/// document (mirrors `reader_core`, docs/api.md) behind an interface, so reader and
/// import logic run in VM tests with a fake; the real implementation calls the
/// Rust bridge (`frb_ebook_engine.dart`).
library;

import 'dart:typed_data';

/// Span style bits (same values as `reader_core::style`).
abstract final class SpanStyle {
  static const bold = 1;
  static const italic = 2;
  static const underline = 4;
  static const mono = 8;
  static const sup = 16;
  static const sub = 32;
}

enum BlockKind { heading, paragraph, quote, listItem, pre, image, separator }

enum BlockAlign { start, center, end, justify }

class EbookSpan {
  const EbookSpan(this.text, {this.style = 0, this.link});
  final String text;
  final int style;

  /// `sorvil://section/{i}[#anchor]` for internal links; external URLs verbatim.
  final String? link;

  bool has(int bit) => style & bit != 0;
}

class EbookBlock {
  const EbookBlock({
    required this.kind,
    this.level = 0,
    this.align = BlockAlign.start,
    this.ordered = false,
    this.depth = 0,
    this.spans = const [],
    this.text = '',
    this.resourceId = '',
    this.alt,
  });

  const EbookBlock.paragraph(List<EbookSpan> spans, {BlockAlign align = BlockAlign.start})
    : this(kind: BlockKind.paragraph, spans: spans, align: align);

  const EbookBlock.heading(int level, List<EbookSpan> spans)
    : this(kind: BlockKind.heading, level: level, spans: spans);

  final BlockKind kind;

  /// Heading level (1 = h1).
  final int level;
  final BlockAlign align;
  final bool ordered;

  /// List nesting, 0-based.
  final int depth;
  final List<EbookSpan> spans;

  /// `pre` text.
  final String text;
  final String resourceId;
  final String? alt;

  bool get isText => kind != BlockKind.image && kind != BlockKind.separator;

  /// Text laid out for this block (spans joined, or the `pre` text); empty for
  /// images and separators.
  String get plainText => switch (kind) {
    BlockKind.pre => text,
    BlockKind.image || BlockKind.separator => '',
    _ => spans.length == 1 ? spans.first.text : spans.map((s) => s.text).join(),
  };

  /// UTF-16 units, as `reader_core::Block::char_count`: images and separators
  /// count 1.
  int get charCount => switch (kind) {
    BlockKind.image || BlockKind.separator => 1,
    BlockKind.pre => text.length,
    _ => spans.fold(0, (n, s) => n + s.text.length),
  };
}

class EbookSection {
  EbookSection({required this.index, required this.blocks, this.anchors = const {}, int? charCount})
    : charCount = charCount ?? blocks.fold<int>(0, (n, b) => n + b.charCount);

  final int index;
  final List<EbookBlock> blocks;

  /// Element id -> block index.
  final Map<String, int> anchors;
  final int charCount;
}

class TocItem {
  const TocItem({required this.title, required this.level, required this.section, this.anchor});
  final String title;

  /// 1-based.
  final int level;
  final int section;
  final String? anchor;
}

class EbookInfo {
  const EbookInfo({
    required this.format,
    required this.title,
    this.authors = const [],
    this.language,
    this.publisher,
    this.description,
    this.identifiers = const [],
    this.toc = const [],
    required this.sectionCount,
  });

  /// `epub`, `mobi6` or `kf8`.
  final String format;
  final String title;
  final List<String> authors;
  final String? language;
  final String? publisher;
  final String? description;
  final List<String> identifiers;
  final List<TocItem> toc;
  final int sectionCount;
}

/// An engine failure with a stable [code]: `drm`, `unsupported_format`,
/// `malformed`, `not_found`, `too_large`, `io` (or `unknown`).
class EbookException implements Exception {
  const EbookException(this.code, [this.detail]);
  final String code;
  final String? detail;

  /// Friendly pt-BR message for the UI.
  String get message => ebookErrorMessage(code);

  @override
  String toString() => 'EbookException($code${detail == null ? '' : ': $detail'})';
}

String ebookErrorMessage(String code) => switch (code) {
  'drm' => 'Este livro tem DRM e não pode ser aberto.',
  'unsupported_format' => 'Formato ainda não suportado.',
  'malformed' => 'Arquivo corrompido ou inválido.',
  'not_found' => 'Parte do livro não foi encontrada. O arquivo pode estar corrompido.',
  'too_large' => 'O arquivo excede os limites de segurança e não pode ser aberto.',
  'io' => 'Não foi possível ler o arquivo.',
  'missing_file' => 'Importe o arquivo deste livro neste aparelho.',
  'bad_extension' => 'Escolha um arquivo EPUB, MOBI ou AZW3.',
  _ => 'Não foi possível abrir o livro.',
};

/// An opened book. Every call may throw [EbookException].
abstract class EbookDocument {
  EbookInfo get info;
  Future<EbookSection> section(int index);
  Future<Uint8List> resource(String id);
  Future<Uint8List?> cover();

  /// UTF-16 char count of every section.
  Future<List<int>> sectionCharCounts();

  /// Frees the native handle.
  void dispose();
}

abstract class EbookEngine {
  /// Opens a file (format detected from its content).
  Future<EbookDocument> open(String path);

  /// SHA-256 hex of the file.
  Future<String> contentHash(String path);
}
