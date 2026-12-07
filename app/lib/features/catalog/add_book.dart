import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../app/router.dart';
import '../../core/isbn.dart';
import '../../data/isbn_lookup.dart';
import '../../ui/widgets.dart';
import '../import/import_ebook.dart';

/// FAB sheet: scan, type an ISBN, import an e-book file or fill the form by hand.
Future<void> showAddBookSheet(BuildContext context, WidgetRef ref) async {
  final choice = await showModalBottomSheet<String>(
    context: context,
    useSafeArea: true,
    builder: (sheet) => Padding(
      padding: const EdgeInsets.only(bottom: 16),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
            child: Text('Adicionar livro', style: Theme.of(sheet).textTheme.headlineSmall),
          ),
          ListTile(
            leading: const Icon(Icons.qr_code_scanner),
            title: const Text('Escanear ISBN'),
            subtitle: const Text('Código de barras no verso do livro'),
            onTap: () => Navigator.pop(sheet, 'scan'),
          ),
          ListTile(
            leading: const Icon(Icons.dialpad),
            title: const Text('Digitar ISBN'),
            subtitle: const Text('10 ou 13 dígitos'),
            onTap: () => Navigator.pop(sheet, 'type'),
          ),
          ListTile(
            key: const Key('add-import-ebook'),
            leading: const Icon(Icons.upload_file),
            title: const Text('Importar arquivo EPUB/MOBI'),
            subtitle: const Text('O livro entra no catálogo e abre no leitor'),
            onTap: () => Navigator.pop(sheet, 'import'),
          ),
          ListTile(
            leading: const Icon(Icons.edit_note),
            title: const Text('Cadastrar manualmente'),
            subtitle: const Text('Para livros sem ISBN'),
            onTap: () => Navigator.pop(sheet, 'manual'),
          ),
        ],
      ),
    ),
  );
  if (!context.mounted || choice == null) return;
  switch (choice) {
    case 'scan':
      final code = await context.push<String>(Routes.scanner);
      if (code != null && context.mounted) await addByIsbn(context, ref, code);
    case 'type':
      final typed = await _askIsbn(context);
      if (typed != null && context.mounted) await addByIsbn(context, ref, typed);
    case 'import':
      await importEbookFlow(context, ref);
    case 'manual':
      await context.push(Routes.newBook);
  }
}

Future<String?> _askIsbn(BuildContext context) => showDialog<String>(
  context: context,
  builder: (dialog) => const _IsbnDialog(),
);

class _IsbnDialog extends StatefulWidget {
  const _IsbnDialog();

  @override
  State<_IsbnDialog> createState() => _IsbnDialogState();
}

class _IsbnDialogState extends State<_IsbnDialog> {
  final _c = TextEditingController();
  String? _error;

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  void _ok() {
    if (normalizeIsbn(_c.text) == null) {
      setState(() => _error = 'ISBN inválido. Confira os dígitos.');
      return;
    }
    Navigator.pop(context, _c.text);
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: const Text('Digitar ISBN'),
    content: TextField(
      controller: _c,
      autofocus: true,
      keyboardType: TextInputType.text,
      inputFormatters: [FilteringTextInputFormatter.allow(RegExp(r'[0-9xX\- ]'))],
      decoration: InputDecoration(hintText: '978-85-359-0277-1', errorText: _error),
      onSubmitted: (_) => _ok(),
    ),
    actions: [
      TextButton(onPressed: () => Navigator.pop(context), child: const Text('Cancelar')),
      FilledButton(onPressed: _ok, child: const Text('Buscar')),
    ],
  );
}

/// Local catalog → server lookup → manual form prefilled with the ISBN.
Future<void> addByIsbn(BuildContext context, WidgetRef ref, String raw) async {
  final navigator = Navigator.of(context, rootNavigator: true);
  showDialog<void>(
    context: context,
    barrierDismissible: false,
    builder: (_) => const PopScope(
      canPop: false,
      child: AlertDialog(
        content: Row(
          children: [
            SizedBox.square(dimension: 24, child: CircularProgressIndicator(strokeWidth: 2.5)),
            SizedBox(width: 20),
            Expanded(child: Text('Buscando o livro…')),
          ],
        ),
      ),
    ),
  );
  IsbnResult result;
  try {
    result = await ref.read(isbnLookupProvider).resolve(raw);
  } finally {
    navigator.pop();
  }
  if (!context.mounted) return;
  switch (result) {
    case IsbnInvalid():
      showSnack(context, 'ISBN inválido. Confira os dígitos.');
    case IsbnFound(:final bookId, :final fromServer):
      if (fromServer) showSnack(context, 'Livro encontrado e adicionado ao catálogo.');
      await context.push(Routes.book(bookId));
    case IsbnNotFound(:final isbn13, :final offline):
      showSnack(
        context,
        offline
            ? 'Sem conexão com o servidor: cadastre o livro manualmente.'
            : 'Não encontrei esse ISBN. Preencha os dados do livro.',
      );
      await context.push('${Routes.newBook}?isbn=$isbn13');
  }
}
