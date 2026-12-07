import 'package:drift/drift.dart' show Value, driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:sorvil/app/app.dart';
import 'package:sorvil/app/auth_controller.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/app/router.dart';
import 'package:sorvil/core/api/client.dart';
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

void main() {
  setUpAll(() => driftRuntimeOptions.dontWarnAboutMultipleDatabases = true);

  testWidgets('settings changes the server address and keeps the data', (tester) async {
    final db = AppDatabase(NativeDatabase.memory());
    final clock = FakeClock(DateTime(2026, 12, 6, 20));
    await tester.runAsync(() async {
      await db.updateSyncState(const SyncStateCompanion(ownerUserId: Value('u1')));
      final hlc = Hlc(db, clock);
      await BooksRepository(db, LocalWriter(db, hlc), hlc).createBook(
        createdBy: ana.id,
        draft: const BookDraft(title: 'Pendente'),
      );
    });
    const session = StoredSession(
      user: ana,
      serverUrl: 'http://192.168.0.10:8080',
      accessToken: 'a',
      refreshToken: 'r',
    );
    final store = MemoryTokenStore(session);
    final probed = <String>[];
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
          serverProbeProvider.overrideWithValue((raw, s) async {
            probed.add(raw);
            final base = normalizeServerUrl(raw)!;
            return ServerProbe(base, ana, s.withServer(base));
          }),
        ],
        child: const SorvilApp(),
      ),
    );
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 50)));
    await tester.pumpAndSettle();
    final container = ProviderScope.containerOf(tester.element(find.byType(SorvilApp)));
    container.read(routerProvider).push(Routes.settings);
    await tester.pumpAndSettle();

    expect(find.text('http://192.168.0.10:8080'), findsOneWidget);
    await tester.tap(find.text('Mudar endereço'));
    await tester.pumpAndSettle();
    await tester.enterText(find.widgetWithText(TextField, 'Novo endereço'), '192.168.0.23:8080');
    await tester.tap(find.text('Verificar e salvar'));
    await tester.pumpAndSettle();

    expect(probed, ['192.168.0.23:8080']);
    expect(find.text('Endereço atualizado. Seus dados foram mantidos.'), findsOneWidget);
    expect(find.text('http://192.168.0.23:8080'), findsOneWidget);
    expect(store.session!.serverUrl, 'http://192.168.0.23:8080');
    expect(container.read(authControllerProvider), isA<LoggedIn>());
    expect(await pumpUntilDone(tester, db.watchDirtyCount().first), 1);

    await tester.pumpWidget(const SizedBox());
    await pumpUntilDone(tester, db.close());
  });
}
