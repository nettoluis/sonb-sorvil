/// Reading state of one open book: lazy section loading, pagination cache,
/// navigation (pages, sections, TOC, links, progress) and the locator.
library;

import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import 'ebook_engine.dart';
import 'locator.dart';
import 'paginator.dart';

/// Intrinsic size of an encoded image (null when undecodable, e.g. SVG).
typedef ImageSizer = Future<ui.Size?> Function(Uint8List bytes);

/// Reads the header only (no full decode) through [ui.ImageDescriptor].
Future<ui.Size?> decodeImageSize(Uint8List bytes) async {
  ui.ImmutableBuffer? buffer;
  ui.ImageDescriptor? descriptor;
  try {
    buffer = await ui.ImmutableBuffer.fromUint8List(bytes);
    descriptor = await ui.ImageDescriptor.encoded(buffer);
    return ui.Size(descriptor.width.toDouble(), descriptor.height.toDouble());
  } catch (_) {
    return null;
  } finally {
    descriptor?.dispose();
    buffer?.dispose();
  }
}

class ReaderController extends ChangeNotifier {
  ReaderController({
    required this.doc,
    required List<int> charCounts,
    ReaderLocator initial = ReaderLocator.start,
    ImageSizer? imageSizer,
    this.onPageTurn,
  }) : charCounts = List.unmodifiable(
         charCounts.length == doc.info.sectionCount ? charCounts : List<int>.filled(doc.info.sectionCount, 1),
       ),
       _anchor = initial.clampSection(doc.info.sectionCount),
       _sizer = imageSizer ?? decodeImageSize;

  final EbookDocument doc;

  /// UTF-16 chars per section (global progress), cached for the book's lifetime.
  final List<int> charCounts;
  final ImageSizer _sizer;

  /// Every page turned (session tracking): [delta] +1 / -1 and the global
  /// progress before and after the turn.
  final void Function(int delta, double from, double to)? onPageTurn;

  EbookInfo get info => doc.info;

  ReaderLocator _anchor;
  LayoutSpec? _spec;
  int _generation = 0;
  int _section = 0;
  int _page = 0;
  bool _ready = false;
  bool _disposed = false;

  final _sections = <int, EbookSection>{}; // insertion-ordered (LRU-ish)
  final _sectionLoads = <int, Future<EbookSection>>{};
  final _paginated = <int, PaginatedSection>{};

  /// Paginations of the previous spec, still shown until the re-layout is ready.
  final _stale = <int, PaginatedSection>{};

  /// Retired paginations: disposed a little later, because the page widget (or
  /// its fade-out) may still paint them until the next frames.
  final _graveyard = <(DateTime, PaginatedSection)>[];
  final _imageSizes = <String, ui.Size?>{};
  final _images = <String, Future<Uint8List?>>{};

  Future<void> _chain = Future.value();
  int _pendingTurns = 0;

  /// The locator: the first character of the current page, or the position
  /// being preserved across re-layouts (font change, rotation).
  ReaderLocator get locator => _anchor;
  bool get ready => _ready;
  LayoutSpec? get spec => _spec;
  int get sectionIndex => _section;
  int get pageIndex => _page;
  PaginatedSection? get currentSection => _paginated[_section] ?? _stale[_section];
  ReaderPage? get page {
    final s = currentSection;
    if (s == null || s.pages.isEmpty) return null;
    return s.pages[_page.clamp(0, s.pages.length - 1)];
  }

  int get pagesInSection => currentSection?.length ?? 0;
  bool get atStart => _section == 0 && _page == 0;
  bool get atEnd => _section >= info.sectionCount - 1 && _page >= pagesInSection - 1;

  /// Global progress 0..1 of [locator]; 1 on the book's last page.
  double get progress {
    if (_ready && atEnd && currentSection != null) return 1;
    final s = _sections[_anchor.section];
    final before = s == null ? 0 : charsBefore(s, _anchor.block, _anchor.offset);
    return globalProgress(charCounts, _anchor.section, before);
  }

  /// Title of the TOC entry covering the current position (or the book title).
  String get chapterTitle {
    final s = _sections[_section];
    TocItem? best;
    for (final t in info.toc) {
      if (t.section > _section) continue;
      if (t.section == _section && t.anchor != null && s != null) {
        final b = s.anchors[t.anchor];
        if (b != null && b > (page?.start.block ?? 0)) continue;
      }
      best = t;
    }
    return best?.title ?? info.title;
  }

  /// Applies a new layout (first call, font change, rotation): re-paginates and
  /// keeps the locator on screen.
  Future<void> setSpec(LayoutSpec spec) {
    if (spec == _spec) return Future.value();
    _spec = spec;
    final gen = ++_generation;
    return _serial(() async {
      if (gen != _generation) return; // superseded (e.g. dragging the font slider)
      for (final e in _paginated.entries) {
        final old = _stale[e.key];
        if (old != null) _bury(old);
        _stale[e.key] = e.value;
      }
      _paginated.clear();
      await _show(_anchor, keepAnchor: true);
    });
  }

  Future<void> next() => _turn(1);
  Future<void> prev() => _turn(-1);

  Future<void> _turn(int dir) {
    if (_pendingTurns >= 2) return Future.value(); // don't queue a backlog of taps
    _pendingTurns++;
    return _serial(() async {
      try {
        await _turnNow(dir);
      } finally {
        _pendingTurns--;
      }
    });
  }

  Future<void> _turnNow(int dir) async {
    final cur = currentSection;
    if (cur == null || _spec == null) return;
    final gen = _generation;
    final from = progress;
    if (dir > 0 && _page + 1 < cur.length) {
      _page++;
    } else if (dir < 0 && _page > 0) {
      _page--;
    } else {
      // Cross into the next / previous non-empty section.
      var target = _section + dir;
      PaginatedSection? ps;
      while (target >= 0 && target < info.sectionCount) {
        ps = await _paginate(target);
        if (gen != _generation || _disposed || ps == null) return;
        if (!(ps.length == 1 && ps.pages.first.items.isEmpty)) break;
        target += dir;
        ps = null;
      }
      if (ps == null) return; // book start / end
      _section = target;
      _page = dir > 0 ? 0 : ps.length - 1;
    }
    _anchor = page!.start;
    onPageTurn?.call(dir, from, progress);
    _changed();
    _prefetchAround();
  }

  /// Jumps to [target] (TOC, link, progress slider); the locator becomes the
  /// start of the page holding it.
  Future<void> goTo(ReaderLocator target) =>
      _serial(() => _show(target.clampSection(info.sectionCount), keepAnchor: false));

  Future<void> goToToc(TocItem item) => goToSection(item.section, item.anchor);

  /// Internal link (`sorvil://section/{i}[#anchor]`); false for external links.
  bool openLink(String href) {
    final l = parseInternalLink(href);
    if (l == null || l.section >= info.sectionCount) return false;
    unawaited(goToSection(l.section, l.anchor));
    return true;
  }

  Future<void> goToSection(int section, String? anchor) => _serial(() async {
    if (section < 0 || section >= info.sectionCount) return;
    final s = await _loadSection(section);
    final block = anchor == null ? 0 : (s.anchors[anchor] ?? 0); // unknown anchor: section start
    await _show(ReaderLocator(section, block, 0), keepAnchor: false);
  });

  Future<void> goToProgress(double value) => _serial(() async {
    final pos = positionForProgress(charCounts, value);
    final s = await _loadSection(pos.section);
    await _show(locatorForChars(s, pos.chars), keepAnchor: false);
  });

  /// Image bytes for the page widget (same future for repeated calls).
  Future<Uint8List?> image(String resourceId) {
    final cached = _images.remove(resourceId);
    final f = cached ?? doc.resource(resourceId).then<Uint8List?>((b) => b, onError: (Object _) => null);
    _images[resourceId] = f; // most recent last
    while (_images.length > 24) {
      _images.remove(_images.keys.first);
    }
    return f;
  }

  // ------------------------------------------------------------------ internals

  Future<void> _serial(Future<void> Function() op) {
    final f = _chain.then((_) => _disposed ? null : op());
    _chain = f.catchError((Object e, StackTrace st) {
      debugPrint('reader: $e\n$st');
    });
    return _chain;
  }

  Future<void> _show(ReaderLocator target, {required bool keepAnchor}) async {
    if (_spec == null) {
      _anchor = target;
      return;
    }
    final gen = _generation;
    final ps = await _paginate(target.section);
    if (gen != _generation || _disposed || ps == null) return;
    final loc = target.clampToSection(ps.section);
    _section = target.section;
    _page = ps.pageFor(loc.block, loc.offset);
    _anchor = keepAnchor ? loc : ps.pages[_page].start;
    _ready = true;
    _changed();
    _stale.values.forEach(_bury);
    _stale.clear();
    _prefetchAround();
  }

  Future<EbookSection> _loadSection(int index) {
    final have = _sections[index];
    if (have != null) return Future.value(have);
    return _sectionLoads.putIfAbsent(index, () async {
      EbookSection s;
      try {
        s = await doc.section(index);
      } on EbookException catch (e) {
        // One broken chapter must not make the whole book unreadable.
        debugPrint('reader: section $index: $e');
        s = EbookSection(
          index: index,
          blocks: [
            EbookBlock.paragraph([EbookSpan('Não foi possível carregar esta parte do livro. ${e.message}')]),
          ],
        );
      }
      _sectionLoads.remove(index);
      _sections[index] = s;
      _evictSections();
      return s;
    });
  }

  /// Section [index] paginated for the current spec (cached).
  Future<PaginatedSection?> _paginate(int index) async {
    final have = _paginated[index];
    if (have != null) return have;
    final spec = _spec;
    if (spec == null) return null;
    final gen = _generation;
    final section = await _loadSection(index);
    await _measureImages(section);
    if (gen != _generation || _disposed) return null;
    final again = _paginated[index];
    if (again != null) return again;
    final ps = Paginator(spec).paginate(section, imageSizes: _sizesFor(section));
    _paginated[index] = ps;
    return ps;
  }

  Map<String, ui.Size> _sizesFor(EbookSection s) => {
    for (final b in s.blocks)
      if (b.kind == BlockKind.image && _imageSizes[b.resourceId] != null) b.resourceId: _imageSizes[b.resourceId]!,
  };

  Future<void> _measureImages(EbookSection s) async {
    for (final b in s.blocks) {
      if (b.kind != BlockKind.image || _imageSizes.containsKey(b.resourceId)) continue;
      final bytes = await image(b.resourceId);
      _imageSizes[b.resourceId] = bytes == null ? null : await _sizer(bytes);
    }
  }

  void _prefetchAround() {
    final s = _section;
    final gen = _generation;
    // Keep current ±1 paginated; drop the rest (painters hold native memory).
    for (final i in _paginated.keys.where((i) => (i - s).abs() > 1).toList()) {
      _bury(_paginated.remove(i)!);
    }
    _flushGraveyard();
    Future<void>.delayed(const Duration(milliseconds: 250), () async {
      for (final i in [s + 1, s - 1]) {
        if (_disposed || gen != _generation || _section != s) return;
        if (i >= 0 && i < info.sectionCount) await _paginate(i);
      }
    }).catchError((Object e) => debugPrint('reader: prefetch: $e'));
  }

  void _bury(PaginatedSection ps) => _graveyard.add((DateTime.now(), ps));

  void _flushGraveyard({bool all = false}) {
    final limit = DateTime.now().subtract(const Duration(seconds: 2));
    _graveyard.removeWhere((e) {
      if (!all && e.$1.isAfter(limit)) return false;
      e.$2.dispose();
      return true;
    });
  }

  void _evictSections() {
    while (_sections.length > 6) {
      final victim = _sections.keys.firstWhere(
        (i) => (i - _section).abs() > 1 && i != _anchor.section,
        orElse: () => -1,
      );
      if (victim < 0) return;
      _sections.remove(victim);
    }
  }

  void _changed() {
    if (!_disposed) notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    for (final p in [..._paginated.values, ..._stale.values]) {
      p.dispose();
    }
    _paginated.clear();
    _stale.clear();
    _flushGraveyard(all: true);
    doc.dispose();
    super.dispose();
  }
}

/// Clamp helper kept here for the screen's progress label.
int percent(double progress) => (math.max(0.0, math.min(1.0, progress)) * 100).floor();
