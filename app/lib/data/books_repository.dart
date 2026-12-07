import 'package:drift/drift.dart';

import '../core/api/models.dart';
import '../core/db/database.dart';
import '../core/hlc.dart';
import '../core/ids.dart';
import '../core/sync/row_codec.dart';
import '../core/text.dart';
import 'local_writer.dart';

/// Editable book metadata (manual form / edit).
class BookDraft {
  const BookDraft({
    required this.title,
    this.subtitle,
    this.authors = const [],
    this.isbn13,
    this.isbn10,
    this.publisher,
    this.publishedYear,
    this.pageCount,
    this.language,
    this.coverUrl,
    this.description,
  });

  final String title;
  final String? subtitle;
  final List<String> authors;
  final String? isbn13;
  final String? isbn10;
  final String? publisher;
  final int? publishedYear;
  final int? pageCount;
  final String? language;
  final String? coverUrl;
  final String? description;

  BooksCompanion toCompanion() => BooksCompanion(
    title: Value(title.trim()),
    subtitle: Value(_blankToNull(subtitle)),
    authors: Value(encodeAuthors(authors.map((a) => a.trim()).where((a) => a.isNotEmpty))),
    isbn13: Value(_blankToNull(isbn13)),
    isbn10: Value(_blankToNull(isbn10)),
    publisher: Value(_blankToNull(publisher)),
    publishedYear: Value(publishedYear),
    pageCount: Value(pageCount),
    language: Value(_blankToNull(language)),
    coverUrl: Value(_blankToNull(coverUrl)),
    description: Value(_blankToNull(description)),
  );
}

String? _blankToNull(String? s) => (s == null || s.trim().isEmpty) ? null : s.trim();

class BooksRepository {
  BooksRepository(this.db, this.writer, this.hlc);

  final AppDatabase db;
  final LocalWriter writer;
  final Hlc hlc;

  Stream<List<BookRow>> watchAll() => (db.select(db.books)
        ..where((t) => t.deleted.equals(false))
        ..orderBy([(t) => OrderingTerm.asc(t.title)]))
      .watch();

  Stream<BookRow?> watchBook(String id) =>
      (db.select(db.books)..where((t) => t.id.equals(id))).watchSingleOrNull();

  Future<BookRow?> getBook(String id) =>
      (db.select(db.books)..where((t) => t.id.equals(id))).getSingleOrNull();

  Future<BookRow?> findByIsbn13(String isbn13) => (db.select(db.books)
        ..where((t) => t.isbn13.equals(isbn13) & t.deleted.equals(false))
        ..limit(1))
      .getSingleOrNull();

  /// Creates a catalog book locally. With an ISBN the id is derived from it (the
  /// same book on every device); otherwise uuid v7.
  Future<String> createBook({required String createdBy, required BookDraft draft}) async {
    final isbn13 = _blankToNull(draft.isbn13);
    final id = isbn13 != null ? bookIdForIsbn(isbn13) : newId();
    await writer.run((tx) async {
      final existing = await getBook(id);
      if (existing != null && !existing.deleted) return; // already in the catalog
      await tx.putBook(
        draft.toCompanion().copyWith(
          id: Value(id),
          createdBy: Value(existing?.createdBy ?? createdBy),
          deleted: const Value(false),
        ),
      );
    });
    return id;
  }

  Future<void> updateBook(String id, BookDraft draft) => writer.run((tx) async {
    final existing = await getBook(id);
    if (existing == null) return;
    await tx.putBook(
      draft.toCompanion().copyWith(id: Value(id), createdBy: Value(existing.createdBy)),
    );
  });

  Future<void> deleteBook(String id) => writer.run((tx) async {
    final existing = await getBook(id);
    if (existing == null) return;
    await tx.putBook(existing.toCompanion(true).copyWith(deleted: const Value(true)));
  });

  /// Stores a book returned by the server (ISBN lookup) as clean: the server
  /// already has it, so it must not be pushed back.
  Future<void> saveRemoteBook(JsonMap json) => db.transaction(() async {
    final mod = jsonInt(json['modified_at']);
    await hlc.observe(mod);
    final local = await getBook(json['id'] as String);
    if (local == null || !local.dirty || mod > local.modifiedAt) {
      await db.into(db.books).insertOnConflictUpdate(bookFromJson(json));
    }
  });

  /// Local catalog search over title, subtitle, authors and ISBN; case and accent
  /// insensitive.
  static List<BookRow> filter(List<BookRow> books, String query) {
    final q = foldForSearch(query.trim());
    if (q.isEmpty) return books;
    final digits = query.replaceAll(RegExp(r'[\s-]'), '');
    return books.where((b) {
      if (b.isbn13 != null && digits.length >= 3 && b.isbn13!.contains(digits)) return true;
      if (b.isbn10 != null && digits.length >= 3 && b.isbn10!.toLowerCase().contains(digits.toLowerCase())) {
        return true;
      }
      final hay = foldForSearch('${b.title} ${b.subtitle ?? ''} ${decodeAuthors(b.authors).join(' ')}');
      return q.split(RegExp(r'\s+')).every(hay.contains);
    }).toList();
  }
}
