/// Automatic reading sessions (docs/api.md "Sequência e páginas" → Leitor): on exit
/// or pause, `pages = round(Δprogress × page_count)`; without `page_count`, the
/// reader's virtual pages turned forward. Recorded only when `pages > 0`.
///
/// Δprogress is the sum of the progress moved by page turns only: jumps (slider,
/// TOC, internal links) are navigation, not reading, so they neither add the
/// pages jumped over nor drop what was read before them.
library;

/// Pages read for [progressRead] (Σ Δprogress of page turns; pure rule).
int readerSessionPages({
  required double progressRead,
  int? pageCount,
  required int virtualPagesForward,
}) {
  if (pageCount != null && pageCount > 0) {
    return (progressRead * pageCount).round();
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

/// Tracks reading since the last recorded session. Only page turns count, net:
/// what was read carries over until a session is recorded, so pause → resume →
/// exit never counts a page twice and paging back then forward again does not
/// inflate the count. Jumps just move the position.
class ReaderSessionTracker {
  ReaderSessionTracker({required double startProgress, required this.pageCount, DateTime Function()? now})
    : _start = startProgress,
      _at = startProgress,
      _lastCheckpoint = startProgress,
      _now = now ?? DateTime.now {
    _activeSince = _now();
  }

  final int? pageCount;
  final DateTime Function() _now;

  /// Where the pending session's reading began (its start page).
  double _start;

  /// The position after the last page turn (or [_start]).
  double _at;

  /// Σ (to − from) over the page turns of the pending session.
  double _read = 0;
  int _forward = 0;

  /// The pending session is one run of pages (no jump after reading began).
  bool _contiguous = true;

  /// Position at open / at the previous checkpoint (decides `current_page`).
  double _lastCheckpoint;
  Duration _active = Duration.zero;
  DateTime? _activeSince;

  int get virtualPagesForward => _forward;

  /// A page turn: [delta] +1 forward / -1 backward, moving the progress from
  /// [from] to [to]. Jumps (TOC, slider, links) are not reported here.
  void pageTurned(int delta, double from, double to) {
    if (from != _at) _jumped(from);
    _read += to - from;
    _forward += delta;
    _at = to;
  }

  /// The position moved without a page turn (to [to]).
  void _jumped(double to) {
    if (_read == 0 && _forward == 0) {
      _start = to; // nothing read yet: the session starts here
    } else {
      _contiguous = false;
    }
    _at = to;
  }

  /// The app went to the background: stop the reading clock.
  void pause() {
    final since = _activeSince;
    if (since != null) _active += _now().difference(since);
    _activeSince = null;
  }

  void resume() => _activeSince ??= _now();

  /// Computes the checkpoint at [progressNow]; when it records a session the
  /// page counters, start and clock restart from here.
  ReaderCheckpoint checkpoint(double progressNow) {
    if (progressNow != _at) _jumped(progressNow);
    final pc = pageCount;
    final pages = readerSessionPages(progressRead: _read, pageCount: pc, virtualPagesForward: _forward);
    final since = _activeSince;
    final active = _active + (since == null ? Duration.zero : _now().difference(since));
    final known = pc != null && pc > 0;
    final range = known && _contiguous;
    final cp = ReaderCheckpoint(
      pages: pages,
      progress: progressNow,
      startPage: range ? (_start * pc).round() : null,
      endPage: range ? (progressNow * pc).round() : null,
      currentPage: known && progressNow != _lastCheckpoint ? (progressNow * pc).round().clamp(0, pc) : null,
      durationSec: active.inSeconds > 0 ? active.inSeconds : null,
    );
    _lastCheckpoint = progressNow;
    if (cp.recordsSession) {
      _start = progressNow;
      _at = progressNow;
      _read = 0;
      _forward = 0;
      _contiguous = true;
      _active = Duration.zero;
      if (_activeSince != null) _activeSince = _now();
    }
    return cp;
  }
}
