import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../core/clock.dart';
import '../../core/dates.dart';
import '../../core/db/database.dart';
import '../../data/shelf_repository.dart';
import '../../ui/widgets.dart';
import '../import/import_ebook.dart';
import 'ebook_engine.dart';
import 'locator.dart';
import 'page_view.dart';
import 'paginator.dart';
import 'reader_controller.dart';
import 'reader_providers.dart';
import 'reader_session.dart';
import 'reader_settings.dart';
import 'toc_drawer.dart';

/// Full-screen paginated reader for the e-book linked to [bookId].
class ReaderScreen extends ConsumerStatefulWidget {
  const ReaderScreen({super.key, required this.bookId});
  final String bookId;

  @override
  ConsumerState<ReaderScreen> createState() => _ReaderScreenState();
}

class _ReaderScreenState extends ConsumerState<ReaderScreen> {
  // Captured in initState: `ref` must not be used from dispose().
  late final ShelfRepository _shelf;
  late final Clock _clock;
  late final ReaderSettingsStore _settingsStore;
  late final AppLifecycleListener _lifecycle;
  final _scaffoldKey = GlobalKey<ScaffoldState>();

  String? _userId;
  BookRow? _book;
  ReaderController? _c;
  ReaderSessionTracker? _tracker;
  ReaderSettings _settings = const ReaderSettings();
  String? _errorCode;
  bool _chrome = false;
  bool _closed = false;
  Timer? _saveTimer;
  ReaderLocator? _savedLocator;
  double? _dragProgress;
  double _dragDx = 0;
  int _lastTurn = 1;
  EdgeInsets _insets = EdgeInsets.zero;
  EdgeInsets _sysMax = EdgeInsets.zero;

  static const _footer = 26.0;

  @override
  void initState() {
    super.initState();
    _shelf = ref.read(shelfRepositoryProvider);
    _clock = ref.read(clockProvider);
    _settingsStore = ref.read(readerSettingsStoreProvider);
    _lifecycle = AppLifecycleListener(onHide: _onHide, onShow: () => _tracker?.resume());
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    unawaited(_load());
  }

  Future<void> _load() async {
    final user = ref.read(currentUserProvider);
    final engine = ref.read(ebookEngineProvider);
    final store = ref.read(ebookStoreProvider);
    final books = ref.read(booksRepositoryProvider);
    if (user == null) return _fail('unknown');
    _userId = user.id;
    try {
      final entry = await _shelf.getEntry(user.id, widget.bookId);
      _book = await books.getBook(widget.bookId);
      final hash = entry?.ebookHash;
      final path = hash == null ? null : await store.pathFor(hash);
      if (path == null) return _fail('missing_file');
      _settings = await _settingsStore.load();
      final doc = await engine.open(path);
      var counts = const <int>[];
      try {
        counts = await doc.sectionCharCounts();
      } on EbookException catch (e) {
        debugPrint('reader: char counts: $e'); // progress degrades to per-section
      }
      if (!mounted) {
        doc.dispose();
        return;
      }
      _savedLocator = ReaderLocator.tryParse(entry?.readerLocator);
      final c = ReaderController(
        doc: doc,
        charCounts: counts,
        initial: _savedLocator ?? ReaderLocator.start,
        onPageTurn: (d, from, to) {
          _lastTurn = d;
          _tracker?.pageTurned(d, from, to);
        },
      )..addListener(_onChanged);
      setState(() => _c = c);
      // "Quero ler" -> "Lendo" in the background; display never waits on it.
      unawaited(
        _shelf
            .markOpenedInReader(userId: user.id, bookId: widget.bookId, today: localDateString(_clock.now()))
            .catchError((Object e) => debugPrint('reader: mark opened: $e')),
      );
    } on EbookException catch (e) {
      _fail(e.code);
    } catch (e) {
      debugPrint('reader: open failed: $e');
      _fail('unknown');
    }
  }

  void _fail(String code) {
    if (mounted) setState(() => _errorCode = code);
  }

  void _onChanged() {
    final c = _c;
    if (c == null || !c.ready) return;
    _tracker ??= ReaderSessionTracker(startProgress: c.progress, pageCount: _book?.pageCount, now: _clock.now);
    if (c.locator != _savedLocator) {
      _saveTimer?.cancel();
      _saveTimer = Timer(const Duration(seconds: 2), _savePosition);
    }
    if (mounted) setState(() {});
  }

  void _savePosition() {
    final c = _c;
    final uid = _userId;
    if (c == null || uid == null || !c.ready || c.locator == _savedLocator) return;
    _savedLocator = c.locator;
    unawaited(
      _shelf
          .saveReaderPosition(userId: uid, bookId: widget.bookId, locator: c.locator.toJson(), progress: c.progress)
          .catchError((Object e) => debugPrint('reader: save position: $e')),
    );
  }

  /// Exit / background: position + automatic session (when pages > 0).
  void _checkpoint() {
    final c = _c;
    final t = _tracker;
    final uid = _userId;
    if (c == null || t == null || uid == null || !c.ready) return;
    _saveTimer?.cancel();
    final progress = c.progress;
    final loc = c.locator;
    final cp = t.checkpoint(progress);
    _savedLocator = loc;
    final now = _clock.now();
    unawaited(
      _shelf
          .recordReaderCheckpoint(
            userId: uid,
            bookId: widget.bookId,
            locator: loc.toJson(),
            progress: progress,
            pages: cp.recordsSession ? cp.pages : 0,
            startPage: cp.startPage,
            endPage: cp.endPage,
            currentPage: cp.currentPage,
            durationSec: cp.durationSec,
            date: localDateString(now),
            createdAt: now.millisecondsSinceEpoch,
          )
          .catchError((Object e) => debugPrint('reader: checkpoint: $e')),
    );
  }

  void _onHide() {
    _checkpoint();
    _tracker?.pause();
  }

  void _close() {
    if (_closed) return;
    _closed = true;
    _checkpoint();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
  }

  @override
  void dispose() {
    _close();
    _saveTimer?.cancel();
    _lifecycle.dispose();
    _c?.removeListener(_onChanged);
    _c?.dispose();
    super.dispose();
  }

  // ------------------------------------------------------------------ actions

  void _setSettings(ReaderSettings s) {
    setState(() => _settings = s);
    unawaited(_settingsStore.save(s));
  }

  void _openSettings() => showReaderSettingsSheet(context, initial: _settings, onChanged: _setSettings);

  void _onTapUp(TapUpDetails d, double width) {
    final c = _c;
    if (c == null) return;
    if (_chrome) {
      setState(() => _chrome = false);
      return;
    }
    final page = c.page;
    if (page != null) {
      final link = linkAtPoint(page, d.localPosition - Offset(_insets.left, _insets.top));
      if (link != null) {
        if (!c.openLink(link)) showSnack(context, 'Link externo: $link');
        return;
      }
    }
    final x = d.localPosition.dx / width;
    if (x < 1 / 3) {
      unawaited(c.prev());
    } else if (x > 2 / 3) {
      unawaited(c.next());
    } else {
      setState(() => _chrome = true);
    }
  }

  void _onDragEnd(DragEndDetails d) {
    final c = _c;
    if (c == null) return;
    final v = d.velocity.pixelsPerSecond.dx;
    final dx = _dragDx;
    _dragDx = 0;
    if (v < -150 || (v.abs() <= 150 && dx < -40)) {
      unawaited(c.next());
    } else if (v > 150 || (v.abs() <= 150 && dx > 40)) {
      unawaited(c.prev());
    }
  }

  // ------------------------------------------------------------------ build

  @override
  Widget build(BuildContext context) {
    final palette = _settings.palette;
    final code = _errorCode;
    if (code != null) return _errorView(context, code);
    final c = _c;
    return PopScope(
      onPopInvokedWithResult: (didPop, _) {
        if (didPop) _close();
      },
      child: AnnotatedRegion<SystemUiOverlayStyle>(
        value: palette.brightness == Brightness.dark ? SystemUiOverlayStyle.light : SystemUiOverlayStyle.dark,
        child: Scaffold(
          key: _scaffoldKey,
          backgroundColor: palette.background,
          drawerEnableOpenDragGesture: false,
          drawer: c == null
              ? null
              : TocDrawer(
                  title: c.info.title.isEmpty ? (_book?.title ?? '') : c.info.title,
                  toc: c.info.toc,
                  currentSection: c.sectionIndex,
                  onSelected: (item) {
                    Navigator.of(context).pop();
                    setState(() => _chrome = false);
                    unawaited(c.goToToc(item));
                  },
                ),
          body: c == null
              ? Center(child: CircularProgressIndicator(color: palette.muted))
              : LayoutBuilder(builder: (context, box) => _body(context, c, box, palette)),
        ),
      ),
    );
  }

  Widget _body(BuildContext context, ReaderController c, BoxConstraints box, ReaderPalette palette) {
    // System insets only ever grow during a session, so bars appearing and
    // disappearing (immersive mode) cost at most one re-layout.
    final vp = MediaQuery.viewPaddingOf(context);
    final sys = _sysMax = EdgeInsets.fromLTRB(
      math.max(_sysMax.left, vp.left),
      math.max(_sysMax.top, vp.top),
      math.max(_sysMax.right, vp.right),
      math.max(_sysMax.bottom, vp.bottom),
    );
    _insets = EdgeInsets.fromLTRB(
      sys.left + _settings.margin,
      sys.top + 18,
      sys.right + _settings.margin,
      sys.bottom + _footer + 6,
    );
    final size = Size(
      (box.maxWidth - _insets.horizontal).floorToDouble().clamp(80.0, double.infinity),
      (box.maxHeight - _insets.vertical).floorToDouble().clamp(80.0, double.infinity),
    );
    final spec = LayoutSpec(
      pageSize: size,
      fontFamily: _settings.font.family,
      fontSize: _settings.fontSize,
      lineHeight: _settings.lineHeight,
      justify: _settings.justify,
      textColor: palette.text,
      linkColor: palette.link,
      mutedColor: palette.muted,
      textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.5),
    );
    if (spec != c.spec) unawaited(c.setSpec(spec));

    final page = c.page;
    final footerStyle = TextStyle(color: palette.muted, fontSize: 12, fontFamily: 'sans-serif');
    return Stack(
      children: [
        Positioned.fill(
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTapUp: (d) => _onTapUp(d, box.maxWidth),
            onHorizontalDragStart: (_) => _dragDx = 0,
            onHorizontalDragUpdate: (d) => _dragDx += d.delta.dx,
            onHorizontalDragEnd: _onDragEnd,
            child: Padding(
              padding: EdgeInsets.fromLTRB(_insets.left, _insets.top, _insets.right, _insets.bottom),
              child: page == null
                  ? Center(child: CircularProgressIndicator(color: palette.muted))
                  : AnimatedSwitcher(
                      duration: const Duration(milliseconds: 160),
                      transitionBuilder: (child, anim) => FadeTransition(
                        opacity: anim,
                        child: SlideTransition(
                          position: Tween(
                            begin: Offset(0.04 * _lastTurn, 0),
                            end: Offset.zero,
                          ).animate(anim),
                          child: child,
                        ),
                      ),
                      layoutBuilder: (current, previous) =>
                          Stack(alignment: Alignment.topLeft, children: [...previous, ?current]),
                      child: ReaderPageView(
                        key: ValueKey(page),
                        page: page,
                        size: c.spec?.pageSize ?? size,
                        palette: palette,
                        loadImage: c.image,
                      ),
                    ),
            ),
          ),
        ),
        // Slim footer: page within the chapter and book percentage.
        Positioned(
          left: _insets.left,
          right: _insets.right,
          bottom: sys.bottom + 6,
          height: _footer - 6,
          child: IgnorePointer(
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    c.ready ? c.chapterTitle : '',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: footerStyle,
                  ),
                ),
                const SizedBox(width: 12),
                Text(c.ready ? '${percent(c.progress)}%' : '', style: footerStyle),
              ],
            ),
          ),
        ),
        if (_chrome) ..._chromeBars(context, c, palette),
      ],
    );
  }

  List<Widget> _chromeBars(BuildContext context, ReaderController c, ReaderPalette palette) {
    final title = _book?.title ?? c.info.title;
    final onBar = palette.text;
    final progress = _dragProgress ?? c.progress;
    return [
      Positioned(
        top: 0,
        left: 0,
        right: 0,
        child: Material(
          color: palette.chrome,
          elevation: 2,
          child: SafeArea(
            bottom: false,
            child: SizedBox(
              height: 56,
              child: Row(
                children: [
                  IconButton(
                    tooltip: 'Voltar',
                    color: onBar,
                    icon: const Icon(Icons.arrow_back),
                    onPressed: () => Navigator.of(context).maybePop(),
                  ),
                  Expanded(
                    child: Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context).textTheme.titleMedium?.copyWith(color: onBar),
                    ),
                  ),
                  IconButton(
                    key: const Key('reader-toc'),
                    tooltip: 'Sumário',
                    color: onBar,
                    icon: const Icon(Icons.toc),
                    onPressed: () => _scaffoldKey.currentState?.openDrawer(),
                  ),
                  IconButton(
                    key: const Key('reader-settings'),
                    tooltip: 'Aparência',
                    color: onBar,
                    icon: const Icon(Icons.text_format),
                    onPressed: _openSettings,
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
      Positioned(
        left: 0,
        right: 0,
        bottom: 0,
        child: Material(
          color: palette.chrome,
          elevation: 2,
          child: SafeArea(
            top: false,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(20, 10, 20, 6),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    c.chapterTitle,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.bodyMedium?.copyWith(color: onBar),
                  ),
                  Row(
                    children: [
                      Text(
                        'Página ${c.pageIndex + 1} de ${c.pagesInSection}',
                        key: const Key('reader-page-number'),
                        style: TextStyle(color: palette.muted, fontSize: 12),
                      ),
                      Expanded(
                        child: Slider(
                          value: progress.clamp(0.0, 1.0),
                          activeColor: palette.link,
                          inactiveColor: palette.muted.withValues(alpha: 0.3),
                          label: '${percent(progress)}%',
                          onChanged: (v) => setState(() => _dragProgress = v),
                          onChangeEnd: (v) {
                            setState(() => _dragProgress = null);
                            unawaited(c.goToProgress(v));
                          },
                        ),
                      ),
                      Text('${percent(progress)}%', style: TextStyle(color: palette.muted, fontSize: 12)),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    ];
  }

  Widget _errorView(BuildContext context, String code) {
    final missing = code == 'missing_file';
    return Scaffold(
      appBar: AppBar(title: Text(_book?.title ?? 'Leitor')),
      body: EmptyState(
        icon: missing ? Icons.file_open_outlined : Icons.error_outline,
        title: missing ? 'Arquivo não está neste aparelho' : 'Não foi possível abrir o livro',
        message: ebookErrorMessage(code),
        action: missing
            ? FilledButton.icon(
                icon: const Icon(Icons.upload_file),
                label: const Text('Importar arquivo'),
                onPressed: () => importEbookFlow(context, ref, forBookId: widget.bookId, replace: true),
              )
            : FilledButton(onPressed: () => context.pop(), child: const Text('Voltar')),
      ),
    );
  }
}
