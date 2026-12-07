/// Reading position and global progress (docs/api.md: `reader_locator` is the JSON
/// string `{"c":section,"b":block,"o":utf16_offset}`, `reader_progress` 0..1).
library;

import 'dart:convert';
import 'dart:math' as math;

import 'ebook_engine.dart';

/// A position in the book: section, block within the section and UTF-16 offset
/// within the block's text (0 for images / separators).
class ReaderLocator implements Comparable<ReaderLocator> {
  const ReaderLocator(this.section, this.block, this.offset);

  static const start = ReaderLocator(0, 0, 0);

  final int section;
  final int block;
  final int offset;

  /// Parses the stored JSON; null when absent or not a valid locator.
  static ReaderLocator? tryParse(String? raw) {
    if (raw == null || raw.isEmpty) return null;
    try {
      final m = jsonDecode(raw);
      if (m is! Map) return null;
      final c = m['c'], b = m['b'], o = m['o'];
      if (c is! num || b is! num || o is! num) return null;
      final l = ReaderLocator(c.toInt(), b.toInt(), o.toInt());
      if (l.section < 0 || l.block < 0 || l.offset < 0) return null;
      return l;
    } on FormatException {
      return null;
    }
  }

  String toJson() => jsonEncode({'c': section, 'b': block, 'o': offset});

  /// Clamps section / block / offset into the book and section at hand.
  ReaderLocator clampToSection(EbookSection s) {
    if (s.blocks.isEmpty) return ReaderLocator(s.index, 0, 0);
    final b = block.clamp(0, s.blocks.length - 1);
    final len = s.blocks[b].isText ? s.blocks[b].charCount : 0;
    return ReaderLocator(s.index, b, offset.clamp(0, len));
  }

  ReaderLocator clampSection(int sectionCount) =>
      section < sectionCount ? this : ReaderLocator(math.max(0, sectionCount - 1), 0, 0);

  @override
  int compareTo(ReaderLocator other) {
    if (section != other.section) return section.compareTo(other.section);
    if (block != other.block) return block.compareTo(other.block);
    return offset.compareTo(other.offset);
  }

  bool operator <(ReaderLocator o) => compareTo(o) < 0;
  bool operator <=(ReaderLocator o) => compareTo(o) <= 0;

  @override
  bool operator ==(Object other) =>
      other is ReaderLocator && other.section == section && other.block == block && other.offset == offset;

  @override
  int get hashCode => Object.hash(section, block, offset);

  @override
  String toString() => 'ReaderLocator($section, $block, $offset)';
}

/// UTF-16 units before ([block], [offset]) within [section].
int charsBefore(EbookSection section, int block, int offset) {
  var n = 0;
  final blocks = section.blocks;
  final b = math.min(block, blocks.length);
  for (var i = 0; i < b; i++) {
    n += blocks[i].charCount;
  }
  if (b < blocks.length) n += offset.clamp(0, blocks[b].charCount);
  return n;
}

/// Global progress 0..1: chars of previous sections + chars before the locator
/// within its section, over the total (from `section_char_counts`).
double globalProgress(List<int> charCounts, int section, int charsBeforeInSection) {
  var total = 0;
  var before = 0;
  for (var i = 0; i < charCounts.length; i++) {
    total += charCounts[i];
    if (i < section) before += charCounts[i];
  }
  if (total <= 0) return 0;
  final inSection = section < charCounts.length ? charsBeforeInSection.clamp(0, charCounts[section]) : 0;
  return ((before + inSection) / total).clamp(0.0, 1.0);
}

/// Inverse of [globalProgress]: the section and the char offset within it for
/// [progress].
({int section, int chars}) positionForProgress(List<int> charCounts, double progress) {
  final total = charCounts.fold<int>(0, (a, b) => a + b);
  if (total <= 0 || charCounts.isEmpty) return (section: 0, chars: 0);
  var target = (progress.clamp(0.0, 1.0) * total).floor();
  for (var i = 0; i < charCounts.length; i++) {
    if (target < charCounts[i] || i == charCounts.length - 1) {
      return (section: i, chars: math.min(target, charCounts[i]));
    }
    target -= charCounts[i];
  }
  return (section: charCounts.length - 1, chars: 0);
}

/// The (block, offset) holding the [chars]-th UTF-16 unit of [section].
ReaderLocator locatorForChars(EbookSection section, int chars) {
  var left = chars;
  for (var i = 0; i < section.blocks.length; i++) {
    final n = section.blocks[i].charCount;
    if (left < n) return ReaderLocator(section.index, i, section.blocks[i].isText ? left : 0);
    left -= n;
  }
  return section.blocks.isEmpty
      ? ReaderLocator(section.index, 0, 0)
      : ReaderLocator(section.index, section.blocks.length - 1, 0);
}

/// Parses `sorvil://section/{i}[#anchor]` (split at the first `#`).
({int section, String? anchor})? parseInternalLink(String href) {
  const prefix = 'sorvil://section/';
  if (!href.startsWith(prefix)) return null;
  final rest = href.substring(prefix.length);
  final hash = rest.indexOf('#');
  final num = int.tryParse(hash < 0 ? rest : rest.substring(0, hash));
  if (num == null || num < 0) return null;
  final anchor = hash < 0 ? null : rest.substring(hash + 1);
  return (section: num, anchor: (anchor == null || anchor.isEmpty) ? null : anchor);
}
