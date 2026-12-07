/// Splits a section's blocks into pages with [TextPainter]. Pure layout code (no
/// widgets): unit-testable with the real text engine in `flutter test`.
///
/// Each text block is laid out ONCE at the content width; a page holds *slices*
/// (block, UTF-16 start, end) that reference whole lines of that layout, and the
/// page painter draws the very same [TextPainter] clipped to those lines, so what
/// was measured is exactly what is painted and text never overflows.
library;

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';

import 'ebook_engine.dart';
import 'locator.dart';

/// Typography and geometry of a layout. A value object: equal specs produce the
/// same pages, so it is part of the pagination cache key.
@immutable
class LayoutSpec {
  const LayoutSpec({
    required this.pageSize,
    this.fontFamily = 'serif',
    this.fontSize = 18,
    this.lineHeight = 1.5,
    this.justify = true,
    this.textColor = const Color(0xFF1B1B1B),
    this.linkColor = const Color(0xFF2E6B5E),
    this.mutedColor = const Color(0xFF707070),
    this.textScaler = TextScaler.noScaling,
  });

  /// Content box (the page minus margins).
  final Size pageSize;
  final String fontFamily;
  final double fontSize;
  final double lineHeight;
  final bool justify;
  final Color textColor;
  final Color linkColor;
  final Color mutedColor;
  final TextScaler textScaler;

  double get width => pageSize.width;
  double get height => pageSize.height;

  @override
  bool operator ==(Object other) =>
      other is LayoutSpec &&
      other.pageSize == pageSize &&
      other.fontFamily == fontFamily &&
      other.fontSize == fontSize &&
      other.lineHeight == lineHeight &&
      other.justify == justify &&
      other.textColor == textColor &&
      other.linkColor == linkColor &&
      other.mutedColor == mutedColor &&
      other.textScaler == textScaler;

  @override
  int get hashCode => Object.hash(
    pageSize,
    fontFamily,
    fontSize,
    lineHeight,
    justify,
    textColor,
    linkColor,
    mutedColor,
    textScaler,
  );
}

/// One text block laid out at its width (shared by the slices of every page the
/// block spans).
class BlockLayout {
  BlockLayout({
    required this.block,
    required this.source,
    required this.painter,
    required this.dx,
    required this.width,
    this.marker,
    this.markerRight = 0,
    this.quoteBar = false,
  }) : lines = painter.computeLineMetrics(),
       text = painter.plainText;

  final int block;
  final EbookBlock source;
  final TextPainter painter;
  final List<ui.LineMetrics> lines;
  final String text;

  /// Left edge within the content box (list / quote indent).
  final double dx;
  final double width;

  /// List bullet / number, painted right-aligned at [markerRight] on the item's
  /// first slice.
  final TextPainter? marker;
  final double markerRight;
  final bool quoteBar;

  double lineTop(int i) => lines[i].baseline - lines[i].ascent;
  double lineBottom(int i) => lines[i].baseline + lines[i].descent;

  /// Link of the span covering [offset], if any.
  String? linkAt(int offset) {
    var pos = 0;
    for (final s in source.spans) {
      final end = pos + s.text.length;
      if (offset >= pos && offset < end) return s.link;
      pos = end;
    }
    return null;
  }

  void dispose() {
    painter.dispose();
    marker?.dispose();
  }
}

sealed class PageItem {
  const PageItem({required this.block, required this.top, required this.height});
  final int block;

  /// Vertical position within the content box.
  final double top;
  final double height;
  double get bottom => top + height;

  /// First UTF-16 offset of the block on this page.
  int get start;
}

/// Lines `[firstLine, endLine)` of a block: text `[start, end)`.
class TextSlice extends PageItem {
  const TextSlice({
    required super.block,
    required super.top,
    required super.height,
    required this.layout,
    required this.start,
    required this.end,
    required this.firstLine,
    required this.endLine,
  });

  final BlockLayout layout;
  @override
  final int start;
  final int end;
  final int firstLine;
  final int endLine;

  /// Y of the slice's first line inside the block layout.
  double get srcTop => layout.lineTop(firstLine);

  String get text => layout.text.substring(start, end);
}

class ImageItem extends PageItem {
  const ImageItem({
    required super.block,
    required super.top,
    required super.height,
    required this.resourceId,
    required this.rect,
    this.alt,
    this.broken = false,
  });

  final String resourceId;
  final Rect rect;
  final String? alt;

  /// Size unknown (resource missing or undecodable): drawn as a placeholder.
  final bool broken;

  @override
  int get start => 0;
}

class RuleItem extends PageItem {
  const RuleItem({required super.block, required super.top, required super.height});

  @override
  int get start => 0;
}

class ReaderPage {
  ReaderPage({required this.section, required this.index, required this.items});

  final int section;
  final int index;
  final List<PageItem> items;

  /// First character of the page (the locator when this page is shown).
  ReaderLocator get start =>
      items.isEmpty ? ReaderLocator(section, 0, 0) : ReaderLocator(section, items.first.block, items.first.start);

  double get bottom => items.isEmpty ? 0 : items.map((i) => i.bottom).reduce(math.max);

  Iterable<TextSlice> get slices => items.whereType<TextSlice>();

  /// Plain text of the page (accessibility label, tests).
  String get text => slices.map((s) => s.text).join('\n');
}

/// The pages of one section for one [LayoutSpec]. Owns the painters.
class PaginatedSection {
  PaginatedSection({required this.section, required this.pages, required List<BlockLayout> layouts})
    : _layouts = layouts;

  final EbookSection section;
  final List<ReaderPage> pages;
  final List<BlockLayout> _layouts;
  bool _disposed = false;

  int get index => section.index;
  int get length => pages.length;

  /// Index of the page containing ([block], [offset]): the last page starting at
  /// or before it.
  int pageFor(int block, int offset) {
    final target = ReaderLocator(section.index, block, offset);
    var lo = 0, hi = pages.length - 1, found = 0;
    while (lo <= hi) {
      final mid = (lo + hi) >> 1;
      if (pages[mid].start <= target) {
        found = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    return found;
  }

  void dispose() {
    if (_disposed) return;
    _disposed = true;
    for (final l in _layouts) {
      l.dispose();
    }
  }
}

const _eps = 0.001;
const _caretTolerance = 1.0;
const _heightBehavior = TextHeightBehavior(leadingDistribution: TextLeadingDistribution.even);

class Paginator {
  const Paginator(this.spec);

  final LayoutSpec spec;

  double get _f => spec.fontSize;

  /// Height of one body line (for keep-with-next decisions).
  double get _bodyLine => spec.textScaler.scale(_f) * spec.lineHeight;

  /// Lays out [section]. [imageSizes] maps resource ids to intrinsic sizes
  /// (missing => placeholder). Always returns at least one page.
  PaginatedSection paginate(EbookSection section, {Map<String, Size> imageSizes = const {}}) {
    final w = spec.width;
    final h = spec.height;
    final pages = <ReaderPage>[];
    final layouts = <BlockLayout>[];
    var items = <PageItem>[];
    var y = 0.0;
    var pending = 0.0; // collapsed vertical space owed before the next item

    void flush() {
      pages.add(ReaderPage(section: section.index, index: pages.length, items: items));
      items = <PageItem>[];
      y = 0;
      pending = 0;
    }

    double gap() => items.isEmpty ? 0 : pending;

    final numbers = _listNumbers(section.blocks);
    for (var i = 0; i < section.blocks.length; i++) {
      final block = section.blocks[i];
      switch (block.kind) {
        case BlockKind.image:
          pending = math.max(pending, _f * 0.5);
          final natural = imageSizes[block.resourceId];
          final broken = natural == null || natural.isEmpty;
          final Size size;
          if (broken) {
            size = Size(math.min(w, _f * 10), math.min(h, _f * 3));
          } else {
            final scale = math.min(1.0, math.min(w / natural.width, h / natural.height));
            size = Size(natural.width * scale, natural.height * scale);
          }
          if (items.isNotEmpty && y + gap() + size.height > h + _eps) flush();
          final top = y + gap();
          items.add(
            ImageItem(
              block: i,
              top: top,
              height: size.height,
              resourceId: block.resourceId,
              rect: Rect.fromLTWH((w - size.width) / 2, top, size.width, size.height),
              alt: block.alt,
              broken: broken,
            ),
          );
          y = top + size.height;
          pending = _f * 0.5;
        case BlockKind.separator:
          pending = math.max(pending, _f * 0.6);
          final ruleH = _f;
          if (items.isNotEmpty && y + gap() + ruleH > h + _eps) flush();
          final top = y + gap();
          items.add(RuleItem(block: i, top: top, height: ruleH));
          y = top + ruleH;
          pending = _f * 0.6;
        case BlockKind.heading:
        case BlockKind.paragraph:
        case BlockKind.quote:
        case BlockKind.listItem:
        case BlockKind.pre:
          final layout = _layoutText(block, i, numbers[i]);
          if (layout == null) continue; // empty text: nothing to show or locate
          layouts.add(layout);
          pending = math.max(pending, _spaceBefore(block));
          final lines = layout.lines;
          // Keep a heading with the first lines of what follows it.
          if (block.kind == BlockKind.heading && items.isNotEmpty) {
            final need = gap() + layout.painter.height + 2 * _bodyLine;
            if (y + need > h + _eps) flush();
          }
          var from = 0;
          var start = 0;
          final len = layout.text.length;
          while (from < lines.length) {
            final g = gap();
            final avail = h - y - g;
            final top0 = layout.lineTop(from);
            var to = from;
            while (to < lines.length && layout.lineBottom(to) - top0 <= avail + _eps) {
              to++;
            }
            if (to == from) {
              if (items.isNotEmpty) {
                flush();
                continue;
              }
              to = from + 1; // a single line taller than the page: placed alone (clipped)
            }
            final end = to == lines.length ? len : _cutAfterLine(layout, to - 1, start);
            final top = y + g;
            final sliceH = layout.lineBottom(to - 1) - top0;
            items.add(
              TextSlice(
                block: i,
                top: top,
                height: sliceH,
                layout: layout,
                start: start,
                end: end,
                firstLine: from,
                endLine: to,
              ),
            );
            y = top + sliceH;
            pending = 0;
            start = end;
            from = to;
            if (from < lines.length) flush();
          }
          pending = _spaceAfter(block);
      }
    }
    if (items.isNotEmpty || pages.isEmpty) flush();
    return PaginatedSection(section: section, pages: pages, layouts: layouts);
  }

  double _spaceBefore(EbookBlock b) => switch (b.kind) {
    BlockKind.heading => _f * 1.2,
    BlockKind.quote || BlockKind.pre => _f * 0.5,
    _ => 0,
  };

  double _spaceAfter(EbookBlock b) => switch (b.kind) {
    BlockKind.heading => _f * 0.7,
    BlockKind.listItem => _f * 0.25,
    BlockKind.quote || BlockKind.pre => _f * 0.7,
    _ => _f * 0.55,
  };

  static double headingScale(int level) => switch (level) {
    1 => 1.5,
    2 => 1.3,
    3 => 1.15,
    _ => 1.05,
  };

  /// Ordinal of each ordered list item (1-based), restarting per list / depth.
  static List<int> _listNumbers(List<EbookBlock> blocks) {
    final out = List<int>.filled(blocks.length, 0);
    final counters = <int>[];
    for (var i = 0; i < blocks.length; i++) {
      final b = blocks[i];
      if (b.kind != BlockKind.listItem) {
        counters.clear();
        continue;
      }
      final d = b.depth;
      if (counters.length > d + 1) counters.length = d + 1;
      while (counters.length < d + 1) {
        counters.add(0);
      }
      counters[d]++;
      out[i] = counters[d];
    }
    return out;
  }

  BlockLayout? _layoutText(EbookBlock block, int index, int number) {
    if (block.charCount == 0) return null;
    final f = _f;
    var family = spec.fontFamily;
    var size = f;
    var height = spec.lineHeight;
    var weight = FontWeight.normal;
    var forceStrut = true;
    var align = TextAlign.start;
    var dx = 0.0;
    var quoteBar = false;
    switch (block.kind) {
      case BlockKind.heading:
        size = f * headingScale(block.level);
        height = 1.25;
        weight = FontWeight.bold;
        forceStrut = false;
      case BlockKind.pre:
        family = 'monospace';
        size = f * 0.85;
        height = 1.35;
      case BlockKind.quote:
        dx = f * 1.5;
        quoteBar = true;
        align = spec.justify ? TextAlign.justify : TextAlign.start;
      case BlockKind.listItem:
        dx = f * 1.6 * (block.depth + 1).clamp(1, 6);
        align = TextAlign.start;
      case BlockKind.paragraph:
        align = switch (block.align) {
          BlockAlign.center => TextAlign.center,
          BlockAlign.end => TextAlign.end,
          BlockAlign.justify => TextAlign.justify,
          BlockAlign.start => spec.justify ? TextAlign.justify : TextAlign.start,
        };
      case BlockKind.image:
      case BlockKind.separator:
        return null;
    }
    final base = TextStyle(
      fontFamily: family,
      fontSize: size,
      height: height,
      fontWeight: weight,
      color: spec.textColor,
      leadingDistribution: TextLeadingDistribution.even,
    );
    final InlineSpan span = block.kind == BlockKind.pre
        ? TextSpan(text: block.text, style: base)
        : TextSpan(style: base, children: [for (final s in block.spans) _span(s, base)]);
    final width = math.max(spec.width - dx, f * 4);
    final painter = TextPainter(
      text: span,
      textAlign: align,
      textDirection: TextDirection.ltr,
      textScaler: spec.textScaler,
      strutStyle: StrutStyle(
        fontFamily: family,
        fontSize: size,
        height: height,
        forceStrutHeight: forceStrut,
        leadingDistribution: TextLeadingDistribution.even,
      ),
      textHeightBehavior: _heightBehavior,
    )..layout(maxWidth: width);

    TextPainter? marker;
    var markerRight = 0.0;
    if (block.kind == BlockKind.listItem) {
      final label = block.ordered ? '$number.' : switch (block.depth) {
        0 => '•',
        1 => '◦',
        _ => '▪',
      };
      marker = TextPainter(
        text: TextSpan(text: label, style: base),
        textDirection: TextDirection.ltr,
        textScaler: spec.textScaler,
        strutStyle: StrutStyle(
          fontFamily: family,
          fontSize: size,
          height: height,
          forceStrutHeight: true,
          leadingDistribution: TextLeadingDistribution.even,
        ),
        textHeightBehavior: _heightBehavior,
      )..layout();
      markerRight = dx - f * 0.4;
    }
    return BlockLayout(
      block: index,
      source: block,
      painter: painter,
      dx: dx,
      width: width,
      marker: marker,
      markerRight: markerRight,
      quoteBar: quoteBar,
    );
  }

  TextSpan _span(EbookSpan s, TextStyle base) {
    if (s.style == 0 && s.link == null) return TextSpan(text: s.text);
    var st = const TextStyle();
    if (s.has(SpanStyle.bold)) st = st.copyWith(fontWeight: FontWeight.bold);
    if (s.has(SpanStyle.italic)) st = st.copyWith(fontStyle: FontStyle.italic);
    if (s.has(SpanStyle.mono)) st = st.copyWith(fontFamily: 'monospace');
    if (s.has(SpanStyle.sup) || s.has(SpanStyle.sub)) st = st.copyWith(fontSize: (base.fontSize ?? _f) * 0.7);
    if (s.has(SpanStyle.underline)) st = st.copyWith(decoration: TextDecoration.underline);
    if (s.link != null) {
      st = st.copyWith(
        color: spec.linkColor,
        decoration: TextDecoration.underline,
        decorationColor: spec.linkColor.withValues(alpha: 0.5),
      );
    }
    return TextSpan(text: s.text, style: st);
  }

  /// UTF-16 offset where the line after [last] starts: the end of line [last]
  /// from `getLineBoundary` at the line's right end, queried with upstream
  /// affinity (at a soft wrap the end offset also starts the next line), plus a
  /// hard-break `\n`, which belongs to the line it ends.
  static int _cutAfterLine(BlockLayout l, int last, int sliceStart) {
    final p = l.painter;
    final text = l.text;
    final m = l.lines[last];
    final y = (l.lineTop(last) + l.lineBottom(last)) / 2;
    final endPos = p.getPositionForOffset(Offset(m.left + m.width + 1, y));
    final range = p.getLineBoundary(TextPosition(offset: endPos.offset, affinity: TextAffinity.upstream));
    var cut = range.end;
    if (cut < text.length && text.codeUnitAt(cut) == 0x0A) cut++;
    if (cut > sliceStart && cut < text.length && _caretOnLine(l, cut, last + 1)) return cut;
    // Fallback: the start of the next line, probed from its left edge.
    final n = l.lines[last + 1];
    final ny = (l.lineTop(last + 1) + l.lineBottom(last + 1)) / 2;
    final startPos = p.getPositionForOffset(Offset(n.left, ny));
    final next = p.getLineBoundary(TextPosition(offset: startPos.offset));
    if (next.start > sliceStart && next.start < text.length) return next.start;
    return cut.clamp(sliceStart + 1, text.length);
  }

  static bool _caretOnLine(BlockLayout l, int offset, int line) {
    final caret = l.painter.getOffsetForCaret(TextPosition(offset: offset), Rect.zero);
    return caret.dy >= l.lineTop(line) - _caretTolerance && caret.dy < l.lineBottom(line) - _caretTolerance;
  }
}
