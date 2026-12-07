import 'dart:convert';

import '../api/models.dart';

/// Logged-in session: who, where and the token pair.
class StoredSession {
  const StoredSession({
    required this.user,
    required this.serverUrl,
    required this.accessToken,
    required this.refreshToken,
  });

  factory StoredSession.fromJson(JsonMap j) => StoredSession(
    user: ApiUser.fromJson((j['user'] as Map).cast<String, dynamic>()),
    serverUrl: j['server_url'] as String,
    accessToken: j['access_token'] as String,
    refreshToken: j['refresh_token'] as String,
  );

  final ApiUser user;
  final String serverUrl;
  final String accessToken;
  final String refreshToken;

  StoredSession withTokens(AuthResponse r) => StoredSession(
    user: r.user,
    serverUrl: serverUrl,
    accessToken: r.accessToken,
    refreshToken: r.refreshToken,
  );

  JsonMap toJson() => {
    'user': user.toJson(),
    'server_url': serverUrl,
    'access_token': accessToken,
    'refresh_token': refreshToken,
  };

  String encode() => jsonEncode(toJson());
  static StoredSession? decode(String? raw) {
    if (raw == null || raw.isEmpty) return null;
    try {
      return StoredSession.fromJson((jsonDecode(raw) as Map).cast<String, dynamic>());
    } catch (_) {
      return null;
    }
  }
}

/// Persistence for the session (secure storage in the app, memory in tests).
abstract class TokenStore {
  Future<StoredSession?> read();
  Future<void> write(StoredSession session);
  Future<void> clear();

  /// Last server URL used, kept after logout to prefill the login form.
  Future<String?> readServerUrl();
  Future<void> writeServerUrl(String url);
}

class MemoryTokenStore implements TokenStore {
  MemoryTokenStore([this.session]);
  StoredSession? session;
  String? serverUrl;

  @override
  Future<StoredSession?> read() async => session;
  @override
  Future<void> write(StoredSession s) async => session = s;
  @override
  Future<void> clear() async => session = null;
  @override
  Future<String?> readServerUrl() async => serverUrl;
  @override
  Future<void> writeServerUrl(String url) async => serverUrl = url;
}

/// Synchronous, in-memory view of the current session, written through to a
/// [TokenStore]. Synchronous reads are what make the refresh single-flight safe.
class SessionHolder {
  SessionHolder(this._store, [this._current]);

  final TokenStore _store;
  StoredSession? _current;

  StoredSession? get current => _current;

  Future<void> save(StoredSession s) {
    _current = s;
    return _store.write(s);
  }

  Future<void> clear() {
    _current = null;
    return _store.clear();
  }

  /// Compare-and-set: saves [next] only if [expected] is still the current
  /// session (same object). Async work started for one session (a token
  /// refresh) must never resurrect or overwrite a logout or another login.
  Future<bool> replaceIf(StoredSession expected, StoredSession? next) async {
    if (!identical(_current, expected)) return false;
    await (next == null ? clear() : save(next));
    return true;
  }
}
