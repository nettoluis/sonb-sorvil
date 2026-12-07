import 'package:drift/drift.dart' show driftRuntimeOptions;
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
import 'package:sorvil/data/sessions_repository.dart';
import 'package:sorvil/data/shelf_repository.dart';
import 'package:sorvil/domain/reading_log.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/features/settings/settings_screen.dart';

const user = ApiUser(id: 'u1', email: 'ana@exemplo.com', displayName: 'Ana Souza');
final clock = FakeClock(DateTime(2026, 12, 6, 20));

class FakeAuthApi implements AuthApi {
  int logins = 0;

  AuthResponse _ok() =>
      const AuthResponse(user: user, accessToken: 'a', refreshToken: 'r', expiresIn: 900);

  @override
  Future<AuthResponse> login({required String email, required String password}) async {
    logins++;
    if (password != 'segredo123') {
      throw const ApiException(ApiErrorKind.unauthorized, status: 401, code: 'invalid_credentials');
    }
    return _ok();
  }

  @override
  Future<AuthResponse> register({
    required String email,
    required String password,
    required String displayName,
    String? inviteCode,
  }) async => _ok();

  @override
  Future<AuthResponse> refresh(String refreshToken) async => _ok();

  @override
  Future<void> logout(String refreshToken) async {}
}

Widget app(AppDatabase db, {Bootstrap bootstrap = const Bootstrap(), AuthApi? authApi}) => ProviderScope(
  overrides: [
    databaseProvider.overrideWithValue(db),
    bootstrapProvider.overrideWithValue(bootstrap),
    clockProvider.overrideWithValue(clock),
    connectivityProvider.overrideWithValue(const Stream.empty()),
    apiClientProvider.overrideWithValue(null), // no network in widget tests
    bridgeVersionProvider.overrideWithValue('test'),
    if (authApi != null) authApiFactoryProvider.overrideWithValue((_) => authApi),
  ],
  child: const SorvilApp(),
);

/// Drift futures started inside the widget test's fake-async zone may wait on
/// fake timers: pump until they complete instead of awaiting them directly.
Future<T> pumpUntilDone<T>(WidgetTester tester, Future<T> future) async {
  late T value;
  var done = false;
  Object? error;
  future.then((v) {
    value = v;
    done = true;
  }, onError: (Object e) {
    error = e;
    done = true;
  });
  for (var i = 0; i < 500 && !done; i++) {
    await tester.pump(const Duration(milliseconds: 10));
  }
  if (error != null) throw error!;
  if (!done) throw StateError('future did not complete');
  return value;
}

void main() {
  setUpAll(() => driftRuntimeOptions.dontWarnAboutMultipleDatabases = true);

  testWidgets('login screen renders and logs in', (tester) async {
    final db = AppDatabase(NativeDatabase.memory());
    final auth = FakeAuthApi();
    await tester.pumpWidget(app(db, authApi: auth));
    await tester.pumpAndSettle();

    expect(find.text('Sorvil'), findsOneWidget);
    expect(find.text('Testar conexão'), findsOneWidget);
    expect(find.widgetWithText(FilledButton, 'Entrar'), findsOneWidget);

    await tester.tap(find.text('Criar conta').first);
    await tester.pumpAndSettle();
    expect(find.text('Código de convite (opcional)'), findsOneWidget);
    await tester.tap(find.text('Entrar').first);
    await tester.pumpAndSettle();

    await tester.enterText(find.widgetWithText(TextFormField, 'Servidor'), '192.168.0.10:8080');
    await tester.enterText(find.widgetWithText(TextFormField, 'E-mail'), 'ana@exemplo.com');
    await tester.enterText(find.widgetWithText(TextFormField, 'Senha'), 'errada');
    await tester.ensureVisible(find.widgetWithText(FilledButton, 'Entrar'));
    await tester.tap(find.widgetWithText(FilledButton, 'Entrar'));
    await tester.pumpAndSettle();
    expect(find.text('E-mail ou senha incorretos.'), findsOneWidget);

    await tester.enterText(find.widgetWithText(TextFormField, 'Senha'), 'segredo123');
    await tester.ensureVisible(find.widgetWithText(FilledButton, 'Entrar'));
    await tester.tap(find.widgetWithText(FilledButton, 'Entrar'));
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 50)));
    await tester.pumpAndSettle();
    expect(auth.logins, 2);
    expect(find.text('Olá, Ana'), findsOneWidget);
    expect(find.text('Registrar leitura'), findsOneWidget);
    expect((await pumpUntilDone(tester, db.getSyncState())).ownerUserId, 'u1');

    await tester.pumpWidget(const SizedBox());
    await pumpUntilDone(tester, db.close());
  });

  testWidgets('home renders streak, goal and reading list from seeded data', (tester) async {
    final db = AppDatabase(NativeDatabase.memory());
    await tester.runAsync(() async {
      final hlc = Hlc(db, clock);
      final writer = LocalWriter(db, hlc);
      final books = BooksRepository(db, writer, hlc);
      final shelf = ShelfRepository(db, writer);
      final sessions = SessionsRepository(db, writer, clock: clock);
      final id = await books.createBook(
        createdBy: user.id,
        draft: const BookDraft(title: 'Dom Casmurro', authors: ['Machado de Assis'], pageCount: 200),
      );
      await shelf.setStatus(userId: user.id, bookId: id, status: ReadingStatus.reading, today: '2026-12-05');
      await sessions.logReading(userId: user.id, bookId: id, mode: LogMode.pages, value: 10, date: '2026-12-05');
      await sessions.logReading(userId: user.id, bookId: id, mode: LogMode.untilPage, value: 40, date: '2026-12-06');
    });

    final session = StoredSession(user: user, serverUrl: 'http://192.168.0.10:8080', accessToken: 'a', refreshToken: 'r');
    await tester.pumpWidget(app(db, bootstrap: Bootstrap(session: session)));
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 50)));
    await tester.pumpAndSettle();

    expect(find.text('Olá, Ana'), findsOneWidget);
    expect(find.text('2 dias seguidos'), findsOneWidget);
    expect(find.text('Leitura de hoje registrada.'), findsOneWidget);
    expect(find.text('30'), findsOneWidget, reason: '30 pages today in the goal ring');
    expect(find.text('meta batida'), findsOneWidget);
    expect(find.text('Dom Casmurro'), findsOneWidget);
    expect(find.text('pág. 40 de 200 · 20%'), findsOneWidget);
    expect(find.text('Últimas 12 semanas'), findsOneWidget);

    // Bottom navigation reaches the other tabs without network.
    await tester.tap(find.text('Estatísticas'));
    await tester.pumpAndSettle();
    expect(find.text('páginas no total'), findsOneWidget);
    expect(find.text('40'), findsWidgets);

    await tester.tap(find.text('Catálogo'));
    await tester.pumpAndSettle();
    expect(find.text('Dom Casmurro'), findsOneWidget);
    await tester.tap(find.text('Dom Casmurro'));
    await tester.pumpAndSettle();
    expect(find.text('Página 40 de 200'), findsOneWidget);
    expect(find.text('Importar e-book'), findsOneWidget, reason: 'no e-book file for this book yet');
    await tester.scrollUntilVisible(find.text('30 páginas · pág. 10–40'), 200);
    expect(find.text('30 páginas · pág. 10–40'), findsOneWidget);
    expect(find.text('10 páginas'), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    await pumpUntilDone(tester, db.close());
  });
}
