import 'package:drift/drift.dart' show driftRuntimeOptions;
import 'package:drift/native.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:sorvil/app/providers.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/clock.dart';
import 'package:sorvil/core/db/database.dart';
import 'package:sorvil/core/hlc.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/data/books_repository.dart';
import 'package:sorvil/data/local_writer.dart';
import 'package:sorvil/data/shelf_repository.dart';
import 'package:sorvil/domain/reading_status.dart';
import 'package:sorvil/features/import/ebook_store.dart';
import 'package:sorvil/features/reader/ebook_engine.dart';
import 'package:sorvil/features/reader/reader_providers.dart';
import 'package:sorvil/features/reader/reader_screen.dart';
import 'package:sorvil/features/reader/reader_settings.dart';
import 'package:sorvil/features/settings/settings_screen.dart';

import '../../support/fake_ebook_engine.dart';
import '../../support/prose.dart';

const user = ApiUser(id: 'u1', email: 'ana@exemplo.com', displayName: 'Ana Souza');
final hash = 'd' * 64;

/// No file I/O inside the fake-async zone: the "file" is always there.
class _FakeStore extends EbookStore {
  @override
  Future<String?> pathFor(String hash) async => '/livros/$hash.epub';
}

FakeEbookDocument _book() => FakeEbookDocument(
  info: const EbookInfo(
    format: 'epub',
    title: 'Dom Casmurro',
    toc: [
      TocItem(title: 'Do título', level: 1, section: 0),
      TocItem(title: 'Do livro', level: 1, section: 1),
    ],
    sectionCount: 2,
  ),
  sections: [
    EbookSection(
      index: 0,
      blocks: [
        const EbookBlock.heading(1, [EbookSpan('Do título')]),
        EbookBlock.paragraph([EbookSpan('Primeira frase do livro. ${prose(1500, seed: 1)}')]),
        for (var i = 2; i < 6; i++) EbookBlock.paragraph([EbookSpan(prose(1200, seed: i))]),
      ],
    ),
    EbookSection(
      index: 1,
      blocks: [
        const EbookBlock.heading(1, [EbookSpan('Do livro')]),
        EbookBlock.paragraph([EbookSpan(prose(800, seed: 9))]),
      ],
    ),
  ],
);

/// Lets real async work (drift transactions) run between fake-time pumps.
Future<void> settle(WidgetTester tester, {int rounds = 10}) async {
  for (var i = 0; i < rounds; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 5)));
    await tester.pump(const Duration(milliseconds: 50));
  }
}

void main() {
  setUpAll(() => driftRuntimeOptions.dontWarnAboutMultipleDatabases = true);

  testWidgets('reader renders a page, a right tap advances and leaving records the session', (tester) async {
    final clock = FakeClock(DateTime(2026, 12, 7, 21));
    final db = AppDatabase(NativeDatabase.memory());
    final hlc = Hlc(db, clock);
    final writer = LocalWriter(db, hlc); // no sync scheduling in the test
    late String bookId;
    await tester.runAsync(() async {
      bookId = await BooksRepository(db, writer, hlc).createBook(
        createdBy: user.id,
        draft: const BookDraft(title: 'Dom Casmurro'), // no page_count: virtual pages
      );
      final shelf = ShelfRepository(db, writer);
      await shelf.setStatus(userId: user.id, bookId: bookId, status: ReadingStatus.wantToRead, today: '2026-12-01');
      await shelf.linkEbook(userId: user.id, bookId: bookId, hash: hash, today: '2026-12-01');
    });
    final engine = FakeEbookEngine(hash: hash, document: _book);
    final semantics = tester.ensureSemantics();

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          databaseProvider.overrideWithValue(db),
          clockProvider.overrideWithValue(clock),
          connectivityProvider.overrideWithValue(const Stream.empty()),
          apiClientProvider.overrideWithValue(null),
          bridgeVersionProvider.overrideWithValue('test'),
          currentUserProvider.overrideWithValue(user),
          localWriterProvider.overrideWithValue(writer),
          ebookEngineProvider.overrideWithValue(engine),
          ebookStoreProvider.overrideWithValue(_FakeStore()),
          readerSettingsStoreProvider.overrideWithValue(MemoryReaderSettingsStore()),
        ],
        child: MaterialApp(home: ReaderScreen(bookId: bookId)),
      ),
    );
    await settle(tester, rounds: 20); // open, paginate, prefetch

    expect(engine.opened.single, '/livros/$hash.epub');
    expect(find.bySemanticsLabel(RegExp('Primeira frase do livro')), findsOneWidget);
    expect(find.text('Do título'), findsOneWidget, reason: 'footer shows the chapter');

    // Right third: next page.
    final size = tester.getSize(find.byType(ReaderScreen));
    await tester.tapAt(Offset(size.width * 0.9, size.height / 2));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.bySemanticsLabel(RegExp('Primeira frase do livro')), findsNothing);

    // Center: the chrome shows the page within the chapter.
    await tester.tapAt(Offset(size.width / 2, size.height / 2));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining(RegExp(r'^Página 2 de \d+$')), findsOneWidget);
    expect(find.byKey(const Key('reader-toc')), findsOneWidget);

    // TOC jump to the second chapter (not a page turn).
    await tester.tap(find.byKey(const Key('reader-toc')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Do livro').last);
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(find.bySemanticsLabel(RegExp(r'^Do livro\n')), findsOneWidget);
    // Left third: back across the section boundary to the last page of chapter 1.
    await tester.tapAt(Offset(size.width * 0.1, size.height / 2));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.bySemanticsLabel(RegExp(r'^Do livro\n')), findsNothing);
    await tester.tapAt(Offset(size.width * 0.9, size.height / 2));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tapAt(Offset(size.width * 0.9, size.height / 2));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));

    // Opening from "quero ler" started the book.
    final ubId = userBookId(user.id, bookId);
    Future<UserBookRow> entry() => (db.select(db.userBooks)..where((t) => t.id.equals(ubId))).getSingle();
    await settle(tester);
    final opened = (await tester.runAsync(entry))!;
    expect(opened.status, ReadingStatus.reading.wire);
    expect(opened.startedOn, '2026-12-07');

    // Leaving the reader: position saved + automatic session. Net page turns:
    // +1 (right), -1 (left), +1, +1 = 2 virtual pages.
    await tester.pumpWidget(const SizedBox());
    await settle(tester);
    final sessions = (await tester.runAsync(() => db.select(db.readingSessions).get()))!;
    expect(sessions, hasLength(1));
    expect(sessions.single.source, 'reader');
    expect(sessions.single.pages, 2);
    expect(sessions.single.date, '2026-12-07');
    final saved = (await tester.runAsync(entry))!;
    expect(saved.readerLocator, isNotNull);
    expect(saved.readerLocator, contains('"c":1'));
    expect(saved.readerProgress, greaterThan(0.5));
    expect(engine.last!.disposed, isTrue);

    semantics.dispose();
    await tester.runAsync(db.close);
  });

  testWidgets('reader shows pt-BR errors (DRM, file missing on this device)', (tester) async {
    final db = AppDatabase(NativeDatabase.memory());
    final clock = FakeClock(DateTime(2026, 12, 7, 21));
    final hlc = Hlc(db, clock);
    final writer = LocalWriter(db, hlc);
    late String bookId;
    await tester.runAsync(() async {
      bookId = await BooksRepository(db, writer, hlc).createBook(
        createdBy: user.id,
        draft: const BookDraft(title: 'Protegido'),
      );
      await ShelfRepository(db, writer).linkEbook(userId: user.id, bookId: bookId, hash: hash, today: '2026-12-01');
    });

    Widget app(EbookEngine engine, EbookStore store) => ProviderScope(
      overrides: [
        databaseProvider.overrideWithValue(db),
        clockProvider.overrideWithValue(clock),
        connectivityProvider.overrideWithValue(const Stream.empty()),
        apiClientProvider.overrideWithValue(null),
        currentUserProvider.overrideWithValue(user),
        localWriterProvider.overrideWithValue(writer),
        ebookEngineProvider.overrideWithValue(engine),
        ebookStoreProvider.overrideWithValue(store),
        readerSettingsStoreProvider.overrideWithValue(MemoryReaderSettingsStore()),
      ],
      child: MaterialApp(home: ReaderScreen(bookId: bookId)),
    );

    await tester.pumpWidget(app(FakeEbookEngine(hash: hash, openError: 'drm'), _FakeStore()));
    await settle(tester);
    expect(find.text('Este livro tem DRM e não pode ser aberto.'), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(app(FakeEbookEngine(hash: hash, document: _book), _MissingStore()));
    await settle(tester);
    expect(find.text('Importe o arquivo deste livro neste aparelho.'), findsOneWidget);
    expect(find.text('Importar arquivo'), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    await tester.runAsync(db.close);
  });
}

class _MissingStore extends EbookStore {
  @override
  Future<String?> pathFor(String hash) async => null;
}
