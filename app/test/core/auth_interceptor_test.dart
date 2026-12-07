import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/api/client.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/auth/session.dart';

/// Fake server: protected routes accept only the current access token; refresh
/// rotates tokens and revokes the old refresh token (reuse -> 401).
class FakeAuthServer implements HttpClientAdapter {
  String validAccess = 'access-0';
  String validRefresh = 'refresh-0';
  int refreshCalls = 0;
  int protectedCalls = 0;
  bool refreshFails = false;
  final List<String> seenRefreshTokens = [];
  final List<Object?> seenAuthorization = [];

  /// Runs while a refresh is in flight (after the server got it, before it answers).
  Future<void> Function()? duringRefresh;

  /// Same, for protected requests.
  Future<void> Function()? duringProtected;

  ResponseBody _json(int status, Object body) => ResponseBody.fromString(
    jsonEncode(body),
    status,
    headers: {
      Headers.contentTypeHeader: [Headers.jsonContentType],
    },
  );

  @override
  Future<ResponseBody> fetch(RequestOptions options, Stream<Uint8List>? requestStream, Future<void>? cancelFuture) async {
    if (options.path == '/v1/auth/refresh') {
      refreshCalls++;
      final sent = (options.data as Map)['refresh_token'] as String;
      seenRefreshTokens.add(sent);
      await Future<void>.delayed(const Duration(milliseconds: 30));
      await duringRefresh?.call();
      if (refreshFails || sent != validRefresh) {
        return _json(401, {
          'error': {'code': 'invalid_refresh_token', 'message': 'Sessão expirada'},
        });
      }
      final n = refreshCalls;
      validAccess = 'access-$n';
      validRefresh = 'refresh-$n';
      return _json(200, {
        'user': {'id': 'u1', 'email': 'a@b.c', 'display_name': 'Ana'},
        'access_token': validAccess,
        'refresh_token': validRefresh,
        'expires_in': 900,
      });
    }
    protectedCalls++;
    seenAuthorization.add(options.headers['Authorization']);
    await Future<void>.delayed(const Duration(milliseconds: 5));
    await duringProtected?.call();
    if (options.headers['Authorization'] != 'Bearer $validAccess') {
      return _json(401, {
        'error': {'code': 'unauthorized', 'message': 'Token expirado'},
      });
    }
    return _json(200, {'ok': true, 'path': options.path});
  }

  @override
  void close({bool force = false}) {}
}

StoredSession session(String access, String refresh) => StoredSession(
  user: const ApiUser(id: 'u1', email: 'a@b.c', displayName: 'Ana'),
  serverUrl: 'http://sorvil.test',
  accessToken: access,
  refreshToken: refresh,
);

void main() {
  test('refresh_single_flight_on_concurrent_401', () async {
    final server = FakeAuthServer()..validAccess = 'access-new-needed';
    final store = MemoryTokenStore();
    final holder = SessionHolder(store, session('access-0', 'refresh-0'));
    var expired = 0;
    final client = ApiClient(
      baseUrl: 'http://sorvil.test',
      session: holder,
      adapter: server,
      onSessionExpired: () async => expired++,
    );

    // The access token has expired: 6 parallel requests all get 401.
    final responses = await Future.wait([
      for (var i = 0; i < 6; i++) client.dio.get<Map<String, dynamic>>('/v1/me?i=$i'),
    ]);

    expect(responses.every((r) => r.statusCode == 200), isTrue);
    expect(server.refreshCalls, 1, reason: 'one refresh for all concurrent 401s');
    expect(server.seenRefreshTokens, ['refresh-0']);
    expect(holder.current!.accessToken, 'access-1');
    expect(holder.current!.refreshToken, 'refresh-1');
    expect(store.session!.refreshToken, 'refresh-1', reason: 'rotated token persisted');
    expect(expired, 0, reason: 'no spurious logout');

    // A late 401 for a request sent with the old token retries with the new one
    // instead of refreshing again (which would reuse a revoked token).
    final late = await client.dio.get<Map<String, dynamic>>(
      '/v1/me',
      options: Options(headers: {'Authorization': 'Bearer access-0'}),
    );
    expect(late.statusCode, 200);
    expect(server.refreshCalls, 1);
  });

  test('rejected refresh flags the session once and other 401 codes are not refreshed', () async {
    final server = FakeAuthServer()
      ..validAccess = 'other'
      ..refreshFails = true;
    final holder = SessionHolder(MemoryTokenStore(), session('access-0', 'refresh-0'));
    var expired = 0;
    final client = ApiClient(
      baseUrl: 'http://sorvil.test',
      session: holder,
      adapter: server,
      onSessionExpired: () async => expired++,
    );
    final results = await Future.wait([
      for (var i = 0; i < 3; i++)
        client.sync.sync(SyncRequest(cursor: 0)).then<Object>((r) => r, onError: (Object e) => e),
    ]);
    expect(results.every((r) => r is ApiException && r.kind == ApiErrorKind.unauthorized), isTrue);
    expect(server.refreshCalls, 1);
    expect(expired, 1);
    // Not a logout: who and where are kept, flagged for a re-login.
    expect(holder.current!.expired, isTrue);
    expect(holder.current!.user.id, 'u1');

    // Nothing replays the dead refresh token until the user logs in again.
    final again = await client.sync.sync(SyncRequest(cursor: 0)).then<Object>((r) => r, onError: (Object e) => e);
    expect(again, isA<ApiException>().having((e) => e.kind, 'kind', ApiErrorKind.unauthorized));
    expect(server.refreshCalls, 1);
    expect(expired, 1);
  });

  test('logout_during_refresh_does_not_resurrect_session', () async {
    Future<Object> get(ApiClient c) =>
        c.dio.get<Map<String, dynamic>>('/v1/me').then<Object>((r) => r, onError: (Object e) => e);
    final bia = StoredSession(
      user: const ApiUser(id: 'u2', email: 'bia@b.c', displayName: 'Bia'),
      serverUrl: 'http://sorvil.test',
      accessToken: 'bia-access',
      refreshToken: 'bia-refresh',
    );

    // 1. "Sair" while the refresh is in flight: the rotated tokens are dropped.
    var server = FakeAuthServer()..validAccess = 'access-new-needed';
    var store = MemoryTokenStore(session('access-0', 'refresh-0'));
    var holder = SessionHolder(store, store.session);
    var expired = 0;
    var client = ApiClient(
      baseUrl: 'http://sorvil.test',
      session: holder,
      adapter: server,
      onSessionExpired: () async => expired++,
    );
    server.duringRefresh = holder.clear;
    final r1 = await get(client);
    expect(server.refreshCalls, 1);
    expect(holder.current, isNull, reason: 'logged out stays logged out');
    expect(store.session, isNull);
    expect(r1, isA<DioException>().having((e) => e.response?.statusCode, 'status', 401));
    expect(expired, 0);

    // 2. Logout + login as someone else during the refresh: Bia's session is
    // neither overwritten with Ana's tokens nor used to retry Ana's request.
    server = FakeAuthServer()..validAccess = 'access-new-needed';
    store = MemoryTokenStore(session('access-0', 'refresh-0'));
    holder = SessionHolder(store, store.session);
    client = ApiClient(baseUrl: 'http://sorvil.test', session: holder, adapter: server);
    server.duringRefresh = () async {
      await holder.clear();
      await holder.save(bia);
    };
    final r2 = await get(client);
    expect(identical(holder.current, bia), isTrue);
    expect(store.session!.refreshToken, 'bia-refresh');
    expect(server.seenAuthorization, isNot(contains('Bearer bia-access')));
    expect(r2, isA<DioException>());

    // 3. A rejected refresh that lands after a new login does not touch the new session.
    server = FakeAuthServer()
      ..validAccess = 'access-new-needed'
      ..refreshFails = true;
    store = MemoryTokenStore(session('access-0', 'refresh-0'));
    holder = SessionHolder(store, store.session);
    expired = 0;
    client = ApiClient(
      baseUrl: 'http://sorvil.test',
      session: holder,
      adapter: server,
      onSessionExpired: () async => expired++,
    );
    server.duringRefresh = () => holder.save(bia);
    await get(client);
    expect(identical(holder.current, bia), isTrue);
    expect(store.session!.refreshToken, 'bia-refresh');
    expect(expired, 0, reason: 'the expiry belonged to the replaced session');

    // 4. A late 401 for a request sent with Ana's token never retries with Bia's.
    server = FakeAuthServer()..validAccess = 'other';
    store = MemoryTokenStore(session('access-0', 'refresh-0'));
    holder = SessionHolder(store, store.session);
    client = ApiClient(baseUrl: 'http://sorvil.test', session: holder, adapter: server);
    server.duringProtected = () async {
      server.duringProtected = null;
      await holder.save(bia); // switched accounts while the request was on the wire
    };
    await get(client);
    expect(server.refreshCalls, 0);
    expect(identical(holder.current, bia), isTrue);
    expect(server.seenAuthorization, ['Bearer access-0']);
  });

  test('normalizeServerUrl', () {
    expect(normalizeServerUrl(' 192.168.0.10:8080/ '), 'http://192.168.0.10:8080');
    expect(normalizeServerUrl('https://sorvil.casa'), 'https://sorvil.casa');
    expect(normalizeServerUrl(''), isNull);
    expect(normalizeServerUrl('ftp://x'), isNull);
    expect(normalizeServerUrl('http://'), isNull);
  });
}
