// In-memory server implementing the docs/api.md sync semantics as the real server
// does (server/src/sync/push.rs): one global seq, user scoping, LWW (incoming wins
// iff modified_at is greater) before the other validations, pull ordered by seq
// with LIMIT pageSize + 1, and echo of own rows.
import 'dart:convert';

import 'package:sorvil/core/api/apis.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/core/isbn.dart';

class StoredRow {
  StoredRow(this.row, this.seq, this.owner);
  JsonMap row;
  int seq;
  final String? owner; // null for shared books
}

class FakeSyncServer {
  FakeSyncServer({this.pageSize = 500, this.maxRowsPerRequest = 500});

  final int pageSize;
  final int maxRowsPerRequest;
  int serverTime = 1000000;
  int _seq = 0;
  final Map<String, Map<String, StoredRow>> tables = {
    for (final t in SyncTableName.all) t: <String, StoredRow>{},
  };
  final List<JsonMap> requests = [];

  int get seq => _seq;

  JsonMap? row(String table, String id) => tables[table]![id]?.row;

  /// Seeds a row directly (as if another client pushed it).
  void seed(String table, JsonMap row, {String? owner}) {
    tables[table]![row['id'] as String] = StoredRow(_copy(row), ++_seq, owner);
  }

  JsonMap handle(String userId, JsonMap request) {
    request = _copy(request); // wire round trip
    requests.add(request);
    final cursor = request['cursor'] as int;
    final changes = SyncChanges.fromJson(request['changes'] as JsonMap);
    if (changes.length > maxRowsPerRequest) {
      throw StateError('request with ${changes.length} rows > $maxRowsPerRequest');
    }
    serverTime += 10;
    final conflicts = <SyncConflict>[];
    for (final table in SyncTableName.all) {
      for (final incoming in changes[table]) {
        final c = _push(userId, table, incoming);
        if (c != null) conflicts.add(c);
      }
    }
    // Pull.
    final visible = <(String, StoredRow)>[];
    tables.forEach((table, rows) {
      for (final r in rows.values) {
        if (r.seq > cursor && (r.owner == null || r.owner == userId)) visible.add((table, r));
      }
    });
    visible.sort((a, b) => a.$2.seq.compareTo(b.$2.seq));
    final hasMore = visible.length > pageSize;
    final page = visible.take(pageSize).toList();
    final out = SyncChanges();
    for (final (table, r) in page) {
      out[table].add(_copy(r.row));
    }
    return SyncResponse(
      cursor: page.isEmpty ? cursor : page.last.$2.seq,
      hasMore: hasMore,
      serverTime: serverTime,
      changes: out,
      conflicts: conflicts,
    ).toJson().let(_copy);
  }

  /// Mirrors `server/src/sync/push.rs`: ownership of user-scoped rows first,
  /// then LWW (a stale row is silently ignored, never a conflict), then the
  /// remaining validations for rows that would win.
  SyncConflict? _push(String userId, String table, JsonMap incoming) {
    final id = incoming['id'] as String;
    final rows = tables[table]!;
    final stored = rows[id];
    SyncConflict conflict(String reason, {String? canonical}) => SyncConflict(
      table: table,
      id: id,
      reason: reason,
      canonicalId: canonical,
      serverRow: stored == null ? null : _copy(stored.row),
    );

    if (table != SyncTableName.books) {
      // Rows owned by someone else: forbidden, never leaking their server_row.
      if (stored != null && stored.owner != userId) {
        return SyncConflict(table: table, id: id, reason: 'forbidden');
      }
      if (table == SyncTableName.userSettings && id != userId) {
        return SyncConflict(table: table, id: id, reason: 'forbidden');
      }
    }

    final mod = incoming['modified_at'] as int;
    if (stored != null && mod <= (stored.row['modified_at'] as int)) return null; // LWW: stored wins

    if (table == SyncTableName.books) {
      final isbn13 = incoming['isbn13'] as String?;
      final alive = incoming['deleted'] != true;
      if (isbn13 != null && normalizeIsbn(isbn13) != isbn13) return conflict('invalid_isbn');
      // isbn_exists / bad_id only apply to live incoming rows, and only live
      // books hold an ISBN.
      if (isbn13 != null && alive) {
        for (final other in rows.values) {
          if (other.row['id'] != id && other.row['deleted'] != true && other.row['isbn13'] == isbn13) {
            return conflict('isbn_exists', canonical: other.row['id'] as String);
          }
        }
        if (stored == null && id != bookIdForIsbn(isbn13)) return conflict('bad_id');
      }
      if (stored == null && incoming['created_by'] != userId) return conflict('forbidden');
      if (!alive && stored != null && stored.row['created_by'] != userId) {
        return conflict('forbidden');
      }
    } else if (table != SyncTableName.userSettings) {
      // Tombstones count as existing books.
      final bookId = incoming['book_id'] as String?;
      if (bookId == null || !tables[SyncTableName.books]!.containsKey(bookId)) {
        return conflict('missing_book');
      }
    }

    final row = _copy(incoming);
    if (table == SyncTableName.books && stored != null) {
      row['created_by'] = stored.row['created_by'];
    }
    rows[id] = StoredRow(row, ++_seq, table == SyncTableName.books ? null : userId);
    return null;
  }
}

JsonMap _copy(JsonMap m) => (jsonDecode(jsonEncode(m)) as Map).cast<String, dynamic>();

extension _Let<T> on T {
  R let<R>(R Function(T) f) => f(this);
}

/// A [SyncApi] backed by [FakeSyncServer] for one user. [onRequest] runs while the
/// request is "in flight" (before the server processes it).
class FakeSyncApi implements SyncApi {
  FakeSyncApi(this.server, this.userId);

  final FakeSyncServer server;
  final String userId;
  Future<void> Function(SyncRequest request)? onRequest;
  bool offline = false;
  int calls = 0;

  @override
  Future<SyncResponse> sync(SyncRequest request) async {
    calls++;
    if (offline) throw const ApiException(ApiErrorKind.network);
    await onRequest?.call(request);
    final json = server.handle(userId, request.toJson());
    return SyncResponse.fromJson(json);
  }
}
