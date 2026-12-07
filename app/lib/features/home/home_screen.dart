import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../app/router.dart';
import '../../app/theme.dart';
import '../../domain/streak.dart';
import '../../ui/charts.dart';
import '../../ui/shelf_tile.dart';
import '../../ui/sync_indicator.dart';
import '../../ui/widgets.dart';
import '../logging/log_reading_sheet.dart';

class HomeScreen extends ConsumerWidget {
  const HomeScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final today = ref.watch(todayProvider);
    final pages = ref.watch(pagesByDateProvider).value ?? const <String, int>{};
    final goal = ref.watch(dailyGoalProvider).value ?? 20;
    final reading = ref.watch(readingShelfProvider);
    final user = ref.watch(currentUserProvider);
    final streak = computeStreak(pages, today: today);
    final progress = goalProgress(pages, today: today, goal: goal);
    final firstName = (user?.displayName ?? '').split(' ').first;

    return Scaffold(
      appBar: AppBar(
        title: Text(firstName.isEmpty ? 'Hoje' : 'Olá, $firstName'),
        actions: [
          const SyncIndicator(),
          IconButton(
            tooltip: 'Configurações',
            icon: const Icon(Icons.settings_outlined),
            onPressed: () => context.push(Routes.settings),
          ),
        ],
      ),
      body: RefreshIndicator(
        onRefresh: () => ref.read(syncControllerProvider.notifier).syncNow(),
        child: ListView(
          physics: const AlwaysScrollableScrollPhysics(),
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 32),
          children: [
            _TodayCard(streak: streak, progress: progress),
            const SizedBox(height: 16),
            FilledButton.icon(
              onPressed: () => showLogReadingSheet(context),
              icon: const Icon(Icons.edit_note_rounded, size: 26),
              label: const Text('Registrar leitura'),
            ),
            const SizedBox(height: 28),
            const SectionHeader('Lendo agora'),
            AsyncBody(
              value: reading,
              builder: (list) => list.isEmpty
                  ? Card(
                      child: EmptyState(
                        icon: Icons.auto_stories_outlined,
                        title: 'Nenhum livro em leitura',
                        message: 'Escolha um livro no catálogo e toque em "Começar a ler".',
                        action: OutlinedButton(
                          onPressed: () => context.go(Routes.catalog),
                          child: const Text('Abrir catálogo'),
                        ),
                      ),
                    )
                  : Column(
                      children: [
                        for (final e in list)
                          Padding(padding: const EdgeInsets.only(bottom: 10), child: ShelfTile(entry: e)),
                      ],
                    ),
            ),
            const SizedBox(height: 18),
            SectionHeader(
              'Últimas 12 semanas',
              trailing: Text(
                'Maior sequência: ${streak.longest} ${streak.longest == 1 ? 'dia' : 'dias'}',
                style: Theme.of(context).textTheme.bodySmall,
              ),
            ),
            Card(
              child: Padding(
                padding: const EdgeInsets.all(16),
                child: ReadingHeatmap(days: heatmap(pages, today: today, weeks: 12), goal: goal),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _TodayCard extends StatelessWidget {
  const _TodayCard({required this.streak, required this.progress});

  final StreakInfo streak;
  final GoalProgress progress;

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    final days = streak.current;
    final pending = streak.alive && !streak.readToday;
    final flameColor = !streak.alive
        ? t.colorScheme.outline
        : pending
        ? SorvilColors.flame.withValues(alpha: 0.55)
        : SorvilColors.flame;
    final note = !streak.alive
        ? 'Leia hoje para começar uma sequência.'
        : pending
        ? 'Leia hoje para manter a sequência.'
        : 'Leitura de hoje registrada.';
    return Card(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(20, 20, 16, 20),
        child: Row(
          children: [
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.end,
                    children: [
                      Icon(Icons.local_fire_department_rounded, size: 44, color: flameColor),
                      const SizedBox(width: 4),
                      Text('$days', style: t.textTheme.displaySmall?.copyWith(height: 1)),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Text(
                    days == 1 ? '1 dia seguido' : '$days dias seguidos',
                    style: t.textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600),
                  ),
                  const SizedBox(height: 4),
                  Text(note, style: t.textTheme.bodySmall?.copyWith(color: t.colorScheme.onSurfaceVariant)),
                ],
              ),
            ),
            const SizedBox(width: 12),
            GoalRing(progress: progress),
          ],
        ),
      ),
    );
  }
}
