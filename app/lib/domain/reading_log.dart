/// "Registrar leitura" rules (docs/api.md "Sequência e páginas"). Pure Dart.
library;

import 'dart:math' as math;

enum LogMode {
  /// "Li N páginas"
  pages,

  /// "Li até a página X": pages = X − current_page
  untilPage,
}

class LogEntry {
  const LogEntry({required this.pages, required this.newCurrentPage, this.startPage, this.endPage});
  final int pages;
  final int newCurrentPage;
  final int? startPage;
  final int? endPage;
}

class LogError implements Exception {
  const LogError(this.message);
  final String message;
  @override
  String toString() => message;
}

LogEntry computeLogEntry({
  required LogMode mode,
  required int value,
  required int currentPage,
  int? pageCount,
}) {
  final total = (pageCount != null && pageCount > 0) ? pageCount : null;
  switch (mode) {
    case LogMode.pages:
      if (value <= 0) throw const LogError('Informe um número de páginas maior que zero.');
      final advanced = currentPage + value;
      return LogEntry(
        pages: value,
        newCurrentPage: total == null ? advanced : math.min(advanced, total),
      );
    case LogMode.untilPage:
      if (total != null && value > total) {
        throw LogError('O livro tem $total páginas.');
      }
      final pages = value - currentPage;
      if (pages <= 0) {
        throw LogError('A página precisa ser maior que a atual ($currentPage).');
      }
      return LogEntry(pages: pages, newCurrentPage: value, startPage: currentPage, endPage: value);
  }
}
