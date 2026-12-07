import 'dart:ui';

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/features/reader/ebook_engine.dart';
import 'package:sorvil/features/reader/locator.dart';
import 'package:sorvil/features/reader/paginator.dart';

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

LayoutSpec spec({double fontSize = 16, Size page = const Size(320, 480), double lineHeight = 1.5}) =>
    LayoutSpec(pageSize: page, fontSize: fontSize, lineHeight: lineHeight);

EbookSection multiBlockSection() => EbookSection(
  index: 3,
  blocks: [
    const EbookBlock.heading(1, [EbookSpan('Capítulo primeiro — Do título')]),
    EbookBlock.paragraph([
      EbookSpan(prose(700, seed: 2)),
      const EbookSpan(' negrito ', style: SpanStyle.bold),
      const EbookSpan('itálico', style: SpanStyle.italic),
      const EbookSpan('1', style: SpanStyle.sup, link: 'sorvil://section/9#n1'),
      EbookSpan(' ${prose(500, seed: 3)}'),
    ]),
    EbookBlock.paragraph([EbookSpan('Linha um\nLinha dois\n\nLinha quatro ${prose(300, seed: 4)}')]),
    const EbookBlock(kind: BlockKind.separator),
    EbookBlock(kind: BlockKind.quote, spans: [EbookSpan(prose(400, seed: 5))]),
    for (var i = 0; i < 4; i++)
      EbookBlock(kind: BlockKind.listItem, ordered: i.isEven, depth: i % 2, spans: [EbookSpan(prose(120, seed: 6 + i))]),
    const EbookBlock(kind: BlockKind.image, resourceId: 'img/tall.png', alt: 'Mapa'),
    EbookBlock(kind: BlockKind.pre, text: 'fn main() {\n    println!("olá");\n}\n${prose(200, seed: 11)}'),
    const EbookBlock.heading(2, [EbookSpan('Seção dois')]),
    EbookBlock.paragraph([EbookSpan(prose(2500, seed: 12))], align: BlockAlign.center),
    const EbookBlock(kind: BlockKind.image, resourceId: 'img/small.png'),
    const EbookBlock(kind: BlockKind.image, resourceId: 'img/missing.png'),
    EbookBlock.paragraph([EbookSpan('Emoji 😀 no fim ${prose(150, seed: 13)}')]),
  ],
);

const imageSizes = {'img/tall.png': Size(600, 3000), 'img/small.png': Size(120, 80)};

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('paginator_splits_long_paragraph_across_pages', () {
    final text = prose(6000);
    final section = EbookSection(index: 0, blocks: [EbookBlock.paragraph([EbookSpan(text)])]);
    final result = Paginator(spec()).paginate(section);
    addTearDown(result.dispose);

    expect(result.pages.length, greaterThan(2));
    var expectedStart = 0;
    for (final page in result.pages) {
      final slices = page.slices.toList();
      expect(slices, hasLength(1), reason: 'one paragraph: one slice per page');
      final s = slices.single;
      expect(s.block, 0);
      expect(s.start, expectedStart, reason: 'slices are contiguous');
      expect(s.end, greaterThan(s.start));
      // Every cut is at a line start of the measured layout (no half lines).
      final line = s.layout.painter.getLineBoundary(TextPosition(offset: s.start));
      expect(line.start, s.start);
      expect(s.endLine - s.firstLine, greaterThan(1));
      expectedStart = s.end;
    }
    expect(expectedStart, text.length);
    // Full pages are actually filled: the first page leaves less than a line free.
    final first = result.pages.first;
    expect(spec().height - first.bottom, lessThan(16 * 1.5 + 1));
  });

  test('paginator_no_text_lost_or_duplicated', () {
    for (final s in [spec(), spec(fontSize: 22), spec(fontSize: 13, page: const Size(260, 300))]) {
      final section = multiBlockSection();
      final result = Paginator(s).paginate(section, imageSizes: imageSizes);
      addTearDown(result.dispose);

      final collected = <int, StringBuffer>{};
      final seenAtoms = <int>[];
      var lastBlock = -1;
      for (final page in result.pages) {
        for (final item in page.items) {
          expect(item.block, greaterThanOrEqualTo(lastBlock), reason: 'blocks appear in order');
          lastBlock = item.block;
          switch (item) {
            case TextSlice():
              final buf = collected.putIfAbsent(item.block, StringBuffer.new);
              expect(item.start, buf.length, reason: 'block ${item.block}: no gap or overlap');
              buf.write(item.text);
            case ImageItem():
            case RuleItem():
              seenAtoms.add(item.block);
          }
        }
      }
      for (var i = 0; i < section.blocks.length; i++) {
        final b = section.blocks[i];
        if (b.isText) {
          expect(collected[i]?.toString(), b.plainText, reason: 'block $i text');
        } else {
          expect(seenAtoms.where((x) => x == i), hasLength(1), reason: 'block $i shown once');
        }
      }
      expect(result.pages.length, greaterThan(3));
    }
  });

  test('paginator_pages_never_overflow_height', () {
    final specs = [
      spec(),
      spec(fontSize: 28, lineHeight: 1.8),
      spec(fontSize: 12, lineHeight: 1.2, page: const Size(400, 700)),
      spec(fontSize: 20, page: const Size(240, 260)),
    ];
    for (final s in specs) {
      final result = Paginator(s).paginate(multiBlockSection(), imageSizes: imageSizes);
      addTearDown(result.dispose);
      for (final page in result.pages) {
        expect(page.items, isNotEmpty);
        var prevBottom = 0.0;
        for (final item in page.items) {
          expect(item.top, greaterThanOrEqualTo(prevBottom - 0.01), reason: 'items never overlap');
          prevBottom = item.bottom;
          if (item is ImageItem) {
            expect(item.rect.width, lessThanOrEqualTo(s.width + 0.01));
            expect(item.rect.height, lessThanOrEqualTo(s.height + 0.01));
          }
          if (item is TextSlice) {
            // The slice's height is exactly its lines in the painter that paints it.
            final l = item.layout;
            expect(item.height, closeTo(l.lineBottom(item.endLine - 1) - l.lineTop(item.firstLine), 0.01));
            expect(l.width + l.dx, lessThanOrEqualTo(s.width + 0.01));
          }
        }
        expect(page.bottom, lessThanOrEqualTo(s.height + 0.01), reason: 'page ${page.index} of $s overflows');
      }
      // The image taller than the page sits alone on its page, scaled to fit.
      final tall = result.pages.firstWhere((p) => p.items.any((i) => i is ImageItem && i.resourceId == 'img/tall.png'));
      final img = tall.items.whereType<ImageItem>().first;
      expect(img.rect.height, closeTo(s.height, 0.01));
      expect(tall.items, hasLength(1));
      // The missing image is a placeholder, the small one keeps its size.
      final all = result.pages.expand((p) => p.items).whereType<ImageItem>().toList();
      expect(all.firstWhere((i) => i.resourceId == 'img/missing.png').broken, isTrue);
      expect(all.firstWhere((i) => i.resourceId == 'img/small.png').rect.size, const Size(120, 80));
    }
  });

  test('locator_roundtrip_after_font_change', () {
    final section = multiBlockSection();
    final small = Paginator(spec(fontSize: 16)).paginate(section, imageSizes: imageSizes);
    final big = Paginator(spec(fontSize: 24)).paginate(section, imageSizes: imageSizes);
    addTearDown(small.dispose);
    addTearDown(big.dispose);
    expect(big.length, greaterThan(small.length));

    void expectContains(PaginatedSection r, int page, ReaderLocator loc) {
      final p = r.pages[page];
      expect(p.start <= loc, isTrue, reason: 'page $page starts after $loc');
      if (page + 1 < r.length) expect(loc < r.pages[page + 1].start, isTrue);
      final holds = p.items.any(
        (i) => i.block == loc.block && (i is TextSlice ? loc.offset >= i.start && loc.offset < i.end : loc.offset == 0),
      );
      expect(holds, isTrue, reason: '$loc not drawn on page $page');
    }

    for (var k = 0; k < small.length; k++) {
      final loc = small.pages[k].start;
      final onBig = big.pageFor(loc.block, loc.offset);
      expectContains(big, onBig, loc);
      // Back to the original font: the same page.
      expect(small.pageFor(loc.block, loc.offset), k);
    }
    // A mid-page position (not a page start) also lands on the page drawing it.
    final mid = big.pages[2].slices.first;
    final loc = ReaderLocator(3, mid.block, (mid.start + mid.end) ~/ 2);
    expectContains(small, small.pageFor(loc.block, loc.offset), loc);
  });

  test('progress_from_char_counts', () {
    const counts = [100, 200, 0, 300];
    expect(globalProgress(counts, 0, 0), 0);
    expect(globalProgress(counts, 1, 50), closeTo(150 / 600, 1e-9));
    expect(globalProgress(counts, 3, 300), 1);
    expect(globalProgress(counts, 3, 9999), 1, reason: 'clamped');
    expect(globalProgress(const [], 0, 0), 0);

    final pos = positionForProgress(counts, 150 / 600);
    expect(pos.section, 1);
    expect(pos.chars, 50);
    expect(positionForProgress(counts, 1).section, 3);

    final section = EbookSection(
      index: 1,
      blocks: const [
        EbookBlock.paragraph([EbookSpan('abc'), EbookSpan('de', style: SpanStyle.bold)]), // 5
        EbookBlock(kind: BlockKind.image, resourceId: 'x'), // 1
        EbookBlock.paragraph([EbookSpan('😀xy')]), // 4 UTF-16 units
      ],
    );
    expect(section.charCount, 10);
    expect(charsBefore(section, 0, 3), 3);
    expect(charsBefore(section, 2, 2), 8);
    expect(locatorForChars(section, 8), const ReaderLocator(1, 2, 2));
    expect(locatorForChars(section, 5), const ReaderLocator(1, 1, 0));
    // Section 1, block 2, offset 2 of a [100, 10] book.
    expect(globalProgress(const [100, 10], 1, charsBefore(section, 2, 2)), closeTo(108 / 110, 1e-9));

    expect(ReaderLocator.tryParse('{"c":2,"b":5,"o":17}'), const ReaderLocator(2, 5, 17));
    expect(ReaderLocator.tryParse(const ReaderLocator(1, 2, 3).toJson()), const ReaderLocator(1, 2, 3));
    expect(ReaderLocator.tryParse('lixo'), isNull);
    expect(ReaderLocator.tryParse('{"c":-1,"b":0,"o":0}'), isNull);
    expect(const ReaderLocator(1, 9, 99).clampToSection(section), const ReaderLocator(1, 2, 4));
    expect(parseInternalLink('sorvil://section/4#nota#2'), (section: 4, anchor: 'nota#2'));
    expect(parseInternalLink('sorvil://section/7'), (section: 7, anchor: null));
    expect(parseInternalLink('https://example.com'), isNull);
  });
}
