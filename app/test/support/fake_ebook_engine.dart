// In-memory EbookEngine for VM tests (the Rust library is not loaded there).
import 'dart:typed_data';

import 'package:sorvil/features/reader/ebook_engine.dart';

class FakeEbookDocument implements EbookDocument {
  FakeEbookDocument({required this.info, required this.sections, this.resources = const {}});

  @override
  final EbookInfo info;
  final List<EbookSection> sections;
  final Map<String, Uint8List> resources;
  bool disposed = false;
  final loads = <int>[];

  @override
  Future<EbookSection> section(int index) async {
    loads.add(index);
    if (index < 0 || index >= sections.length) throw EbookException('not_found', 'section $index');
    return sections[index];
  }

  @override
  Future<Uint8List> resource(String id) async => resources[id] ?? (throw EbookException('not_found', id));

  @override
  Future<Uint8List?> cover() async => null;

  @override
  Future<List<int>> sectionCharCounts() async => [for (final s in sections) s.charCount];

  @override
  void dispose() => disposed = true;
}

class FakeEbookEngine implements EbookEngine {
  FakeEbookEngine({required this.hash, this.document, this.openError});

  /// Returned by [contentHash] for any path.
  String hash;
  FakeEbookDocument Function()? document;

  /// When set, [open] throws `EbookException(openError)`.
  String? openError;
  final opened = <String>[];
  FakeEbookDocument? last;

  @override
  Future<String> contentHash(String path) async => hash;

  @override
  Future<EbookDocument> open(String path) async {
    opened.add(path);
    final err = openError;
    if (err != null) throw EbookException(err);
    return last = document!();
  }
}

/// A one-section book whose metadata carries [identifiers].
FakeEbookDocument simpleBook({
  String title = 'Livro de teste',
  List<String> authors = const ['Autora'],
  List<String> identifiers = const [],
}) => FakeEbookDocument(
  info: EbookInfo(
    format: 'epub',
    title: title,
    authors: authors,
    language: 'pt',
    publisher: 'Editora',
    identifiers: identifiers,
    sectionCount: 1,
  ),
  sections: [
    EbookSection(index: 0, blocks: const [EbookBlock.paragraph([EbookSpan('Era uma vez.')])]),
  ],
);
