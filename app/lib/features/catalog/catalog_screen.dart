import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../app/router.dart';
import '../../core/db/database.dart';
import '../../core/sync/row_codec.dart';
import '../../data/books_repository.dart';
import '../../domain/reading_status.dart';
import '../../ui/book_cover.dart';
import '../../ui/sync_indicator.dart';
import '../../ui/widgets.dart';
import 'add_book.dart';

/// Book id -> my shelf entry, to badge catalog rows.
final myShelfByBookProvider = StreamProvider<Map<String, UserBookRow>>(
  (ref) => ref.watch(shelfRepositoryProvider).watchAll().map((rows) => {for (final r in rows) r.bookId: r}),
);

class CatalogScreen extends ConsumerStatefulWidget {
  const CatalogScreen({super.key});

  @override
  ConsumerState<CatalogScreen> createState() => _CatalogScreenState();
}

class _CatalogScreenState extends ConsumerState<CatalogScreen> {
  final _query = TextEditingController();

  @override
  void dispose() {
    _query.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final books = ref.watch(allBooksProvider);
    final shelf = ref.watch(myShelfByBookProvider).value ?? const {};
    return Scaffold(
      appBar: AppBar(
        title: const Text('Catálogo'),
        actions: const [SyncIndicator()],
        bottom: PreferredSize(
          preferredSize: const Size.fromHeight(64),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
            child: TextField(
              controller: _query,
              onChanged: (_) => setState(() {}),
              textInputAction: TextInputAction.search,
              decoration: InputDecoration(
                hintText: 'Buscar por título, autor ou ISBN',
                prefixIcon: const Icon(Icons.search),
                suffixIcon: _query.text.isEmpty
                    ? null
                    : IconButton(
                        tooltip: 'Limpar busca',
                        icon: const Icon(Icons.close),
                        onPressed: () => setState(_query.clear),
                      ),
                contentPadding: const EdgeInsets.symmetric(vertical: 12),
              ),
            ),
          ),
        ),
      ),
      floatingActionButton: FloatingActionButton.extended(
        onPressed: () => showAddBookSheet(context, ref),
        icon: const Icon(Icons.add),
        label: const Text('Adicionar'),
      ),
      body: RefreshIndicator(
        onRefresh: () => ref.read(syncControllerProvider.notifier).syncNow(),
        child: AsyncBody(
          value: books,
          builder: (all) {
            final list = BooksRepository.filter(all, _query.text);
            if (list.isEmpty) {
              return ListView(
                physics: const AlwaysScrollableScrollPhysics(),
                children: [
                  const SizedBox(height: 48),
                  all.isEmpty
                      ? EmptyState(
                          icon: Icons.local_library_outlined,
                          title: 'O catálogo está vazio',
                          message: 'Escaneie o código de barras de um livro ou cadastre-o à mão. '
                              'Os livros são compartilhados com quem usa o mesmo servidor.',
                          action: FilledButton.tonalIcon(
                            onPressed: () => showAddBookSheet(context, ref),
                            icon: const Icon(Icons.add),
                            label: const Text('Adicionar livro'),
                          ),
                        )
                      : EmptyState(
                          icon: Icons.search_off,
                          title: 'Nada encontrado',
                          message: 'Nenhum livro corresponde a "${_query.text}".',
                          action: OutlinedButton(
                            onPressed: () => showAddBookSheet(context, ref),
                            child: const Text('Adicionar livro'),
                          ),
                        ),
                ],
              );
            }
            return ListView.builder(
              physics: const AlwaysScrollableScrollPhysics(),
              padding: const EdgeInsets.only(top: 4, bottom: 96),
              itemCount: list.length,
              itemBuilder: (_, i) => _CatalogRow(book: list[i], entry: shelf[list[i].id]),
            );
          },
        ),
      ),
    );
  }
}

class _CatalogRow extends StatelessWidget {
  const _CatalogRow({required this.book, this.entry});
  final BookRow book;
  final UserBookRow? entry;

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    final authors = decodeAuthors(book.authors).join(', ');
    final meta = [
      if (authors.isNotEmpty) authors,
      if (book.publishedYear != null) '${book.publishedYear}',
    ].join(' · ');
    final status = entry == null || entry!.deleted ? null : ReadingStatus.fromWire(entry!.status);
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      leading: BookCover(title: book.title, coverUrl: book.coverUrl, width: 40, radius: 6),
      title: Text(book.title, maxLines: 2, overflow: TextOverflow.ellipsis),
      subtitle: meta.isEmpty ? null : Text(meta, maxLines: 1, overflow: TextOverflow.ellipsis),
      trailing: status == null
          ? null
          : Container(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
              decoration: BoxDecoration(
                color: t.colorScheme.secondaryContainer,
                borderRadius: BorderRadius.circular(12),
              ),
              child: Text(status.singular, style: t.textTheme.labelSmall),
            ),
      onTap: () => context.push(Routes.book(book.id)),
    );
  }
}
