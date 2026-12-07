import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/api/apis.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/isbn_lookup.dart';

import '../support/device.dart';
import '../support/fake_sync_server.dart';

const userA = '01890a5d-ac96-774b-bcce-b302099a8057';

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
  late IsbnLookup lookup;

  setUp(() {
    d = Device(userId: userA, api: FakeSyncApi(FakeSyncServer(), userA));
    catalog = FakeCatalog();
    lookup = IsbnLookup(d.books, catalog);
  });
  tearDown(() => d.close());

  test('ISBN flow: local catalog, then server (stored clean), then manual', () async {
    expect(await lookup.resolve('abc'), isA<IsbnInvalid>());

    // Local hit: no network call.
    final localId = await d.books.createBook(
      createdBy: userA,
      draft: const BookDraft(title: 'Local', isbn13: '9780306406157'),
    );
    final local = await lookup.resolve('0-306-40615-2');
    expect(local, isA<IsbnFound>());
    expect((local as IsbnFound).bookId, localId);
    expect(catalog.calls, 0);

    // Server hit: inserted locally as NOT dirty (the server already has it).
    const isbn = '9780804429573';
    catalog.books[isbn] = {
      'id': bookIdForIsbn(isbn),
      'modified_at': 1234,
      'deleted': false,
      'isbn13': isbn,
      'isbn10': '080442957X',
      'title': 'Do servidor',
      'subtitle': null,
      'authors': ['Fulana'],
      'publisher': null,
      'published_year': 1999,
      'page_count': 321,
      'language': 'pt',
      'cover_url': null,
      'description': null,
      'created_by': userA,
    };
    final remote = await lookup.resolve('080442957x');
    expect(remote, isA<IsbnFound>());
    expect((remote as IsbnFound).fromServer, isTrue);
    final stored = (await d.book(bookIdForIsbn(isbn)))!;
    expect(stored.dirty, isFalse);
    expect(stored.pageCount, 321);

    // Not found (404 -> null) and offline both lead to the manual form.
    final missing = await lookup.resolve('9791234567896');
    expect(missing, isA<IsbnNotFound>());
    expect((missing as IsbnNotFound).offline, isFalse);
    expect(missing.isbn13, '9791234567896');
    catalog.offline = true;
    final offline = await lookup.resolve('9790000000001');
    expect(offline, isA<IsbnNotFound>());
    expect((offline as IsbnNotFound).offline, isTrue);
  });
}
