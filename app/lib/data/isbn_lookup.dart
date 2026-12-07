import '../core/api/apis.dart';
import '../core/api/models.dart';
import '../core/isbn.dart';
import 'books_repository.dart';

sealed class IsbnResult {
  const IsbnResult();
}

class IsbnInvalid extends IsbnResult {
  const IsbnInvalid();
}

class IsbnFound extends IsbnResult {
  const IsbnFound(this.bookId, {this.fromServer = false});
  final String bookId;
  final bool fromServer;
}

/// Not in the local catalog nor on the server (or offline): open the manual form
/// prefilled with [isbn13].
class IsbnNotFound extends IsbnResult {
  const IsbnNotFound(this.isbn13, {this.offline = false});
  final String isbn13;
  final bool offline;
}

/// ISBN add flow: normalize → local catalog → `GET /v1/isbn/{isbn13}` → manual.
class IsbnLookup {
  IsbnLookup(this.books, this.catalog);

  final BooksRepository books;
  final CatalogApi? catalog;

  Future<IsbnResult> resolve(String raw) async {
    final isbn = normalizeIsbn(raw);
    if (isbn == null) return const IsbnInvalid();
    final local = await books.findByIsbn13(isbn);
    if (local != null) return IsbnFound(local.id);
    final api = catalog;
    if (api == null) return IsbnNotFound(isbn, offline: true);
    try {
      final row = await api.lookupIsbn(isbn);
      if (row == null) return IsbnNotFound(isbn);
      // The server already stored it: keep it clean locally (not pushed back).
      await books.saveRemoteBook(row);
      return IsbnFound(row['id'] as String, fromServer: true);
    } on ApiException catch (e) {
      if (e.code == 'invalid_isbn') return const IsbnInvalid();
      return IsbnNotFound(isbn, offline: true);
    }
  }
}
