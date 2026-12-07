import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../app/router.dart';
import '../core/dates.dart';
import '../core/sync/row_codec.dart';
import '../data/shelf_repository.dart';
import '../domain/reading_status.dart';
import 'book_cover.dart';

class ShelfTile extends StatelessWidget {
  const ShelfTile({super.key, required this.entry});
  final ShelfEntry entry;

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    final book = entry.book;
    final authors = book == null ? '' : decodeAuthors(book.authors).join(', ');
    final status = ReadingStatus.fromWire(entry.entry.status);
    final muted = t.textTheme.bodySmall?.copyWith(color: t.colorScheme.onSurfaceVariant);
    return Card(
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: () => context.push(Routes.book(entry.entry.bookId)),
        child: Padding(
          padding: const EdgeInsets.all(12),
          child: Row(
            children: [
              BookCover(title: entry.title, coverUrl: book?.coverUrl, width: 52),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      entry.title,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: t.textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600),
                    ),
                    if (authors.isNotEmpty)
                      Text(authors, maxLines: 1, overflow: TextOverflow.ellipsis, style: muted),
                    const SizedBox(height: 8),
                    ..._details(context, status, muted),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  List<Widget> _details(BuildContext context, ReadingStatus? status, TextStyle? muted) {
    final e = entry.entry;
    switch (status) {
      case ReadingStatus.reading:
        final p = entry.progress;
        return [
          if (p != null)
            ClipRRect(
              borderRadius: BorderRadius.circular(4),
              child: LinearProgressIndicator(value: p, minHeight: 6),
            ),
          const SizedBox(height: 6),
          Text(
            entry.pageCount != null
                ? 'pág. ${e.currentPage} de ${entry.pageCount} · ${((p ?? 0) * 100).round()}%'
                : p != null
                ? 'e-book · ${(p * 100).floor()}%'
                : 'pág. ${e.currentPage}',
            style: muted,
          ),
        ];
      case ReadingStatus.finished:
        return [
          Row(
            children: [
              if (e.rating != null) ...[
                for (var i = 1; i <= 5; i++)
                  Icon(i <= e.rating! ? Icons.star_rounded : Icons.star_outline_rounded, size: 16, color: Theme.of(context).colorScheme.primary),
                const SizedBox(width: 8),
              ],
              Flexible(
                child: Text(e.finishedOn != null ? 'Lido em ${formatDay(e.finishedOn!)}' : 'Lido', style: muted),
              ),
            ],
          ),
        ];
      case ReadingStatus.abandoned:
        return [Text('Parou na pág. ${e.currentPage}', style: muted)];
      case ReadingStatus.wantToRead:
      case null:
        return [
          Text(entry.pageCount != null ? '${entry.pageCount} páginas' : 'Quero ler', style: muted),
        ];
    }
  }
}
