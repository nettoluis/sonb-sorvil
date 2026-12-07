// Local mirror of the synced tables (docs/api.md) plus local-only columns:
// `dirty` (has unpushed changes) and `sync_error` (reason the server rejected it).
// No foreign keys: a session may arrive before its book during paginated pulls.
import 'package:drift/drift.dart';

mixin SyncColumns on Table {
  TextColumn get id => text()();
  IntColumn get modifiedAt => integer()();
  BoolColumn get deleted => boolean().withDefault(const Constant(false))();
  BoolColumn get dirty => boolean().withDefault(const Constant(false))();
  TextColumn get syncError => text().nullable()();

  @override
  Set<Column<Object>> get primaryKey => {id};
}

@DataClassName('BookRow')
@TableIndex(name: 'idx_books_isbn13', columns: {#isbn13})
class Books extends Table with SyncColumns {
  TextColumn get isbn13 => text().nullable()();
  TextColumn get isbn10 => text().nullable()();
  TextColumn get title => text()();
  TextColumn get subtitle => text().nullable()();

  /// JSON array of strings.
  TextColumn get authors => text().withDefault(const Constant('[]'))();
  TextColumn get publisher => text().nullable()();
  IntColumn get publishedYear => integer().nullable()();
  IntColumn get pageCount => integer().nullable()();
  TextColumn get language => text().nullable()();
  TextColumn get coverUrl => text().nullable()();
  TextColumn get description => text().nullable()();
  TextColumn get createdBy => text()();
}

@DataClassName('UserBookRow')
@TableIndex(name: 'idx_user_books_status', columns: {#status})
@TableIndex(name: 'idx_user_books_book', columns: {#bookId})
class UserBooks extends Table with SyncColumns {
  TextColumn get bookId => text()();

  /// want_to_read | reading | finished | abandoned
  TextColumn get status => text()();
  IntColumn get currentPage => integer().withDefault(const Constant(0))();
  TextColumn get startedOn => text().nullable()();
  TextColumn get finishedOn => text().nullable()();
  IntColumn get rating => integer().nullable()();
  TextColumn get notes => text().nullable()();
  TextColumn get ebookHash => text().nullable()();
  TextColumn get readerLocator => text().nullable()();
  RealColumn get readerProgress => real().nullable()();
}

@DataClassName('SessionRow')
@TableIndex(name: 'idx_sessions_book_date', columns: {#bookId, #date})
@TableIndex(name: 'idx_sessions_date', columns: {#date})
class ReadingSessions extends Table with SyncColumns {
  TextColumn get bookId => text()();

  /// Local calendar date `yyyy-MM-dd`.
  TextColumn get date => text()();
  IntColumn get pages => integer()();
  IntColumn get startPage => integer().nullable()();
  IntColumn get endPage => integer().nullable()();
  IntColumn get durationSec => integer().nullable()();

  /// manual | reader
  TextColumn get source => text()();
  IntColumn get createdAt => integer()();
}

/// One row per user; `id` = user id.
@DataClassName('SettingsRow')
class UserSettings extends Table with SyncColumns {
  IntColumn get dailyGoalPages => integer().withDefault(const Constant(20))();
}

/// Single row (id = 0): pull cursor and HLC state.
@DataClassName('SyncStateRow')
class SyncState extends Table {
  IntColumn get id => integer()();
  IntColumn get cursor => integer().withDefault(const Constant(0))();
  IntColumn get maxSeenRemote => integer().withDefault(const Constant(0))();
  IntColumn get lastIssued => integer().withDefault(const Constant(0))();

  /// Epoch ms of the last successful sync.
  IntColumn get lastSyncAt => integer().nullable()();

  /// User whose data this database holds (guards against mixing accounts).
  TextColumn get ownerUserId => text().nullable()();

  @override
  Set<Column<Object>> get primaryKey => {id};
}
