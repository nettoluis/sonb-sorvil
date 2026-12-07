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
import 'package:sorvil/app/sync_controller.dart';
import 'package:sorvil/core/api/client.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/auth/session.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/local_writer.dart';

/// Every protected call answers "access token expired"; the refresh either
/// fails on the network or is rejected (revoked family, 30 days...).
class ExpiringServer implements HttpClientAdapter {
  bool offline = false;
  int refreshCalls = 0;
  int protectedCalls = 0;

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
      if (offline) {
        throw DioException.connectionError(
          requestOptions: options,
          reason: 'No route to host',
          error: const SocketException('Connection failed', osError: OSError('No route to host', 113)),
        );
      }
      return _json(401, {
        'error': {'code': 'invalid_refresh_token', 'message': 'Sessão expirada'},
      });
    }
    protectedCalls++;
    return _json(401, {
      'error': {'code': 'unauthorized', 'message': 'Token expirado'},
    });
  }

  @override
  void close({bool force = false}) {}
}

const ana = ApiUser(id: 'u1', email: 'ana@exemplo.com', displayName: 'Ana');
const server = 'http://192.168.0.10:8080';

void main() {
  test('rejected_refresh_keeps_app_usable_and_pauses_sync', () async {
    driftRuntimeOptions.dontWarnAboutMultipleDatabases = true;
    final db = AppDatabase(NativeDatabase.memory());
    const session = StoredSession(user: ana, serverUrl: server, accessToken: 'a0', refreshToken: 'r0');
    final store = MemoryTokenStore(session);
    final http = ExpiringServer();
    final c = ProviderContainer(
      overrides: [
        databaseProvider.overrideWithValue(db),
        tokenStoreProvider.overrideWithValue(store),
        bootstrapProvider.overrideWithValue(const Bootstrap(session: session)),
        clockProvider.overrideWithValue(FakeClock(DateTime(2026, 12, 6, 20))),
        // Same wiring as providers.dart, with a fake network.
        apiClientProvider.overrideWith((ref) {
          final auth = ref.watch(authControllerProvider);
          if (auth is! LoggedIn) return null;
          return ApiClient(
            baseUrl: auth.serverUrl,
            session: ref.read(sessionHolderProvider),
            adapter: http,
            onSessionExpired: () => ref.read(authControllerProvider.notifier).sessionExpired(),
          );
        }),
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
      draft: const BookDraft(title: 'Não sincronizado'),
    );
    final sync = c.read(syncControllerProvider.notifier);

    // Transient failure of the refresh: tokens untouched, just "offline".
    http.offline = true;
    await sync.syncNow();
    expect(c.read(syncControllerProvider).phase, SyncPhase.error);
    expect(c.read(syncControllerProvider).offline, isTrue);
    expect(store.session!.refreshToken, 'r0');
    expect(store.session!.expired, isFalse);
    expect((c.read(authControllerProvider) as LoggedIn).sessionExpired, isFalse);

    // The server rejects the refresh token.
    http.offline = false;
    await sync.syncNow();
    final auth = c.read(authControllerProvider);
    expect(auth, isA<LoggedIn>(), reason: 'still usable on local data, no forced /login');
    expect((auth as LoggedIn).sessionExpired, isTrue);
    expect(auth.serverUrl, server);
    expect(c.read(currentUserProvider)?.id, ana.id);
    expect(store.session, isNotNull, reason: 'who and where survive a restart');
    expect(store.session!.expired, isTrue);
    expect(await db.select(db.books).get(), hasLength(1));
    expect(await db.watchDirtyCount().first, 1, reason: 'pending changes are kept');
    expect(c.read(syncControllerProvider).phase, SyncPhase.paused);

    // Sync is paused: no more requests (and no replay of the dead refresh token).
    final calls = (http.protectedCalls, http.refreshCalls);
    await sync.syncNow();
    sync.notifyLocalWrite();
    await sync.syncNow();
    expect((http.protectedCalls, http.refreshCalls), calls);
    expect(c.read(syncControllerProvider).phase, SyncPhase.paused);
  });
}
