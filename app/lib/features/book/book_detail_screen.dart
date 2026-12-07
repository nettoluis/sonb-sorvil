import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../app/router.dart';
import '../../core/dates.dart';
import '../../core/db/database.dart';
import '../../core/sync/row_codec.dart';
import '../../data/sessions_repository.dart';
import '../../domain/reading_status.dart';
import '../../ui/book_cover.dart';
import '../../ui/widgets.dart';
import '../import/import_ebook.dart';
import '../logging/log_reading_sheet.dart';
import '../reader/reader_providers.dart';

class BookDetailScreen extends ConsumerWidget {
  const BookDetailScreen({super.key, required this.bookId});
  final String bookId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final book = ref.watch(bookProvider(bookId));
    final entry = ref.watch(shelfEntryProvider(bookId)).value;
    final user = ref.watch(currentUserProvider);
    final b = book.value;
    final onShelf = entry != null && !entry.deleted;

    return Scaffold(
      appBar: AppBar(
        actions: [
          if (b != null)
            IconButton(
              tooltip: 'Editar dados do livro',
              icon: const Icon(Icons.edit_outlined),
              onPressed: () => context.push(Routes.editBook(bookId)),
            ),
          if (b != null && (onShelf || b.createdBy == user?.id))
            PopupMenuButton<String>(
              onSelected: (v) => _menu(context, ref, v),
              itemBuilder: (_) => [
                if (onShelf) const PopupMenuItem(value: 'remove', child: Text('Tirar da estante')),
                if (b.createdBy == user?.id) const PopupMenuItem(value: 'delete', child: Text('Excluir do catálogo')),
              ],
            ),
        ],
      ),
      body: AsyncBody(
        value: book,
        builder: (b) => b == null || b.deleted
            ? const EmptyState(
                icon: Icons.menu_book_outlined,
                title: 'Livro não encontrado',
                message: 'Ele pode ter sido excluído do catálogo.',
              )
            : _DetailBody(book: b, entry: onShelf ? entry : null),
      ),
    );
  }

  Future<void> _menu(BuildContext context, WidgetRef ref, String action) async {
    final user = ref.read(currentUserProvider);
    if (user == null) return;
    if (action == 'remove') {
      await ref.read(shelfRepositoryProvider).removeFromShelf(userId: user.id, bookId: bookId);
      if (context.mounted) showSnack(context, 'Livro retirado da estante.');
    } else if (action == 'delete') {
      final ok = await showDialog<bool>(
        context: context,
        builder: (d) => AlertDialog(
          title: const Text('Excluir do catálogo?'),
          content: const Text('O livro some do catálogo de todos que usam este servidor.'),
          actions: [
            TextButton(onPressed: () => Navigator.pop(d, false), child: const Text('Cancelar')),
            FilledButton(onPressed: () => Navigator.pop(d, true), child: const Text('Excluir')),
          ],
        ),
      );
      if (ok == true) {
        await ref.read(booksRepositoryProvider).deleteBook(bookId);
        if (context.mounted) context.pop();
      }
    }
  }
}

class _DetailBody extends ConsumerWidget {
  const _DetailBody({required this.book, required this.entry});

  final BookRow book;
  final UserBookRow? entry;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final t = Theme.of(context);
    final authors = decodeAuthors(book.authors).join(', ');
    final meta = [
      if (book.publisher != null) book.publisher!,
      if (book.publishedYear != null) '${book.publishedYear}',
      if (book.pageCount != null) '${book.pageCount} páginas',
    ].join(' · ');
    final sessions = ref.watch(bookSessionsProvider(book.id));

    return ListView(
      padding: const EdgeInsets.fromLTRB(20, 0, 20, 40),
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            BookCover(title: book.title, coverUrl: book.coverUrl, width: 100, radius: 10),
            const SizedBox(width: 18),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(book.title, style: t.textTheme.headlineSmall),
                  if (book.subtitle != null) ...[
                    const SizedBox(height: 4),
                    Text(book.subtitle!, style: t.textTheme.bodyLarge),
                  ],
                  if (authors.isNotEmpty) ...[
                    const SizedBox(height: 8),
                    Text(authors, style: t.textTheme.titleSmall?.copyWith(color: t.colorScheme.primary)),
                  ],
                  if (meta.isNotEmpty) ...[
                    const SizedBox(height: 8),
                    Text(meta, style: t.textTheme.bodySmall?.copyWith(color: t.colorScheme.onSurfaceVariant)),
                  ],
                  if (book.isbn13 != null)
                    Text(
                      'ISBN ${book.isbn13}',
                      style: t.textTheme.bodySmall?.copyWith(color: t.colorScheme.onSurfaceVariant),
                    ),
                ],
              ),
            ),
          ],
        ),
        const SizedBox(height: 24),
        _ShelfCard(book: book, entry: entry),
        const SizedBox(height: 16),
        Row(
          children: [
            Expanded(
              child: FilledButton.tonalIcon(
                onPressed: () => showLogReadingSheet(context, bookId: book.id),
                icon: const Icon(Icons.edit_note_rounded),
                label: const Text('Registrar leitura'),
              ),
            ),
            const SizedBox(width: 12),
            Expanded(child: _EbookButton(bookId: book.id, entry: entry)),
          ],
        ),
        if (entry?.ebookHash != null) _MissingEbookHint(hash: entry!.ebookHash!),
        if (book.description != null) ...[
          const SizedBox(height: 24),
          const SectionHeader('Sinopse'),
          _Description(text: book.description!),
        ],
        const SizedBox(height: 24),
        const SectionHeader('Sessões de leitura'),
        AsyncBody(
          value: sessions,
          builder: (list) => list.isEmpty
              ? Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 8),
                  child: Text(
                    'Nenhuma leitura registrada para este livro.',
                    style: t.textTheme.bodyMedium?.copyWith(color: t.colorScheme.onSurfaceVariant),
                  ),
                )
              : Card(
                  clipBehavior: Clip.antiAlias,
                  child: Column(
                    children: [
                      for (var i = 0; i < list.length; i++) ...[
                        if (i > 0) const Divider(indent: 20, endIndent: 20),
                        _SessionTile(s: list[i]),
                      ],
                    ],
                  ),
                ),
        ),
      ],
    );
  }
}

class _ShelfCard extends ConsumerWidget {
  const _ShelfCard({required this.book, required this.entry});

  final BookRow book;
  final UserBookRow? entry;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final t = Theme.of(context);
    final user = ref.watch(currentUserProvider);
    final shelf = ref.read(shelfRepositoryProvider);
    final e = entry;
    final status = ReadingStatus.fromWire(e?.status);

    Future<void> setStatus(ReadingStatus s) async {
      if (user == null) return;
      // started_on / finished_on: today per the clock now, not when this was built.
      final today = localDateString(ref.read(clockProvider).now());
      await shelf.setStatus(userId: user.id, bookId: book.id, status: s, today: today);
      if (context.mounted) {
        showSnack(context, switch (s) {
          ReadingStatus.reading => 'Boa leitura!',
          ReadingStatus.wantToRead => 'Adicionado a "Quero ler".',
          ReadingStatus.finished => 'Livro concluído. Parabéns!',
          ReadingStatus.abandoned => 'Livro marcado como abandonado.',
        });
      }
    }

    final actions = <Widget>[
      if (status == null || status == ReadingStatus.abandoned || status == ReadingStatus.wantToRead)
        FilledButton(
          onPressed: () => setStatus(ReadingStatus.reading),
          child: Text(status == ReadingStatus.abandoned ? 'Retomar leitura' : 'Começar a ler'),
        ),
      if (status == null)
        OutlinedButton(onPressed: () => setStatus(ReadingStatus.wantToRead), child: const Text('Quero ler')),
      if (status == ReadingStatus.reading) ...[
        FilledButton(onPressed: () => setStatus(ReadingStatus.finished), child: const Text('Concluir')),
        OutlinedButton(onPressed: () => setStatus(ReadingStatus.abandoned), child: const Text('Abandonar')),
      ],
      if (status == ReadingStatus.finished)
        OutlinedButton(onPressed: () => setStatus(ReadingStatus.reading), child: const Text('Ler de novo')),
    ];

    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(
                  switch (status) {
                    ReadingStatus.reading => Icons.auto_stories,
                    ReadingStatus.wantToRead => Icons.bookmark,
                    ReadingStatus.finished => Icons.emoji_events,
                    ReadingStatus.abandoned => Icons.do_not_disturb_on,
                    null => Icons.bookmark_border,
                  },
                  color: t.colorScheme.primary,
                ),
                const SizedBox(width: 10),
                Text(status?.singular ?? 'Fora da estante', style: t.textTheme.titleMedium),
              ],
            ),
            if (e != null && status == ReadingStatus.reading) ...[
              const SizedBox(height: 14),
              if (book.pageCount != null && book.pageCount! > 0)
                ClipRRect(
                  borderRadius: BorderRadius.circular(4),
                  child: LinearProgressIndicator(
                    value: (e.currentPage / book.pageCount!).clamp(0.0, 1.0),
                    minHeight: 8,
                  ),
                ),
              ListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(
                  book.pageCount != null
                      ? 'Página ${e.currentPage} de ${book.pageCount}'
                      : 'Página ${e.currentPage}',
                ),
                trailing: TextButton(
                  onPressed: () => _editPage(context, ref, e.currentPage),
                  child: const Text('Alterar'),
                ),
              ),
            ],
            if (e != null) ...[
              Wrap(
                spacing: 8,
                runSpacing: 4,
                children: [
                  ActionChip(
                    avatar: const Icon(Icons.play_arrow_rounded, size: 18),
                    label: Text(e.startedOn == null ? 'Início: —' : 'Início: ${formatDay(e.startedOn!)}'),
                    onPressed: () => _editDate(context, ref, e, start: true),
                  ),
                  if (status == ReadingStatus.finished || e.finishedOn != null)
                    ActionChip(
                      avatar: const Icon(Icons.flag_rounded, size: 18),
                      label: Text(e.finishedOn == null ? 'Fim: —' : 'Fim: ${formatDay(e.finishedOn!)}'),
                      onPressed: () => _editDate(context, ref, e, start: false),
                    ),
                ],
              ),
              const SizedBox(height: 8),
              Row(
                children: [
                  Text('Nota', style: t.textTheme.bodyMedium),
                  const SizedBox(width: 8),
                  for (var i = 1; i <= 5; i++)
                    IconButton(
                      visualDensity: VisualDensity.compact,
                      tooltip: '$i ${i == 1 ? 'estrela' : 'estrelas'}',
                      icon: Icon(
                        (e.rating ?? 0) >= i ? Icons.star_rounded : Icons.star_outline_rounded,
                        color: t.colorScheme.primary,
                      ),
                      onPressed: user == null
                          ? null
                          : () => shelf.setRating(userId: user.id, bookId: book.id, rating: e.rating == i ? null : i),
                    ),
                ],
              ),
            ],
            const SizedBox(height: 12),
            Wrap(spacing: 10, runSpacing: 8, children: actions),
          ],
        ),
      ),
    );
  }

  Future<void> _editPage(BuildContext context, WidgetRef ref, int current) async {
    final c = TextEditingController(text: '$current');
    final page = await showDialog<int>(
      context: context,
      builder: (d) => AlertDialog(
        title: const Text('Página atual'),
        content: TextField(
          controller: c,
          autofocus: true,
          keyboardType: TextInputType.number,
          inputFormatters: [FilteringTextInputFormatter.digitsOnly],
          decoration: InputDecoration(
            helperText: book.pageCount == null ? null : 'O livro tem ${book.pageCount} páginas',
          ),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(d), child: const Text('Cancelar')),
          FilledButton(onPressed: () => Navigator.pop(d, int.tryParse(c.text)), child: const Text('Salvar')),
        ],
      ),
    );
    c.dispose();
    final user = ref.read(currentUserProvider);
    if (page == null || user == null) return;
    final capped = book.pageCount != null && page > book.pageCount! ? book.pageCount! : page;
    await ref.read(shelfRepositoryProvider).setCurrentPage(userId: user.id, bookId: book.id, page: capped);
  }

  Future<void> _editDate(BuildContext context, WidgetRef ref, UserBookRow e, {required bool start}) async {
    final today = parseDay(localDateString(ref.read(clockProvider).now()));
    final first = DateTime.utc(1950);
    final currentValue = start ? e.startedOn : e.finishedOn;
    // Synced dates may be malformed or out of the picker's range: start at today then.
    final stored = currentValue == null ? null : tryParseDay(currentValue);
    final picked = await showDatePicker(
      context: context,
      initialDate: stored == null || stored.isAfter(today) || stored.isBefore(first) ? today : stored,
      firstDate: first,
      lastDate: today,
      helpText: start ? 'Começou a ler em' : 'Terminou em',
    );
    final user = ref.read(currentUserProvider);
    if (picked == null || user == null) return;
    final day = dayString(DateTime.utc(picked.year, picked.month, picked.day));
    await ref.read(shelfRepositoryProvider).setDates(
      userId: user.id,
      bookId: book.id,
      startedOn: start ? day : e.startedOn,
      finishedOn: start ? e.finishedOn : day,
    );
  }
}

class _Description extends StatefulWidget {
  const _Description({required this.text});
  final String text;

  @override
  State<_Description> createState() => _DescriptionState();
}

class _DescriptionState extends State<_Description> {
  bool _open = false;

  @override
  Widget build(BuildContext context) => InkWell(
    borderRadius: BorderRadius.circular(8),
    onTap: () => setState(() => _open = !_open),
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 4),
      child: Text(
        widget.text,
        maxLines: _open ? null : 5,
        overflow: _open ? null : TextOverflow.fade,
        style: Theme.of(context).textTheme.bodyMedium?.copyWith(height: 1.5),
      ),
    ),
  );
}

class _SessionTile extends ConsumerWidget {
  const _SessionTile({required this.s});
  final SessionWithBook s;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final r = s.session;
    final range = (r.startPage != null && r.endPage != null) ? ' · pág. ${r.startPage}–${r.endPage}' : '';
    return ListTile(
      leading: Icon(r.source == 'reader' ? Icons.chrome_reader_mode_outlined : Icons.edit_note_rounded),
      title: Text('${r.pages} ${r.pages == 1 ? 'página' : 'páginas'}$range'),
      subtitle: Text(
        r.syncError != null ? '${formatDay(r.date)} · não sincronizado (${r.syncError})' : formatDay(r.date),
      ),
      trailing: IconButton(
        tooltip: 'Apagar sessão',
        icon: const Icon(Icons.delete_outline),
        onPressed: () async {
          final ok = await showDialog<bool>(
            context: context,
            builder: (d) => AlertDialog(
              title: const Text('Apagar esta sessão?'),
              content: Text('${r.pages} páginas em ${formatDay(r.date)} deixam de contar na sequência.'),
              actions: [
                TextButton(onPressed: () => Navigator.pop(d, false), child: const Text('Cancelar')),
                FilledButton(onPressed: () => Navigator.pop(d, true), child: const Text('Apagar')),
              ],
            ),
          );
          if (ok == true) await ref.read(sessionsRepositoryProvider).deleteSession(r.id);
        },
      ),
    );
  }
}

/// "Abrir e-book" when this book's file is on the device, otherwise "Importar
/// e-book" (file picker; the file gets linked to this book).
class _EbookButton extends ConsumerWidget {
  const _EbookButton({required this.bookId, required this.entry});
  final String bookId;
  final UserBookRow? entry;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final hash = entry?.ebookHash;
    final file = hash == null ? null : ref.watch(ebookFileProvider(hash));
    final path = file?.value;
    if (path != null || (file?.isLoading ?? false)) {
      return OutlinedButton.icon(
        key: const Key('open-ebook'),
        onPressed: path == null ? null : () => context.push(Routes.reader(bookId)),
        icon: const Icon(Icons.chrome_reader_mode_outlined),
        label: const Text('Abrir e-book'),
      );
    }
    return OutlinedButton.icon(
      key: const Key('import-ebook'),
      onPressed: () => importEbookFlow(context, ref, forBookId: bookId),
      icon: const Icon(Icons.upload_file),
      label: const Text('Importar e-book'),
    );
  }
}

/// The entry has an `ebook_hash` (synced from another device) but the file is
/// not on this one.
class _MissingEbookHint extends ConsumerWidget {
  const _MissingEbookHint({required this.hash});
  final String hash;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final file = ref.watch(ebookFileProvider(hash));
    if (file.isLoading || file.value != null) return const SizedBox.shrink();
    final t = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(top: 10),
      child: Row(
        children: [
          Icon(Icons.info_outline, size: 18, color: t.colorScheme.onSurfaceVariant),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              'Importe o arquivo deste livro neste aparelho',
              style: t.textTheme.bodySmall?.copyWith(color: t.colorScheme.onSurfaceVariant),
            ),
          ),
        ],
      ),
    );
  }
}
