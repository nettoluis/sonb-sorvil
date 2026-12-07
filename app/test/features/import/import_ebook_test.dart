import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/api/apis.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/isbn_lookup.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/features/import/ebook_store.dart';
import 'package:sorvil/features/import/import_ebook.dart';
import 'package:sorvil/features/reader/ebook_engine.dart';

import '../../support/device.dart';
import '../../support/fake_ebook_engine.dart';
import '../../support/fake_sync_server.dart';

const userA = '01890a5d-ac96-774b-bcce-b302099a8057';
final hashA = 'a' * 64;
final hashB = 'b' * 64;

class FakeCatalog implements CatalogApi {
  final Map<String, JsonMap> books = {};
  bool offline = false;
  int calls = 0;

  @override
  Future<JsonMap?> lookupIsbn(String isbn13) async {
    calls++;
    if (offline) throw const ApiException(ApiErrorKind.timeout);
    return books[isbn13];
  }
}

void main() {
  late Device d;
  late FakeCatalog catalog;
  late Directory tmp;
  late EbookStore store;
  late FakeEbookEngine engine;
  late File source;

  EbookImporter importer() => EbookImporter(
    engine: engine,
    store: store,
    books: d.books,
    shelf: d.shelf,
    lookup: IsbnLookup(d.books, catalog),
    userId: userA,
    today: '2026-12-07',
  );

  setUp(() {
    d = Device(userId: userA, api: FakeSyncApi(FakeSyncServer(), userA));
    catalog = FakeCatalog();
    tmp = Directory.systemTemp.createTempSync('sorvil-import-');
    store = EbookStore(baseDir: () async => tmp);
    engine = FakeEbookEngine(hash: hashA);
    source = File('${tmp.path}/Meu Livro.EPUB')..writeAsBytesSync([1, 2, 3, 4]);
  });
  tearDown(() async {
    await d.close();
    tmp.deleteSync(recursive: true);
  });

  test('isbnFromIdentifier', () {
    expect(isbnFromIdentifier('urn:isbn:978-0-306-40615-7'), '9780306406157');
    expect(isbnFromIdentifier('ISBN 0-306-40615-2'), '9780306406157');
    expect(isbnFromIdentifier('080442957x'), '9780804429573');
    expect(isbnFromIdentifier('9780306406157'), '9780306406157');
    expect(isbnFromIdentifier('urn:uuid:9780306406157-0000'), isNull);
    expect(isbnFromIdentifier('http://www.gutenberg.org/1342'), isNull);
    expect(isbnFromIdentifier('9780306406158'), isNull, reason: 'bad check digit');
    expect(isbnFromIdentifier('B00ABCDEFG'), isNull);
  });

  test('import_matches_catalog_by_isbn', () async {
    final existing = await d.books.createBook(
      createdBy: userA,
      draft: const BookDraft(title: 'Livro do catálogo', isbn13: '9780306406157', pageCount: 300),
    );
    engine.document = () =>
        simpleBook(title: 'Título do arquivo', identifiers: ['urn:uuid:1234', 'urn:isbn:0-306-40615-2']);

    final r = await importer().importFile(source.path, fileName: 'Meu Livro.EPUB');

    expect(r.bookId, existing);
    expect(r.createdBook, isFalse);
    expect(catalog.calls, 0, reason: 'local catalog hit: no server lookup');
    expect(await d.allBooks(), hasLength(1), reason: 'no duplicate book');
    final entry = (await d.userBook(userBookId(userA, existing)))!;
    expect(entry.ebookHash, hashA);
    expect(entry.status, ReadingStatus.reading.wire);
    expect(entry.startedOn, '2026-12-07');
    expect(entry.dirty, isTrue);
    // Stored by content hash with the (lower-cased) extension; the engine opened the copy.
    final stored = File('${tmp.path}/ebooks/$hashA.epub');
    expect(stored.existsSync(), isTrue);
    expect(r.path, stored.path);
    expect(engine.opened.single, stored.path);
    expect(engine.last!.disposed, isTrue);
    expect(await store.pathFor(hashA), stored.path);

    // Re-importing the same file finds the book by hash; nothing changes.
    final again = await importer().importFile(source.path, fileName: 'Meu Livro.EPUB');
    expect(again.bookId, existing);
    expect(await d.allBooks(), hasLength(1));
  });

  test('import: server lookup when online, else a book is created from the metadata', () async {
    const isbn = '9780804429573';
    catalog.books[isbn] = {
      'id': bookIdForIsbn(isbn),
      'modified_at': 1234,
      'deleted': false,
      'isbn13': isbn,
      'title': 'Do servidor',
      'authors': ['Fulana'],
      'page_count': 321,
      'created_by': 'someone',
    };
    engine.document = () => simpleBook(identifiers: [isbn]);
    final fromServer = await importer().importFile(source.path, fileName: 'a.epub');
    expect(fromServer.bookId, bookIdForIsbn(isbn));
    expect(fromServer.createdBook, isFalse);
    expect((await d.book(fromServer.bookId))!.dirty, isFalse, reason: 'server copy stored clean');

    // No ISBN at all: created locally (uuid v7) from the metadata.
    engine
      ..hash = hashB
      ..document = () => simpleBook(title: 'Sem ISBN', authors: ['Ana', 'Bia'], identifiers: ['urn:uuid:x']);
    final created = await importer().importFile(source.path, fileName: 'b.mobi');
    expect(created.createdBook, isTrue);
    final book = (await d.book(created.bookId))!;
    expect(book.title, 'Sem ISBN');
    expect(book.authors, '["Ana","Bia"]');
    expect(book.isbn13, isNull);
    expect(book.createdBy, userA);
    expect(book.publisher, 'Editora');
    expect(book.language, 'pt');
    expect(File('${tmp.path}/ebooks/$hashB.mobi').existsSync(), isTrue);

    // Offline with an unknown ISBN: created with the ISBN-derived id.
    catalog.offline = true;
    engine
      ..hash = 'c' * 64
      ..document = () => simpleBook(title: 'Offline', identifiers: ['9791234567896']);
    final offline = await importer().importFile(source.path, fileName: 'c.azw3');
    expect(offline.bookId, bookIdForIsbn('9791234567896'));
    expect(offline.createdBook, isTrue);
  });

  test('import for a book with another file updates ebook_hash and resets the locator', () async {
    final bookId = await d.books.createBook(createdBy: userA, draft: const BookDraft(title: 'Dom Casmurro'));
    engine.document = () => simpleBook();
    await importer().importFile(source.path, fileName: 'x.epub', forBookId: bookId);
    await d.shelf.saveReaderPosition(userId: userA, bookId: bookId, locator: '{"c":3,"b":1,"o":9}', progress: 0.4);

    engine.hash = hashB;
    await importer().importFile(source.path, fileName: 'x.epub', forBookId: bookId);
    final entry = (await d.userBook(userBookId(userA, bookId)))!;
    expect(entry.ebookHash, hashB);
    expect(entry.readerLocator, isNull);
    expect(entry.readerProgress, isNull);
  });

  test('import rejects bad extensions and keeps no copy of unreadable files', () async {
    await expectLater(
      importer().importFile(source.path, fileName: 'livro.pdf'),
      throwsA(isA<EbookException>().having((e) => e.code, 'code', 'bad_extension')),
    );
    engine.openError = 'drm';
    await expectLater(
      importer().importFile(source.path, fileName: 'livro.azw3'),
      throwsA(
        isA<EbookException>().having((e) => e.message, 'message', 'Este livro tem DRM e não pode ser aberto.'),
      ),
    );
    expect(File('${tmp.path}/ebooks/$hashA.azw3').existsSync(), isFalse);
    expect(await d.allBooks(), isEmpty);
    expect(await d.allUserBooks(), isEmpty);
  });
}
