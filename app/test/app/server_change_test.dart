import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:dio/dio.dart';
import 'package:drift/drift.dart' show Value, driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/app/auth_controller.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/core/api/client.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/auth/session.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/local_writer.dart';

/// The PC running sorvil-server, reachable at its new DHCP address.
class LanServer implements HttpClientAdapter {
  LanServer({this.userId = 'u1'});

  String userId;
  String validAccess = 'a1'; // the stored 'a0' has expired: /v1/me needs a refresh
  String validRefresh = 'r0';
  bool rejectRefresh = false;
  bool down = false;
  final hosts = <String>{};
  int refreshCalls = 0;

  ResponseBody _json(int status, Object body) => ResponseBody.fromString(
    jsonEncode(body),
    status,
    headers: {
      Headers.contentTypeHeader: [Headers.jsonContentType],
    },
  );

  JsonMap get _user => {'id': userId, 'email': 'ana@exemplo.com', 'display_name': 'Ana'};

  @override
  Future<ResponseBody> fetch(RequestOptions options, Stream<Uint8List>? requestStream, Future<void>? cancelFuture) async {
    hosts.add(options.uri.host);
    if (down) {
      throw DioException.connectionError(
        requestOptions: options,
        reason: 'No route to host',
        error: const SocketException('Connection failed', osError: OSError('No route to host', 113)),
      );
    }
    switch (options.path) {
      case '/health':
        return _json(200, {'ok': true, 'version': '1.0.0'});
      case '/v1/auth/refresh':
        refreshCalls++;
        if (rejectRefresh || (options.data as Map)['refresh_token'] != validRefresh) {
          return _json(401, {
            'error': {'code': 'invalid_refresh_token', 'message': 'Sessão expirada'},
          });
        }
        validAccess = 'a2';
        validRefresh = 'r2';
        return _json(200, {'user': _user, 'access_token': 'a2', 'refresh_token': 'r2', 'expires_in': 900});
      case '/v1/me':
        if (options.headers['Authorization'] != 'Bearer $validAccess') {
          return _json(401, {
            'error': {'code': 'unauthorized', 'message': 'Token expirado'},
          });
        }
        return _json(200, _user);
    }
    return _json(404, {
      'error': {'code': 'not_found', 'message': 'Não encontrado'},
    });
  }

  @override
  void close({bool force = false}) {}
}

const ana = ApiUser(id: 'u1', email: 'ana@exemplo.com', displayName: 'Ana');
const oldUrl = 'http://192.168.0.10:8080';
const newUrl = 'http://192.168.0.23:8080';

void main() {
  test('change_server_same_user_keeps_data', () async {
    driftRuntimeOptions.dontWarnAboutMultipleDatabases = true;
    final db = AppDatabase(NativeDatabase.memory());
    const session = StoredSession(user: ana, serverUrl: oldUrl, accessToken: 'a0', refreshToken: 'r0');
    final store = MemoryTokenStore(session)..serverUrl = oldUrl;
    var lan = LanServer();
    final c = ProviderContainer(
      overrides: [
        databaseProvider.overrideWithValue(db),
        tokenStoreProvider.overrideWithValue(store),
        bootstrapProvider.overrideWithValue(const Bootstrap(session: session, lastServerUrl: oldUrl)),
        clockProvider.overrideWithValue(FakeClock(DateTime(2026, 12, 6, 20))),
        apiClientProvider.overrideWithValue(null),
        serverProbeProvider.overrideWithValue((url, s) => probeServer(url, s, adapter: lan)),
      ],
    );
    addTearDown(() async {
      c.dispose();
      await db.close();
    });
    await db.updateSyncState(SyncStateCompanion(ownerUserId: Value(ana.id)));
    final hlc = c.read(hlcProvider);
    await BooksRepository(db, LocalWriter(db, hlc), hlc).createBook(
      createdBy: ana.id,
      draft: const BookDraft(title: 'Pendente'),
    );
    final auth = c.read(authControllerProvider.notifier);
    Future<(int, int)> data() async => ((await db.select(db.books).get()).length, await db.watchDirtyCount().first);

    // Same account at the new address (its access token expired: refreshed there).
    final changed = await auth.changeServerAddress('192.168.0.23:8080/');
    expect(changed.result, ServerChange.changed);
    expect(changed.baseUrl, newUrl);
    expect(lan.hosts, {'192.168.0.23'}, reason: 'checked /health and /v1/me at the new address only');
    expect(lan.refreshCalls, 1);
    final s = c.read(authControllerProvider) as LoggedIn;
    expect(s.serverUrl, newUrl);
    expect(s.sessionExpired, isFalse);
    expect(store.session!.serverUrl, newUrl);
    expect(store.session!.refreshToken, 'r2', reason: 'the rotated token is kept (r0 is now revoked)');
    expect(store.serverUrl, newUrl);
    expect(await data(), (1, 1), reason: 'local DB and pending changes kept');
    expect((await db.getSyncState()).ownerUserId, ana.id);

    // Another account answers there: nothing changes (the UI then offers logout + wipe).
    lan = LanServer(userId: 'u9')..validAccess = 'a2';
    final other = await auth.changeServerAddress('192.168.0.50:8080');
    expect(other.result, ServerChange.otherAccount);
    expect((c.read(authControllerProvider) as LoggedIn).serverUrl, newUrl);
    expect(store.session!.serverUrl, newUrl);
    expect(await data(), (1, 1));

    // A server that does not know these tokens: nothing changes, and the real
    // session is not flagged as expired by the probe.
    lan = LanServer()
      ..validAccess = 'x'
      ..rejectRefresh = true;
    final unknown = await auth.changeServerAddress('192.168.0.60:8080');
    expect(unknown.result, ServerChange.notRecognized);
    expect((c.read(authControllerProvider) as LoggedIn).sessionExpired, isFalse);
    expect(store.session!.expired, isFalse);
    expect(store.session!.serverUrl, newUrl);

    // Unreachable address: a clear error, nothing changes.
    lan = LanServer()..down = true;
    await expectLater(
      auth.changeServerAddress('192.168.0.70:8080'),
      throwsA(isA<ApiException>().having((e) => e.kind, 'kind', ApiErrorKind.unreachable)),
    );
    expect(store.session!.serverUrl, newUrl);
    expect(await data(), (1, 1));
  });
}
