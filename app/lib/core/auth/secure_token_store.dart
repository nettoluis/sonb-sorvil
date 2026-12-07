import 'package:flutter_secure_storage/flutter_secure_storage.dart';

import 'session.dart';

/// Session (tokens + user + server) in Android's encrypted storage.
class SecureTokenStore implements TokenStore {
  SecureTokenStore([FlutterSecureStorage? storage]) : _storage = storage ?? const FlutterSecureStorage();

  final FlutterSecureStorage _storage;
  static const _sessionKey = 'sorvil.session';
  static const _serverKey = 'sorvil.server_url';

  @override
  Future<StoredSession?> read() async {
    try {
      return StoredSession.decode(await _storage.read(key: _sessionKey));
    } catch (_) {
      return null; // unreadable keystore (e.g. after a backup restore): log in again
    }
  }

  @override
  Future<void> write(StoredSession session) => _storage.write(key: _sessionKey, value: session.encode());

  @override
  Future<void> clear() => _storage.delete(key: _sessionKey);

  @override
  Future<String?> readServerUrl() async {
    try {
      return await _storage.read(key: _serverKey);
    } catch (_) {
      return null;
    }
  }

  @override
  Future<void> writeServerUrl(String url) => _storage.write(key: _serverKey, value: url);
}
