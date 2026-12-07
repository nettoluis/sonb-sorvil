import 'package:drift/drift.dart' show driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/app/auth_controller.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/core/api/apis.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/auth/session.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/data/books_repository.dart';

class FakeAuthApi implements AuthApi {
  int logouts = 0;

  AuthResponse _for(String email) => AuthResponse(
    user: ApiUser(id: 'id-$email', email: email, displayName: email),
    accessToken: 'a-$email',
    refreshToken: 'r-$email',
    expiresIn: 900,
  );

  @override
  Future<AuthResponse> login({required String email, required String password}) async => _for(email);

  @override
  Future<AuthResponse> register({
    required String email,
    required String password,
    required String displayName,
    String? inviteCode,
  }) async => _for(email);

  @override
  Future<AuthResponse> refresh(String refreshToken) => throw UnimplementedError();

  @override
  Future<void> logout(String refreshToken) async => logouts++;
}

void main() {
  test('logout wipes local data and a different account never sees it', () async {
    driftRuntimeOptions.dontWarnAboutMultipleDatabases = true;
    final db = AppDatabase(NativeDatabase.memory());
    final api = FakeAuthApi();
    final store = MemoryTokenStore();
    final c = ProviderContainer(
      overrides: [
        databaseProvider.overrideWithValue(db),
        tokenStoreProvider.overrideWithValue(store),
        apiClientProvider.overrideWithValue(null),
        authApiFactoryProvider.overrideWithValue((_) => api),
      ],
    );
    addTearDown(() async {
      c.dispose();
      await db.close();
    });
    final auth = c.read(authControllerProvider.notifier);
    Future<int> bookCount() async => (await db.select(db.books).get()).length;
    Future<void> addBook(String title) async {
      final user = c.read(currentUserProvider)!;
      await c.read(booksRepositoryProvider).createBook(createdBy: user.id, draft: BookDraft(title: title));
    }

    await auth.login(serverUrl: '192.168.0.10:8080', email: 'ana', password: 'x');
    expect(c.read(authControllerProvider), isA<LoggedIn>());
    expect(store.session!.serverUrl, 'http://192.168.0.10:8080');
    expect((await db.getSyncState()).ownerUserId, 'id-ana');
    await addBook('Da Ana');

    await auth.logout();
    final out = c.read(authControllerProvider) as LoggedOut;
    expect(out.serverUrl, 'http://192.168.0.10:8080', reason: 'prefills the login form');
    expect(store.session, isNull);
    expect(api.logouts, 1);
    expect(await bookCount(), 0, reason: 'logout wipes the local database');

    // Expired session: local (possibly unsynced) data survives a re-login as the
    // same user, but not a login as someone else.
    await auth.login(serverUrl: '192.168.0.10:8080', email: 'ana', password: 'x');
    await addBook('Não sincronizado');
    await auth.sessionExpired();
    expect((c.read(authControllerProvider) as LoggedOut).notice, isNotNull);
    expect(await bookCount(), 1);
    await auth.login(serverUrl: '192.168.0.10:8080', email: 'ana', password: 'x');
    expect(await bookCount(), 1);
    await auth.sessionExpired();
    await auth.login(serverUrl: '192.168.0.10:8080', email: 'bia', password: 'x');
    expect(await bookCount(), 0);
    expect((await db.getSyncState()).ownerUserId, 'id-bia');
  });
}
