import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../app/theme.dart';
import '../../core/dates.dart';
import '../../domain/streak.dart';
import '../../ui/charts.dart';
import '../../ui/sync_indicator.dart';
import '../../ui/widgets.dart';
import '../library/library_screen.dart';
import '../../domain/reading_status.dart';

/// `yyyy-MM` keys of the last [n] months ending with [today]'s month.
List<String> lastMonths(String today, int n) {
  var y = int.parse(today.substring(0, 4));
  var m = int.parse(today.substring(5, 7));
  final out = <String>[];
  for (var i = 0; i < n; i++) {
    out.add('$y-${m.toString().padLeft(2, '0')}');
    m--;
    if (m == 0) {
      m = 12;
      y--;
    }
  }
  return out.reversed.toList();
}

class StatsScreen extends ConsumerWidget {
  const StatsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final today = ref.watch(todayProvider);
    final pages = ref.watch(pagesByDateProvider).value ?? const <String, int>{};
    final finished = ref.watch(shelfProvider(ReadingStatus.finished)).value ?? const [];
    final streak = computeStreak(pages, today: today);
    final weekStart = addDays(today, -(parseDay(today).weekday - 1));
    final monthStart = '${today.substring(0, 7)}-01';
    final week = pagesBetween(pages, weekStart, today);
    final month = pagesBetween(pages, monthStart, today);
    final total = pages.values.fold(0, (a, b) => a + b);
    final daysRead = pages.values.where((p) => p > 0).length;

    final months = lastMonths(today, 6);
    final perMonth = {for (final m in months) m: 0};
    for (final e in finished) {
      // Synced dates are not validated by the server: skip malformed ones.
      final day = e.entry.finishedOn == null ? null : tryParseDay(e.entry.finishedOn!);
      final key = day == null ? null : dayString(day).substring(0, 7);
      if (key != null && perMonth.containsKey(key)) perMonth[key] = perMonth[key]! + 1;
    }
    String monthName(String key) => monthsShortPt[int.parse(key.substring(5)) - 1];

    return Scaffold(
      appBar: AppBar(title: const Text('Estatísticas'), actions: const [SyncIndicator()]),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 32),
        children: [
          GridView.count(
            crossAxisCount: 2,
            shrinkWrap: true,
            physics: const NeverScrollableScrollPhysics(),
            mainAxisSpacing: 12,
            crossAxisSpacing: 12,
            childAspectRatio: 1.55,
            children: [
              _StatTile(
                icon: Icons.local_fire_department_rounded,
                iconColor: streak.alive ? SorvilColors.flame : null,
                value: '${streak.current}',
                label: streak.current == 1 ? 'dia seguido' : 'dias seguidos',
              ),
              _StatTile(
                icon: Icons.military_tech_outlined,
                value: '${streak.longest}',
                label: 'maior sequência',
              ),
              _StatTile(icon: Icons.view_week_outlined, value: '$week', label: 'páginas nesta semana'),
              _StatTile(icon: Icons.calendar_month_outlined, value: '$month', label: 'páginas neste mês'),
              _StatTile(icon: Icons.layers_outlined, value: '$total', label: 'páginas no total'),
              _StatTile(icon: Icons.emoji_events_outlined, value: '${finished.length}', label: 'livros lidos'),
            ],
          ),
          const SizedBox(height: 24),
          const SectionHeader('Livros concluídos por mês'),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: SimpleBars(
                data: [
                  for (final m in months)
                    BarDatum(
                      monthName(m),
                      perMonth[m]!,
                      '${monthName(m)}/${m.substring(0, 4)}: ${perMonth[m]} '
                      '${perMonth[m] == 1 ? 'livro concluído' : 'livros concluídos'}',
                    ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 16),
          Text(
            daysRead == 0
                ? 'Registre sua primeira leitura para ver as estatísticas.'
                : 'Você leu em $daysRead ${daysRead == 1 ? 'dia' : 'dias'}, '
                      'média de ${(total / daysRead).round()} páginas por dia de leitura.',
            style: Theme.of(context).textTheme.bodyMedium?.copyWith(
              color: Theme.of(context).colorScheme.onSurfaceVariant,
            ),
          ),
        ],
      ),
    );
  }
}

class _StatTile extends StatelessWidget {
  const _StatTile({required this.icon, required this.value, required this.label, this.iconColor});

  final IconData icon;
  final String value;
  final String label;
  final Color? iconColor;

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            Icon(icon, color: iconColor ?? t.colorScheme.primary),
            Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(value, style: t.textTheme.headlineSmall?.copyWith(height: 1.1)),
                Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: t.textTheme.bodySmall?.copyWith(color: t.colorScheme.onSurfaceVariant),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
