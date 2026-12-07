import 'package:drift/drift.dart' show Value, driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:sorvil/app/app.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/core/api/apis.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/auth/session.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/hlc.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/local_writer.dart';
import 'package:sorvil/features/settings/settings_screen.dart';

import 'app_smoke_test.dart' show pumpUntilDone;

const ana = ApiUser(id: 'u1', email: 'ana@exemplo.com', displayName: 'Ana Souza');
const bannerText = 'Sessão expirada — entre de novo para sincronizar';

class ReloginAuthApi implements AuthApi {
  final emails = <String>[];

  @override
  Future<AuthResponse> login({required String email, required String password}) async {
    emails.add(email);
    return const AuthResponse(user: ana, accessToken: 'a2', refreshToken: 'r2', expiresIn: 900);
  }

  @override
  Future<AuthResponse> register({
    required String email,
    required String password,
    required String displayName,
    String? inviteCode,
  }) => throw UnimplementedError();

  @override
  Future<AuthResponse> refresh(String refreshToken) => throw UnimplementedError();

  @override
  Future<void> logout(String refreshToken) async {}
}

void main() {
  setUpAll(() => driftRuntimeOptions.dontWarnAboutMultipleDatabases = true);

  testWidgets('expired session keeps the app usable and re-login is prefilled', (tester) async {
    final db = AppDatabase(NativeDatabase.memory());
    final clock = FakeClock(DateTime(2026, 12, 6, 20));
    await tester.runAsync(() async {
      await db.updateSyncState(const SyncStateCompanion(ownerUserId: Value('u1')));
      final hlc = Hlc(db, clock);
      await BooksRepository(db, LocalWriter(db, hlc), hlc).createBook(
        createdBy: ana.id,
        draft: const BookDraft(title: 'Dom Casmurro', pageCount: 200),
      );
    });
    const session = StoredSession(
      user: ana,
      serverUrl: 'http://192.168.0.10:8080',
      accessToken: 'a',
      refreshToken: 'r',
      expired: true,
    );
    final store = MemoryTokenStore(session);
    final api = ReloginAuthApi();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          databaseProvider.overrideWithValue(db),
          tokenStoreProvider.overrideWithValue(store),
          bootstrapProvider.overrideWithValue(const Bootstrap(session: session)),
          clockProvider.overrideWithValue(clock),
          connectivityProvider.overrideWithValue(const Stream.empty()),
          apiClientProvider.overrideWithValue(null),
          bridgeVersionProvider.overrideWithValue('test'),
          authApiFactoryProvider.overrideWithValue((_) => api),
        ],
        child: const SorvilApp(),
      ),
    );
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 50)));
    await tester.pumpAndSettle();

    // The app opens on local data, not on /login, with a persistent banner.
    expect(find.text('Olá, Ana'), findsOneWidget);
    expect(find.text(bannerText), findsOneWidget);
    await tester.tap(find.text('Catálogo'));
    await tester.pumpAndSettle();
    expect(find.text('Dom Casmurro'), findsOneWidget);
    expect(find.text(bannerText), findsOneWidget);

    // The banner action opens the login screen with the same server and e-mail.
    await tester.tap(find.widgetWithText(TextButton, 'Entrar'));
    await tester.pumpAndSettle();
    String field(String label) => tester.widget<TextFormField>(find.widgetWithText(TextFormField, label)).controller!.text;
    expect(field('Servidor'), 'http://192.168.0.10:8080');
    expect(field('E-mail'), 'ana@exemplo.com');
    expect(find.text('Criar conta'), findsNothing, reason: 're-login only: a new account would wipe the data');

    await tester.enterText(find.widgetWithText(TextFormField, 'Senha'), 'segredo123');
    await tester.ensureVisible(find.widgetWithText(FilledButton, 'Entrar'));
    await tester.tap(find.widgetWithText(FilledButton, 'Entrar'));
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 50)));
    await tester.pumpAndSettle();

    expect(api.emails, ['ana@exemplo.com']);
    expect(find.text('Senha'), findsNothing, reason: 'back in the app');
    expect(find.text('Olá, Ana'), findsOneWidget);
    expect(find.text(bannerText), findsNothing);
    expect(store.session!.expired, isFalse);
    expect(await pumpUntilDone(tester, db.watchDirtyCount().first), 1, reason: 'pending change kept');

    await tester.pumpWidget(const SizedBox());
    await pumpUntilDone(tester, db.close());
  });
}
