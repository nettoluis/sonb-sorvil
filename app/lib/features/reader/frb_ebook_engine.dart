import 'dart:typed_data';

import '../../src/rust/api/reader.dart' as rust;
import 'ebook_engine.dart';

/// [EbookEngine] backed by the Rust bridge (`app/rust/src/api/reader.rs`). Every
/// call runs on flutter_rust_bridge's worker pool.
class FrbEbookEngine implements EbookEngine {
  const FrbEbookEngine();

  @override
  Future<EbookDocument> open(String path) => _guard(() async {
    final handle = await rust.openBook(path: path);
    try {
      final info = _info(await rust.bookInfo(handle: handle));
      return _FrbDocument(handle, info);
    } catch (_) {
      handle.dispose();
      rethrow;
    }
  });

  @override
  Future<String> contentHash(String path) => _guard(() => rust.contentHash(path: path));
}

class _FrbDocument implements EbookDocument {
  _FrbDocument(this._handle, this.info);

  final rust.BookHandle _handle;
  bool _disposed = false;

  @override
  final EbookInfo info;

  void _check() {
    if (_disposed) throw const EbookException('io', 'book closed');
  }

  @override
  Future<EbookSection> section(int index) => _guard(() async {
    _check();
    return _section(await rust.loadSection(handle: _handle, index: index));
  });

  @override
  Future<Uint8List> resource(String id) => _guard(() {
    _check();
    return rust.loadResource(handle: _handle, id: id);
  });

  @override
  Future<Uint8List?> cover() => _guard(() {
    _check();
    return rust.bookCover(handle: _handle);
  });

  @override
  Future<List<int>> sectionCharCounts() => _guard(() async {
    _check();
    return List<int>.of(await rust.sectionCharCounts(handle: _handle));
  });

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _handle.dispose();
  }
}

Future<T> _guard<T>(Future<T> Function() body) async {
  try {
    return await body();
  } on rust.ReaderErrorDto catch (e) {
    throw EbookException(e.code, e.message);
  } on EbookException {
    rethrow;
  } catch (e) {
    throw EbookException('unknown', '$e');
  }
}

EbookInfo _info(rust.BookInfoDto d) => EbookInfo(
  format: d.format,
  title: d.title,
  authors: d.authors,
  language: d.language,
  publisher: d.publisher,
  description: d.description,
  identifiers: d.identifiers,
  toc: [
    for (final t in d.toc) TocItem(title: t.title, level: t.level, section: t.section, anchor: t.anchor),
  ],
  sectionCount: d.sectionCount,
);

const _kinds = BlockKind.values;
const _aligns = BlockAlign.values;

EbookSection _section(rust.SectionDto d) => EbookSection(
  index: d.index,
  charCount: d.charCount,
  anchors: {for (final a in d.anchors) a.id: a.block},
  blocks: [
    for (final b in d.blocks)
      EbookBlock(
        kind: b.kind < _kinds.length ? _kinds[b.kind] : BlockKind.paragraph,
        level: b.level,
        align: b.align < _aligns.length ? _aligns[b.align] : BlockAlign.start,
        ordered: b.ordered,
        depth: b.depth,
        spans: [for (final s in b.spans) EbookSpan(s.text, style: s.style, link: s.link)],
        text: b.text,
        resourceId: b.resourceId,
        alt: b.alt,
      ),
  ],
);
