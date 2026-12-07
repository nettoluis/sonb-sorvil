/// Automatic reading sessions (docs/api.md "Sequência e páginas" → Leitor): on exit
/// or pause, `pages = round(Δprogress × page_count)`; without `page_count`, the
/// reader's virtual pages turned forward. Recorded only when `pages > 0`.
library;

/// Pages read between two progress values (pure rule).
int readerSessionPages({
  required double progressAtOpen,
  required double progressNow,
  int? pageCount,
  required int virtualPagesForward,
}) {
  if (pageCount != null && pageCount > 0) {
    return ((progressNow - progressAtOpen) * pageCount).round();
  }
  return virtualPagesForward;
}

/// What a checkpoint should persist.
class ReaderCheckpoint {
  const ReaderCheckpoint({
    required this.pages,
    required this.progress,
    this.startPage,
    this.endPage,
    this.currentPage,
    this.durationSec,
  });

  /// Pages for the session; a session is written only when > 0.
  final int pages;
  final double progress;
  final int? startPage;
  final int? endPage;

  /// `round(progress × page_count)` when the page count is known and the reader
  /// moved since it opened (or since the previous checkpoint); null otherwise, so
  /// opening and closing a book never overwrites a page logged by hand.
  final int? currentPage;
  final int? durationSec;

  bool get recordsSession => pages > 0;
}

/// Tracks progress since the last recorded session: the baseline moves only when
/// a session is recorded, so pause → resume → exit never counts a page twice and
/// paging back then forward again does not inflate the count.
class ReaderSessionTracker {
  ReaderSessionTracker({required double startProgress, required this.pageCount, DateTime Function()? now})
    : _baseline = startProgress,
      _lastCheckpoint = startProgress,
      _now = now ?? DateTime.now {
    _activeSince = _now();
  }

  final int? pageCount;
  final DateTime Function() _now;
  double _baseline;

  /// Position at open / at the previous checkpoint (decides `current_page`).
  double _lastCheckpoint;
  int _forward = 0;
  Duration _active = Duration.zero;
  DateTime? _activeSince;

  double get baseline => _baseline;
  int get virtualPagesForward => _forward;

  /// +1 for a page turned forward, -1 backward (jumps through the TOC / slider
  /// are not page turns).
  void pageTurned(int delta) => _forward += delta;

  /// The app went to the background: stop the reading clock.
  void pause() {
    final since = _activeSince;
    if (since != null) _active += _now().difference(since);
    _activeSince = null;
  }

  void resume() => _activeSince ??= _now();

  /// Computes the checkpoint for [progressNow]; when it records a session the
  /// baseline, page counter and clock restart from here.
  ReaderCheckpoint checkpoint(double progressNow) {
    final pc = pageCount;
    final pages = readerSessionPages(
      progressAtOpen: _baseline,
      progressNow: progressNow,
      pageCount: pc,
      virtualPagesForward: _forward,
    );
    final since = _activeSince;
    final active = _active + (since == null ? Duration.zero : _now().difference(since));
    final known = pc != null && pc > 0;
    final cp = ReaderCheckpoint(
      pages: pages,
      progress: progressNow,
      startPage: known ? (_baseline * pc).round() : null,
      endPage: known ? (progressNow * pc).round() : null,
      currentPage: known && progressNow != _lastCheckpoint ? (progressNow * pc).round().clamp(0, pc) : null,
      durationSec: active.inSeconds > 0 ? active.inSeconds : null,
    );
    _lastCheckpoint = progressNow;
    if (cp.recordsSession) {
      _baseline = progressNow;
      _forward = 0;
      _active = Duration.zero;
      if (_activeSince != null) _activeSince = _now();
    }
    return cp;
  }
}
