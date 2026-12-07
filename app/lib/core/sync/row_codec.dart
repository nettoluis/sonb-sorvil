// Converts between drift rows and the contract's JSON rows (docs/api.md field names).
import 'dart:convert';

import 'package:drift/drift.dart';

import '../api/models.dart';
import '../db/database.dart';

List<String> decodeAuthors(String raw) {
  try {
    final v = jsonDecode(raw);
    if (v is List) return [for (final a in v) a.toString()];
  } catch (_) {}
  return const [];
}

String encodeAuthors(Iterable<String> authors) => jsonEncode(authors.toList());

List<String> _authorsFromJson(Object? v) => switch (v) {
  List l => [for (final a in l) a.toString()],
  String s when s.isNotEmpty => [s],
  _ => const [],
};

JsonMap _common(String id, int modifiedAt, bool deleted) => {
  'id': id,
  'modified_at': modifiedAt,
  'deleted': deleted,
};

// ---------------------------------------------------------------- books

JsonMap bookToJson(BookRow r) => {
  ..._common(r.id, r.modifiedAt, r.deleted),
  'isbn13': r.isbn13,
  'isbn10': r.isbn10,
  'title': r.title,
  'subtitle': r.subtitle,
  'authors': decodeAuthors(r.authors),
  'publisher': r.publisher,
  'published_year': r.publishedYear,
  'page_count': r.pageCount,
  'language': r.language,
  'cover_url': r.coverUrl,
  'description': r.description,
  'created_by': r.createdBy,
};

/// A remote row as a full companion, clean (`dirty = false`, no `sync_error`).
BooksCompanion bookFromJson(JsonMap j) => BooksCompanion(
  id: Value(j['id'] as String),
  modifiedAt: Value(jsonInt(j['modified_at'])),
  deleted: Value(j['deleted'] == true),
  isbn13: Value(j['isbn13'] as String?),
  isbn10: Value(j['isbn10'] as String?),
  title: Value((j['title'] as String?) ?? ''),
  subtitle: Value(j['subtitle'] as String?),
  authors: Value(encodeAuthors(_authorsFromJson(j['authors']))),
  publisher: Value(j['publisher'] as String?),
  publishedYear: Value(jsonIntOrNull(j['published_year'])),
  pageCount: Value(jsonIntOrNull(j['page_count'])),
  language: Value(j['language'] as String?),
  coverUrl: Value(j['cover_url'] as String?),
  description: Value(j['description'] as String?),
  createdBy: Value((j['created_by'] as String?) ?? ''),
  dirty: const Value(false),
  syncError: const Value(null),
);

// ---------------------------------------------------------------- user_books

JsonMap userBookToJson(UserBookRow r) => {
  ..._common(r.id, r.modifiedAt, r.deleted),
  'book_id': r.bookId,
  'status': r.status,
  'current_page': r.currentPage,
  'started_on': r.startedOn,
  'finished_on': r.finishedOn,
  'rating': r.rating,
  'notes': r.notes,
  'ebook_hash': r.ebookHash,
  'reader_locator': r.readerLocator,
  'reader_progress': r.readerProgress,
};

UserBooksCompanion userBookFromJson(JsonMap j) => UserBooksCompanion(
  id: Value(j['id'] as String),
  modifiedAt: Value(jsonInt(j['modified_at'])),
  deleted: Value(j['deleted'] == true),
  bookId: Value((j['book_id'] as String?) ?? ''),
  status: Value((j['status'] as String?) ?? 'want_to_read'),
  currentPage: Value(jsonInt(j['current_page'])),
  startedOn: Value(j['started_on'] as String?),
  finishedOn: Value(j['finished_on'] as String?),
  rating: Value(jsonIntOrNull(j['rating'])),
  notes: Value(j['notes'] as String?),
  ebookHash: Value(j['ebook_hash'] as String?),
  readerLocator: Value(j['reader_locator'] as String?),
  readerProgress: Value(jsonDoubleOrNull(j['reader_progress'])),
  dirty: const Value(false),
  syncError: const Value(null),
);

// ---------------------------------------------------------------- reading_sessions

JsonMap sessionToJson(SessionRow r) => {
  ..._common(r.id, r.modifiedAt, r.deleted),
  'book_id': r.bookId,
  'date': r.date,
  'pages': r.pages,
  'start_page': r.startPage,
  'end_page': r.endPage,
  'duration_sec': r.durationSec,
  'source': r.source,
  'created_at': r.createdAt,
};

ReadingSessionsCompanion sessionFromJson(JsonMap j) => ReadingSessionsCompanion(
  id: Value(j['id'] as String),
  modifiedAt: Value(jsonInt(j['modified_at'])),
  deleted: Value(j['deleted'] == true),
  bookId: Value((j['book_id'] as String?) ?? ''),
  date: Value((j['date'] as String?) ?? ''),
  pages: Value(jsonInt(j['pages'])),
  startPage: Value(jsonIntOrNull(j['start_page'])),
  endPage: Value(jsonIntOrNull(j['end_page'])),
  durationSec: Value(jsonIntOrNull(j['duration_sec'])),
  source: Value((j['source'] as String?) ?? 'manual'),
  createdAt: Value(jsonInt(j['created_at'])),
  dirty: const Value(false),
  syncError: const Value(null),
);

// ---------------------------------------------------------------- user_settings

JsonMap settingsToJson(SettingsRow r) => {
  ..._common(r.id, r.modifiedAt, r.deleted),
  'daily_goal_pages': r.dailyGoalPages,
};

UserSettingsCompanion settingsFromJson(JsonMap j) => UserSettingsCompanion(
  id: Value(j['id'] as String),
  modifiedAt: Value(jsonInt(j['modified_at'])),
  deleted: Value(j['deleted'] == true),
  dailyGoalPages: Value(jsonInt(j['daily_goal_pages'], 20)),
  dirty: const Value(false),
  syncError: const Value(null),
);
