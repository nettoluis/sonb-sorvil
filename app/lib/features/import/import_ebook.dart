/// E-book import: pick a file, store it by content hash, find (or create) its
/// catalog book from the file's metadata and link it to the user's shelf entry.
library;

import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/providers.dart';
import '../../app/router.dart';
import '../../core/dates.dart';
import '../../core/isbn.dart';
import '../../data/books_repository.dart';
import '../../data/isbn_lookup.dart';
import '../../data/shelf_repository.dart';
import '../../ui/widgets.dart';
import '../reader/ebook_engine.dart';
import '../reader/reader_providers.dart';
import 'ebook_store.dart';

/// ISBN-13 from a raw metadata identifier (`urn:isbn:…`, `isbn:…`, bare ISBN-10
/// or 13 with separators); null for anything else (uuid, URLs, ASINs).
String? isbnFromIdentifier(String raw) {
  var s = raw.trim().toLowerCase();
  if (s.isEmpty || s.contains('uuid')) return null;
  s = s.replaceFirst(RegExp(r'^(urn:)?isbn[:\s]*'), '');
  if (!RegExp(r'^[\d\s-]+x?$').hasMatch(s)) return null;
  return normalizeIsbn(s);
}

String? _cleanDescription(String? html) {
  if (html == null) return null;
  final text = html
      .replaceAll(RegExp(r'<[^>]*>'), ' ')
      .replaceAll('&nbsp;', ' ')
      .replaceAll('&amp;', '&')
      .replaceAll('&lt;', '<')
      .replaceAll('&gt;', '>')
      .replaceAll('&quot;', '"')
      .replaceAll('&#39;', "'")
      .replaceAll(RegExp(r'\s+'), ' ')
      .trim();
  return text.isEmpty ? null : text;
}

class ImportResult {
  const ImportResult({
    required this.bookId,
    required this.hash,
    required this.path,
    required this.createdBook,
  });

  final String bookId;
  final String hash;
  final String path;

  /// The catalog had no matching book: one was created from the file metadata.
  final bool createdBook;
}

class EbookImporter {
  EbookImporter({
    required this.engine,
    required this.store,
    required this.books,
    required this.shelf,
    required this.lookup,
    required this.userId,
    required this.today,
  });

  final EbookEngine engine;
  final EbookStore store;
  final BooksRepository books;
  final ShelfRepository shelf;
  final IsbnLookup lookup;
  final String userId;
  final String today;

  /// Imports [sourcePath] (display name [fileName]). With [forBookId] the file
  /// is linked to that book; otherwise the book is found by file hash, then by
  /// ISBN (local catalog, then server when online), else created from the
  /// metadata. Throws [EbookException] (pt-BR message in `.message`).
  Future<ImportResult> importFile(String sourcePath, {String? fileName, String? forBookId}) async {
    final ext = EbookStore.acceptedExtension(fileName ?? sourcePath);
    if (ext == null) throw const EbookException('bad_extension');
    final hash = await engine.contentHash(sourcePath);
    final stored = await store.put(sourcePath, hash, ext);
    final EbookDocument doc;
    try {
      doc = await engine.open(stored.path);
    } catch (_) {
      if (!stored.existed) await store.delete(stored.path); // don't keep unreadable files
      rethrow;
    }
    try {
      var created = false;
      var bookId = forBookId ?? await shelf.bookIdForEbookHash(hash);
      if (bookId == null) {
        final match = await _matchCatalog(doc.info);
        if (match != null) {
          bookId = match;
        } else {
          bookId = await _createBook(doc.info, fileName ?? sourcePath);
          created = true;
        }
      }
      await shelf.linkEbook(userId: userId, bookId: bookId, hash: hash, today: today);
      return ImportResult(bookId: bookId, hash: hash, path: stored.path, createdBook: created);
    } finally {
      doc.dispose();
    }
  }

  List<String> _isbns(EbookInfo info) => {for (final id in info.identifiers) ?isbnFromIdentifier(id)}.toList();

  Future<String?> _matchCatalog(EbookInfo info) async {
    final isbns = _isbns(info);
    for (final isbn in isbns) {
      final local = await books.findByIsbn13(isbn);
      if (local != null) return local.id;
    }
    // Server lookup (offline => IsbnNotFound): first ISBN only, one request.
    if (isbns.isNotEmpty) {
      final r = await lookup.resolve(isbns.first);
      if (r is IsbnFound) return r.bookId;
    }
    return null;
  }

  Future<String> _createBook(EbookInfo info, String fileName) {
    final isbn = _isbns(info).firstOrNull;
    var title = info.title.trim();
    if (title.isEmpty) {
      final base = fileName.split(RegExp(r'[\\/]')).last;
      final dot = base.lastIndexOf('.');
      title = dot > 0 ? base.substring(0, dot) : base;
    }
    return books.createBook(
      createdBy: userId,
      draft: BookDraft(
        title: title,
        authors: info.authors,
        isbn13: isbn,
        isbn10: isbn == null ? null : isbn13To10(isbn),
        publisher: info.publisher,
        language: info.language,
        description: _cleanDescription(info.description),
      ),
    );
  }
}

/// UI flow: file picker → progress dialog → import → open the reader.
/// [forBookId]: import from that book's page (links the file to it);
/// [replace]: the reader replaces the current route (import from the reader).
Future<void> importEbookFlow(
  BuildContext context,
  WidgetRef ref, {
  String? forBookId,
  bool replace = false,
}) async {
  final user = ref.read(currentUserProvider);
  if (user == null) return;
  PlatformFile? picked;
  try {
    // FileType.any + our own extension check: Android has no MIME type for
    // .mobi / .azw3, so custom filters hide those files.
    picked = await FilePicker.pickFile(type: FileType.any, dialogTitle: 'Escolha um e-book (EPUB, MOBI, AZW3)');
  } catch (e) {
    if (context.mounted) showSnack(context, 'Não foi possível abrir o seletor de arquivos.');
    return;
  }
  if (picked == null || !context.mounted) return;
  if (EbookStore.acceptedExtension(picked.name) == null) {
    showSnack(context, ebookErrorMessage('bad_extension'));
    return;
  }

  final store = ref.read(ebookStoreProvider);
  final importer = EbookImporter(
    engine: ref.read(ebookEngineProvider),
    store: store,
    books: ref.read(booksRepositoryProvider),
    shelf: ref.read(shelfRepositoryProvider),
    lookup: ref.read(isbnLookupProvider),
    userId: user.id,
    today: localDateString(ref.read(clockProvider).now()), // not a possibly stale todayProvider
  );
  final navigator = Navigator.of(context, rootNavigator: true);
  unawaited(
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
              Expanded(child: Text('Importando o e-book…')),
            ],
          ),
        ),
      ),
    ),
  );
  ImportResult? result;
  String? error;
  String? spooled;
  try {
    var source = picked.path;
    if (source == null) {
      spooled = (await store.spool(picked.readAsByteStream())).path;
      source = spooled;
    }
    result = await importer.importFile(source, fileName: picked.name, forBookId: forBookId);
  } on EbookException catch (e) {
    error = e.message;
  } catch (e) {
    debugPrint('import: $e');
    error = 'Não foi possível importar o arquivo.';
  } finally {
    navigator.pop();
    if (spooled != null) unawaited(store.delete(spooled));
    unawaited(FilePicker.clearTemporaryFiles().catchError((Object _) {}));
  }
  if (!context.mounted) return;
  if (result == null) {
    showSnack(context, error ?? 'Não foi possível importar o arquivo.');
    return;
  }
  ref.invalidate(ebookFileProvider(result.hash));
  showSnack(context, result.createdBook ? 'E-book importado e livro criado no catálogo.' : 'E-book importado.');
  final route = Routes.reader(result.bookId);
  if (replace) {
    context.pushReplacement(route);
  } else {
    await context.push(route);
  }
}
