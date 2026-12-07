/// Wire models for docs/api.md. Hand-written JSON (no codegen). Pure Dart.
library;

typedef JsonMap = Map<String, dynamic>;

/// Contract table names, in push order (books first: the rest depends on them).
abstract final class SyncTableName {
  static const books = 'books';
  static const userBooks = 'user_books';
  static const readingSessions = 'reading_sessions';
  static const userSettings = 'user_settings';
  static const all = [books, userBooks, readingSessions, userSettings];
}

int jsonInt(Object? v, [int fallback = 0]) => switch (v) {
  int i => i,
  num n => n.toInt(),
  String s => int.tryParse(s) ?? fallback,
  _ => fallback,
};

int? jsonIntOrNull(Object? v) => switch (v) {
  int i => i,
  num n => n.toInt(),
  _ => null,
};

double? jsonDoubleOrNull(Object? v) => v is num ? v.toDouble() : null;

class ApiUser {
  const ApiUser({required this.id, required this.email, required this.displayName});

  factory ApiUser.fromJson(JsonMap j) => ApiUser(
    id: j['id'] as String,
    email: (j['email'] as String?) ?? '',
    displayName: (j['display_name'] as String?) ?? '',
  );

  final String id;
  final String email;
  final String displayName;

  JsonMap toJson() => {'id': id, 'email': email, 'display_name': displayName};
}

class AuthResponse {
  const AuthResponse({
    required this.user,
    required this.accessToken,
    required this.refreshToken,
    required this.expiresIn,
  });

  factory AuthResponse.fromJson(JsonMap j) => AuthResponse(
    user: ApiUser.fromJson(j['user'] as JsonMap),
    accessToken: j['access_token'] as String,
    refreshToken: j['refresh_token'] as String,
    expiresIn: jsonInt(j['expires_in'], 900),
  );

  final ApiUser user;
  final String accessToken;
  final String refreshToken;
  final int expiresIn;
}

/// `{books:[], user_books:[], reading_sessions:[], user_settings:[]}`.
class SyncChanges {
  SyncChanges([Map<String, List<JsonMap>>? tables])
    : tables = {for (final t in SyncTableName.all) t: tables?[t] ?? <JsonMap>[]};

  factory SyncChanges.fromJson(JsonMap? j) => SyncChanges({
    for (final t in SyncTableName.all)
      t: [for (final r in (j?[t] as List?) ?? const []) (r as Map).cast<String, dynamic>()],
  });

  final Map<String, List<JsonMap>> tables;

  List<JsonMap> operator [](String table) => tables[table]!;
  int get length => tables.values.fold(0, (n, l) => n + l.length);
  bool get isEmpty => length == 0;

  JsonMap toJson() => {for (final t in SyncTableName.all) t: tables[t]};
}

class SyncRequest {
  SyncRequest({required this.cursor, SyncChanges? changes}) : changes = changes ?? SyncChanges();

  final int cursor;
  final SyncChanges changes;

  JsonMap toJson() => {'cursor': cursor, 'changes': changes.toJson()};
}

class SyncConflict {
  const SyncConflict({
    required this.table,
    required this.id,
    required this.reason,
    this.canonicalId,
    this.serverRow,
  });

  factory SyncConflict.fromJson(JsonMap j) => SyncConflict(
    table: j['table'] as String,
    id: j['id'] as String,
    reason: (j['reason'] as String?) ?? 'unknown',
    canonicalId: j['canonical_id'] as String?,
    serverRow: (j['server_row'] as Map?)?.cast<String, dynamic>(),
  );

  final String table;
  final String id;
  final String reason;
  final String? canonicalId;
  final JsonMap? serverRow;

  JsonMap toJson() => {
    'table': table,
    'id': id,
    'reason': reason,
    if (canonicalId != null) 'canonical_id': canonicalId,
    if (serverRow != null) 'server_row': serverRow,
  };
}

class SyncResponse {
  const SyncResponse({
    required this.cursor,
    required this.hasMore,
    required this.serverTime,
    required this.changes,
    required this.conflicts,
  });

  factory SyncResponse.fromJson(JsonMap j) => SyncResponse(
    cursor: jsonInt(j['cursor']),
    hasMore: j['has_more'] == true,
    serverTime: jsonInt(j['server_time']),
    changes: SyncChanges.fromJson((j['changes'] as Map?)?.cast<String, dynamic>()),
    conflicts: [
      for (final c in (j['conflicts'] as List?) ?? const [])
        SyncConflict.fromJson((c as Map).cast<String, dynamic>()),
    ],
  );

  final int cursor;
  final bool hasMore;
  final int serverTime;
  final SyncChanges changes;
  final List<SyncConflict> conflicts;

  JsonMap toJson() => {
    'cursor': cursor,
    'has_more': hasMore,
    'server_time': serverTime,
    'changes': changes.toJson(),
    'conflicts': [for (final c in conflicts) c.toJson()],
  };
}

enum ApiErrorKind {
  network,
  refused,

  /// "No route to host" (EHOSTUNREACH): wrong IP, or a firewall rejecting the port.
  unreachable,
  timeout,
  badUrl,
  notSorvil,
  server,
  unauthorized,
  cancelled,
}

/// Every failure from the API layer is turned into this; `code` is the server's
/// snake_case error code when there is one.
class ApiException implements Exception {
  const ApiException(this.kind, {this.status, this.code, this.message});

  final ApiErrorKind kind;
  final int? status;
  final String? code;
  final String? message;

  bool get isOffline =>
      kind == ApiErrorKind.network ||
      kind == ApiErrorKind.timeout ||
      kind == ApiErrorKind.refused ||
      kind == ApiErrorKind.unreachable;

  @override
  String toString() => 'ApiException($kind, status: $status, code: $code, message: $message)';
}
