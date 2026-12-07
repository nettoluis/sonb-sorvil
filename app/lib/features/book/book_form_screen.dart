import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../app/router.dart';
import '../../core/isbn.dart';
import '../../core/sync/row_codec.dart';
import '../../data/books_repository.dart';
import '../../ui/widgets.dart';

/// Manual catalog entry ([initialIsbn] prefilled after a failed lookup) or edit
/// of an existing book ([bookId]).
class BookFormScreen extends ConsumerStatefulWidget {
  const BookFormScreen({super.key, this.bookId, this.initialIsbn});

  final String? bookId;
  final String? initialIsbn;

  @override
  ConsumerState<BookFormScreen> createState() => _BookFormScreenState();
}

class _BookFormScreenState extends ConsumerState<BookFormScreen> {
  final _form = GlobalKey<FormState>();
  final _title = TextEditingController();
  final _subtitle = TextEditingController();
  final _authors = TextEditingController();
  final _isbn = TextEditingController();
  final _publisher = TextEditingController();
  final _year = TextEditingController();
  final _pages = TextEditingController();
  final _language = TextEditingController(text: 'pt');
  final _cover = TextEditingController();
  final _description = TextEditingController();
  bool _loaded = false;
  bool _isbnLocked = false;
  bool _saving = false;

  bool get _editing => widget.bookId != null;

  @override
  void initState() {
    super.initState();
    _isbn.text = widget.initialIsbn ?? '';
    if (_editing) _load();
  }

  Future<void> _load() async {
    final b = await ref.read(booksRepositoryProvider).getBook(widget.bookId!);
    if (b == null || !mounted) return;
    setState(() {
      _title.text = b.title;
      _subtitle.text = b.subtitle ?? '';
      _authors.text = decodeAuthors(b.authors).join(', ');
      _isbn.text = b.isbn13 ?? '';
      // A book with an ISBN has an id derived from it: the ISBN can't change.
      _isbnLocked = b.isbn13 != null;
      _publisher.text = b.publisher ?? '';
      _year.text = b.publishedYear?.toString() ?? '';
      _pages.text = b.pageCount?.toString() ?? '';
      _language.text = b.language ?? '';
      _cover.text = b.coverUrl ?? '';
      _description.text = b.description ?? '';
      _loaded = true;
    });
  }

  @override
  void dispose() {
    for (final c in [_title, _subtitle, _authors, _isbn, _publisher, _year, _pages, _language, _cover, _description]) {
      c.dispose();
    }
    super.dispose();
  }

  Future<void> _save() async {
    if (!_form.currentState!.validate()) return;
    final user = ref.read(currentUserProvider);
    if (user == null) return;
    setState(() => _saving = true);
    final repo = ref.read(booksRepositoryProvider);
    final isbn13 = _isbn.text.trim().isEmpty ? null : normalizeIsbn(_isbn.text);
    final draft = BookDraft(
      title: _title.text,
      subtitle: _subtitle.text,
      authors: _authors.text.split(RegExp(r'[,;]')),
      isbn13: isbn13,
      isbn10: isbn13 == null ? null : isbn13To10(isbn13),
      publisher: _publisher.text,
      publishedYear: int.tryParse(_year.text.trim()),
      pageCount: int.tryParse(_pages.text.trim()),
      language: _language.text,
      coverUrl: _cover.text,
      description: _description.text,
    );
    try {
      if (_editing) {
        await repo.updateBook(widget.bookId!, draft);
        if (mounted) context.pop();
      } else {
        if (isbn13 != null) {
          final existing = await repo.findByIsbn13(isbn13);
          if (existing != null && mounted) {
            showSnack(context, 'Esse ISBN já está no catálogo.');
            context.pushReplacement(Routes.book(existing.id));
            return;
          }
        }
        final id = await repo.createBook(createdBy: user.id, draft: draft);
        if (mounted) context.pushReplacement(Routes.book(id));
      }
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final digits = [FilteringTextInputFormatter.digitsOnly];
    return Scaffold(
      appBar: AppBar(
        title: Text(_editing ? 'Editar livro' : 'Novo livro'),
        actions: [
          TextButton(onPressed: _saving || (_editing && !_loaded) ? null : _save, child: const Text('Salvar')),
          const SizedBox(width: 8),
        ],
      ),
      body: Form(
        key: _form,
        child: ListView(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 32),
          children: [
            TextFormField(
              controller: _title,
              textCapitalization: TextCapitalization.sentences,
              decoration: const InputDecoration(labelText: 'Título *'),
              validator: (v) => (v ?? '').trim().isEmpty ? 'Informe o título' : null,
            ),
            const SizedBox(height: 12),
            TextFormField(
              controller: _subtitle,
              textCapitalization: TextCapitalization.sentences,
              decoration: const InputDecoration(labelText: 'Subtítulo'),
            ),
            const SizedBox(height: 12),
            TextFormField(
              controller: _authors,
              textCapitalization: TextCapitalization.words,
              decoration: const InputDecoration(labelText: 'Autores', helperText: 'Separe por vírgula'),
            ),
            const SizedBox(height: 12),
            TextFormField(
              controller: _isbn,
              enabled: !_isbnLocked,
              inputFormatters: [FilteringTextInputFormatter.allow(RegExp(r'[0-9xX\- ]'))],
              decoration: const InputDecoration(labelText: 'ISBN', helperText: 'ISBN-10 ou ISBN-13 (opcional)'),
              validator: (v) {
                final s = (v ?? '').trim();
                if (s.isEmpty || _isbnLocked) return null;
                return normalizeIsbn(s) == null ? 'ISBN inválido' : null;
              },
            ),
            const SizedBox(height: 12),
            Row(
              children: [
                Expanded(
                  child: TextFormField(
                    controller: _pages,
                    keyboardType: TextInputType.number,
                    inputFormatters: digits,
                    decoration: const InputDecoration(labelText: 'Páginas'),
                    validator: (v) {
                      final s = (v ?? '').trim();
                      if (s.isEmpty) return null;
                      final n = int.tryParse(s);
                      return (n == null || n <= 0 || n > 100000) ? 'Número inválido' : null;
                    },
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: TextFormField(
                    controller: _year,
                    keyboardType: TextInputType.number,
                    inputFormatters: digits,
                    decoration: const InputDecoration(labelText: 'Ano'),
                    validator: (v) {
                      final s = (v ?? '').trim();
                      if (s.isEmpty) return null;
                      final n = int.tryParse(s);
                      return (n == null || n < 0 || n > 2100) ? 'Ano inválido' : null;
                    },
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            Row(
              children: [
                Expanded(
                  flex: 2,
                  child: TextFormField(
                    controller: _publisher,
                    textCapitalization: TextCapitalization.words,
                    decoration: const InputDecoration(labelText: 'Editora'),
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: TextFormField(controller: _language, decoration: const InputDecoration(labelText: 'Idioma')),
                ),
              ],
            ),
            const SizedBox(height: 12),
            TextFormField(
              controller: _cover,
              keyboardType: TextInputType.url,
              decoration: const InputDecoration(labelText: 'Endereço da capa (URL)'),
            ),
            const SizedBox(height: 12),
            TextFormField(
              controller: _description,
              maxLines: 5,
              minLines: 3,
              textCapitalization: TextCapitalization.sentences,
              decoration: const InputDecoration(labelText: 'Descrição', alignLabelWithHint: true),
            ),
            const SizedBox(height: 24),
            FilledButton(onPressed: _saving || (_editing && !_loaded) ? null : _save, child: const Text('Salvar')),
          ],
        ),
      ),
    );
  }
}
