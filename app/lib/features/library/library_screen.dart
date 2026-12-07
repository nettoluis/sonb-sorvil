import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../app/router.dart';
import '../../data/shelf_repository.dart';
import '../../domain/reading_status.dart';
import '../../ui/shelf_tile.dart';
import '../../ui/sync_indicator.dart';
import '../../ui/widgets.dart';

final shelfProvider = StreamProvider.family<List<ShelfEntry>, ReadingStatus>(
  (ref, status) => ref.watch(shelfRepositoryProvider).watchByStatus(status),
);

class LibraryScreen extends ConsumerWidget {
  const LibraryScreen({super.key});

  static const _tabs = [ReadingStatus.reading, ReadingStatus.wantToRead, ReadingStatus.finished, ReadingStatus.abandoned];

  @override
  Widget build(BuildContext context, WidgetRef ref) => DefaultTabController(
    length: _tabs.length,
    child: Scaffold(
      appBar: AppBar(
        title: const Text('Estante'),
        actions: const [SyncIndicator()],
        bottom: TabBar(
          isScrollable: true,
          tabAlignment: TabAlignment.start,
          tabs: [
            for (final s in _tabs)
              Tab(
                child: Consumer(
                  builder: (context, ref, _) {
                    final n = ref.watch(shelfProvider(s)).value?.length;
                    return Text(n == null || n == 0 ? s.tabLabel : '${s.tabLabel} · $n');
                  },
                ),
              ),
          ],
        ),
      ),
      body: TabBarView(children: [for (final s in _tabs) _ShelfList(status: s)]),
    ),
  );
}

class _ShelfList extends ConsumerWidget {
  const _ShelfList({required this.status});
  final ReadingStatus status;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final (IconData icon, String title, String message) = switch (status) {
      ReadingStatus.reading => (Icons.auto_stories_outlined, 'Nada em leitura', 'Comece um livro pelo catálogo.'),
      ReadingStatus.wantToRead => (
        Icons.bookmark_add_outlined,
        'Sua lista "Quero ler" está vazia',
        'Marque livros do catálogo para ler depois.',
      ),
      ReadingStatus.finished => (Icons.emoji_events_outlined, 'Nenhum livro concluído ainda', 'Eles aparecem aqui.'),
      ReadingStatus.abandoned => (Icons.do_not_disturb_on_outlined, 'Nenhum livro abandonado', 'Ainda bem.'),
    };
    return RefreshIndicator(
      onRefresh: () => ref.read(syncControllerProvider.notifier).syncNow(),
      child: AsyncBody(
        value: ref.watch(shelfProvider(status)),
        builder: (list) => list.isEmpty
            ? ListView(
                physics: const AlwaysScrollableScrollPhysics(),
                children: [
                  const SizedBox(height: 48),
                  EmptyState(
                    icon: icon,
                    title: title,
                    message: message,
                    action: OutlinedButton(onPressed: () => context.go(Routes.catalog), child: const Text('Abrir catálogo')),
                  ),
                ],
              )
            : ListView.separated(
                physics: const AlwaysScrollableScrollPhysics(),
                padding: const EdgeInsets.all(16),
                itemCount: list.length,
                separatorBuilder: (_, _) => const SizedBox(height: 10),
                itemBuilder: (_, i) => ShelfTile(entry: list[i]),
              ),
      ),
    );
  }
}
