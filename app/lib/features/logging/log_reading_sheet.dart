import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../core/dates.dart';
import '../../data/shelf_repository.dart';
import '../../domain/reading_log.dart';
import '../../domain/reading_status.dart';
import '../../ui/book_cover.dart';
import '../../ui/widgets.dart';

final readingShelfProvider = StreamProvider<List<ShelfEntry>>(
  (ref) => ref.watch(shelfRepositoryProvider).watchByStatus(ReadingStatus.reading),
);

/// Opens "Registrar leitura". With [bookId] the book is fixed (book detail);
/// otherwise the user picks among "Lendo".
Future<void> showLogReadingSheet(BuildContext context, {String? bookId}) async {
  final pages = await showModalBottomSheet<int>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (_) => LogReadingSheet(bookId: bookId),
  );
  if (pages != null && context.mounted) {
    showSnack(context, 'Leitura registrada: $pages ${pages == 1 ? 'página' : 'páginas'}.');
  }
}

class LogReadingSheet extends ConsumerStatefulWidget {
  const LogReadingSheet({super.key, this.bookId});
  final String? bookId;

  @override
  ConsumerState<LogReadingSheet> createState() => _LogReadingSheetState();
}

class _LogReadingSheetState extends ConsumerState<LogReadingSheet> {
  final _value = TextEditingController();
  String? _bookId;
  LogMode _mode = LogMode.pages;
  String? _date; // null = today
  String? _error;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    _bookId = widget.bookId;
  }

  @override
  void dispose() {
    _value.dispose();
    super.dispose();
  }

  Future<void> _pickDate(String today) async {
    final now = parseDay(today);
    final picked = await showDatePicker(
      context: context,
      initialDate: _date != null ? parseDay(_date!) : now,
      firstDate: DateTime.utc(2000),
      lastDate: now,
      helpText: 'Data da leitura',
    );
    if (picked != null) setState(() => _date = dayString(DateTime.utc(picked.year, picked.month, picked.day)));
  }

  Future<void> _save(String? bookId) async {
    final user = ref.read(currentUserProvider);
    final value = int.tryParse(_value.text.trim());
    if (user == null || bookId == null) {
      setState(() => _error = 'Escolha um livro.');
      return;
    }
    if (value == null) {
      setState(() => _error = _mode == LogMode.pages ? 'Informe quantas páginas leu.' : 'Informe a página em que parou.');
      return;
    }
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      // Not picked by hand: today per the clock now (the sheet may have been
      // opened before midnight).
      final date = _date ?? localDateString(ref.read(clockProvider).now());
      final s = await ref
          .read(sessionsRepositoryProvider)
          .logReading(userId: user.id, bookId: bookId, mode: _mode, value: value, date: date);
      if (mounted) Navigator.of(context).pop(s.pages);
    } on LogError catch (e) {
      setState(() => _error = e.message);
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    final today = ref.watch(todayProvider);
    final reading = ref.watch(readingShelfProvider).value ?? const [];
    final fixed = widget.bookId != null;
    // With a single book in "Lendo" it is preselected.
    final bookId = _bookId ?? (!fixed && reading.length == 1 ? reading.first.entry.bookId : null);
    final book = bookId == null ? null : ref.watch(bookProvider(bookId)).value;
    final entry = bookId == null ? null : ref.watch(shelfEntryProvider(bookId)).value;
    final current = entry?.currentPage ?? 0;

    return Padding(
      padding: EdgeInsets.fromLTRB(24, 0, 24, 24 + MediaQuery.viewInsetsOf(context).bottom),
      child: SingleChildScrollView(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text('Registrar leitura', style: t.textTheme.headlineSmall),
            const SizedBox(height: 16),
            if (fixed)
              _BookLine(title: book?.title ?? '…', coverUrl: book?.coverUrl)
            else if (reading.isEmpty)
              Text(
                'Nenhum livro em "Lendo". Abra um livro no catálogo e toque em "Começar a ler".',
                style: t.textTheme.bodyMedium,
              )
            else
              DropdownButtonFormField<String>(
                initialValue: bookId,
                isExpanded: true,
                decoration: const InputDecoration(labelText: 'Livro'),
                items: [
                  for (final e in reading)
                    DropdownMenuItem(
                      value: e.entry.bookId,
                      child: Text(e.title, overflow: TextOverflow.ellipsis),
                    ),
                ],
                onChanged: (v) => setState(() => _bookId = v),
              ),
            const SizedBox(height: 16),
            SegmentedButton<LogMode>(
              segments: const [
                ButtonSegment(value: LogMode.pages, label: Text('Li N páginas')),
                ButtonSegment(value: LogMode.untilPage, label: Text('Li até a página')),
              ],
              selected: {_mode},
              onSelectionChanged: (s) => setState(() {
                _mode = s.first;
                _error = null;
              }),
            ),
            const SizedBox(height: 16),
            TextField(
              controller: _value,
              keyboardType: TextInputType.number,
              inputFormatters: [FilteringTextInputFormatter.digitsOnly],
              autofocus: fixed,
              style: t.textTheme.headlineSmall,
              decoration: InputDecoration(
                labelText: _mode == LogMode.pages ? 'Páginas lidas' : 'Parei na página',
                helperText: bookId == null
                    ? null
                    : book?.pageCount != null
                    ? 'Marcador atual: pág. $current de ${book!.pageCount}'
                    : 'Marcador atual: pág. $current',
                errorText: _error,
              ),
              onSubmitted: (_) => _save(bookId),
            ),
            const SizedBox(height: 12),
            ListTile(
              contentPadding: EdgeInsets.zero,
              leading: const Icon(Icons.event_outlined),
              title: Text(_date == null || _date == today ? 'Hoje, ${formatDay(today)}' : formatDay(_date!)),
              subtitle: const Text('Toque para escolher outro dia'),
              onTap: () => _pickDate(today),
            ),
            const SizedBox(height: 16),
            FilledButton.icon(
              onPressed: _saving || bookId == null ? null : () => _save(bookId),
              icon: const Icon(Icons.check),
              label: const Text('Salvar'),
            ),
          ],
        ),
      ),
    );
  }
}

class _BookLine extends StatelessWidget {
  const _BookLine({required this.title, this.coverUrl});
  final String title;
  final String? coverUrl;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      BookCover(title: title, coverUrl: coverUrl, width: 36, radius: 6),
      const SizedBox(width: 12),
      Expanded(child: Text(title, style: Theme.of(context).textTheme.titleMedium)),
    ],
  );
}
