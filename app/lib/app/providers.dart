import 'dart:async';

import 'package:connectivity_plus/connectivity_plus.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../core/api/apis.dart';
import '../core/api/client.dart';
import '../core/auth/session.dart';
import '../core/clock.dart';
import '../core/dates.dart';
import '../core/db/database.dart';
import '../core/hlc.dart';
import '../core/sync/sync_engine.dart';
import '../data/books_repository.dart';
import '../data/isbn_lookup.dart';
import '../data/local_writer.dart';
import '../data/sessions_repository.dart';
import '../data/settings_repository.dart';
import '../data/shelf_repository.dart';
import 'auth_controller.dart';
import 'sync_controller.dart';

/// What `main()` loads before the first frame.
class Bootstrap {
  const Bootstrap({this.session, this.lastServerUrl});
  final StoredSession? session;
  final String? lastServerUrl;
}

// ------------------------------------------------------------- infrastructure

final databaseProvider = Provider<AppDatabase>((ref) => throw UnimplementedError('overridden in main'));
final tokenStoreProvider = Provider<TokenStore>((ref) => MemoryTokenStore());
final bootstrapProvider = Provider<Bootstrap>((ref) => const Bootstrap());
final clockProvider = Provider<Clock>((ref) => const SystemClock());

/// Online/offline changes (overridden with an empty stream in widget tests).
final connectivityProvider = Provider<Stream<bool>>(
  (ref) => Connectivity().onConnectivityChanged.map((r) => r.any((c) => c != ConnectivityResult.none)),
);

final sessionHolderProvider = Provider<SessionHolder>(
  (ref) => SessionHolder(ref.watch(tokenStoreProvider), ref.watch(bootstrapProvider).session),
);

final hlcProvider = Provider<Hlc>((ref) => Hlc(ref.watch(databaseProvider), ref.watch(clockProvider)));

/// The single local write path; every commit pokes the (debounced) sync.
final localWriterProvider = Provider<LocalWriter>(
  (ref) => LocalWriter(
    ref.watch(databaseProvider),
    ref.watch(hlcProvider),
    onWrite: () => ref.read(syncControllerProvider.notifier).notifyLocalWrite(),
  ),
);

// ------------------------------------------------------------- auth & api

final authApiFactoryProvider = Provider<AuthApi Function(String baseUrl)>((ref) => publicAuthApi);

final authControllerProvider = NotifierProvider<AuthController, AuthState>(AuthController.new);

final currentUserProvider = Provider((ref) {
  final s = ref.watch(authControllerProvider);
  return s is LoggedIn ? s.user : null;
});

final apiClientProvider = Provider<ApiClient?>((ref) {
  final auth = ref.watch(authControllerProvider);
  if (auth is! LoggedIn) return null;
  return ApiClient(
    baseUrl: auth.serverUrl,
    session: ref.read(sessionHolderProvider),
    onSessionExpired: () => ref.read(authControllerProvider.notifier).sessionExpired(),
  );
});

final catalogApiProvider = Provider<CatalogApi?>((ref) => ref.watch(apiClientProvider)?.catalog);

final syncEngineProvider = Provider<SyncEngine?>((ref) {
  final client = ref.watch(apiClientProvider);
  final user = ref.watch(currentUserProvider);
  if (client == null || user == null) return null;
  return SyncEngine(
    db: ref.watch(databaseProvider),
    api: client.sync,
    hlc: ref.watch(hlcProvider),
    userId: user.id,
    clock: ref.watch(clockProvider),
  );
});

final syncControllerProvider = NotifierProvider<SyncController, SyncStatus>(SyncController.new);

// ------------------------------------------------------------- repositories

final booksRepositoryProvider = Provider(
  (ref) => BooksRepository(ref.watch(databaseProvider), ref.watch(localWriterProvider), ref.watch(hlcProvider)),
);
final shelfRepositoryProvider = Provider(
  (ref) => ShelfRepository(ref.watch(databaseProvider), ref.watch(localWriterProvider)),
);
final sessionsRepositoryProvider = Provider(
  (ref) => SessionsRepository(
    ref.watch(databaseProvider),
    ref.watch(localWriterProvider),
    clock: ref.watch(clockProvider),
  ),
);
final settingsRepositoryProvider = Provider(
  (ref) => SettingsRepository(ref.watch(databaseProvider), ref.watch(localWriterProvider)),
);
final isbnLookupProvider = Provider(
  (ref) => IsbnLookup(ref.watch(booksRepositoryProvider), ref.watch(catalogApiProvider)),
);

// ------------------------------------------------------------- UI data (drift streams)

/// Local calendar day, for display. Refreshes itself at the next local midnight
/// (re-armed on every rebuild) and is invalidated when the app returns to the
/// foreground (timers don't run while the app is suspended). Values that get
/// saved read the clock at save time instead (`localDateString(clock.now())`).
final todayProvider = Provider<String>((ref) {
  final now = ref.watch(clockProvider).now();
  final local = now.isUtc ? now.toLocal() : now;
  final timer = Timer(DateTime(local.year, local.month, local.day + 1).difference(local), ref.invalidateSelf);
  ref.onDispose(timer.cancel);
  return localDateString(local);
});

final pagesByDateProvider = StreamProvider<Map<String, int>>(
  (ref) => ref.watch(sessionsRepositoryProvider).watchPagesByDate(),
);

final dailyGoalProvider = StreamProvider<int>((ref) {
  final user = ref.watch(currentUserProvider);
  if (user == null) return Stream.value(defaultDailyGoal);
  return ref.watch(settingsRepositoryProvider).watchDailyGoal(user.id);
});

final allBooksProvider = StreamProvider<List<BookRow>>((ref) => ref.watch(booksRepositoryProvider).watchAll());

final bookProvider = StreamProvider.family<BookRow?, String>(
  (ref, id) => ref.watch(booksRepositoryProvider).watchBook(id),
);

final shelfEntryProvider = StreamProvider.family<UserBookRow?, String>((ref, bookId) {
  final user = ref.watch(currentUserProvider);
  if (user == null) return Stream.value(null);
  return ref.watch(shelfRepositoryProvider).watchEntry(user.id, bookId);
});

final bookSessionsProvider = StreamProvider.family<List<SessionWithBook>, String>(
  (ref, bookId) => ref.watch(sessionsRepositoryProvider).watchForBook(bookId),
);

final syncStateProvider = StreamProvider<SyncStateRow?>((ref) => ref.watch(databaseProvider).watchSyncState());
final syncErrorCountProvider = StreamProvider<int>((ref) => ref.watch(databaseProvider).watchSyncErrorCount());
final pendingCountProvider = StreamProvider<int>((ref) => ref.watch(databaseProvider).watchDirtyCount());
