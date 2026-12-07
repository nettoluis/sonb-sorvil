import 'package:material_ui/material_ui.dart';

import 'ebook_engine.dart';

/// Table of contents; entries indented by level, the current section highlighted.
class TocDrawer extends StatefulWidget {
  const TocDrawer({
    super.key,
    required this.title,
    required this.toc,
    required this.currentSection,
    required this.onSelected,
  });

  final String title;
  final List<TocItem> toc;
  final int currentSection;
  final ValueChanged<TocItem> onSelected;

  @override
  State<TocDrawer> createState() => _TocDrawerState();
}

class _TocDrawerState extends State<TocDrawer> {
  // The entry covering the current section: the last one starting at or before it.
  late final int current = widget.toc.lastIndexWhere((e) => e.section <= widget.currentSection);
  // Open the drawer scrolled near the current chapter.
  late final ScrollController _scroll = ScrollController(initialScrollOffset: current > 3 ? (current - 3) * 48.0 : 0);

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    final toc = widget.toc;
    return Drawer(
      child: SafeArea(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 16, 20, 8),
              child: Text('Sumário', style: t.textTheme.titleLarge),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 0, 20, 12),
              child: Text(
                widget.title,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: t.textTheme.bodyMedium?.copyWith(color: t.colorScheme.onSurfaceVariant),
              ),
            ),
            const Divider(height: 1),
            Expanded(
              child: toc.isEmpty
                  ? Center(
                      child: Padding(
                        padding: const EdgeInsets.all(24),
                        child: Text('Este livro não tem sumário.', style: t.textTheme.bodyMedium),
                      ),
                    )
                  : ListView.builder(
                      itemCount: toc.length,
                      controller: _scroll,
                      itemBuilder: (context, i) {
                        final e = toc[i];
                        final selected = i == current;
                        return ListTile(
                          dense: e.level > 1,
                          selected: selected,
                          contentPadding: EdgeInsets.only(left: 20.0 + 16.0 * (e.level - 1).clamp(0, 5), right: 16),
                          title: Text(
                            e.title.isEmpty ? 'Sem título' : e.title,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: e.level == 1 ? null : t.textTheme.bodyMedium,
                          ),
                          onTap: () => widget.onSelected(e),
                        );
                      },
                    ),
            ),
          ],
        ),
      ),
    );
  }
}
