// A simulated device: in-memory drift DB + HLC + repositories + sync engine.
import 'package:drift/drift.dart' show driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:sorvil/core/api/apis.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/hlc.dart';
import 'package:sorvil/core/sync/sync_engine.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/local_writer.dart';
import 'package:sorvil/data/sessions_repository.dart';
import 'package:sorvil/data/settings_repository.dart';
import 'package:sorvil/data/shelf_repository.dart';

class Device {
  Device({required this.userId, required SyncApi api, DateTime? now, int maxBatch = 500})
    : clock = FakeClock(now ?? DateTime(2026, 12, 6, 20)) {
    driftRuntimeOptions.dontWarnAboutMultipleDatabases = true;
    db = AppDatabase(NativeDatabase.memory());
    hlc = Hlc(db, clock);
    writer = LocalWriter(db, hlc, onWrite: () => writes++);
    books = BooksRepository(db, writer, hlc);
    shelf = ShelfRepository(db, writer);
    sessions = SessionsRepository(db, writer, clock: clock);
    settings = SettingsRepository(db, writer);
    engine = SyncEngine(db: db, api: api, hlc: hlc, userId: userId, clock: clock, maxBatch: maxBatch);
  }

  final String userId;
  final FakeClock clock;
  late final AppDatabase db;
  late final Hlc hlc;
  late final LocalWriter writer;
  late final BooksRepository books;
  late final ShelfRepository shelf;
  late final SessionsRepository sessions;
  late final SettingsRepository settings;
  late final SyncEngine engine;
  int writes = 0;

  Future<void> close() => db.close();

  Future<List<BookRow>> allBooks() => db.select(db.books).get();
  Future<List<UserBookRow>> allUserBooks() => db.select(db.userBooks).get();
  Future<List<SessionRow>> allSessions() => db.select(db.readingSessions).get();
  Future<int> cursor() async => (await db.getSyncState()).cursor;

  Future<BookRow?> book(String id) => (db.select(db.books)..where((t) => t.id.equals(id))).getSingleOrNull();
  Future<UserBookRow?> userBook(String id) =>
      (db.select(db.userBooks)..where((t) => t.id.equals(id))).getSingleOrNull();
  Future<SessionRow?> session(String id) =>
      (db.select(db.readingSessions)..where((t) => t.id.equals(id))).getSingleOrNull();
}
