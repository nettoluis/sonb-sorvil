// The fake must behave like server/src/sync/push.rs, or engine tests prove nothing.
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/api/models.dart';
import 'package:sorvil/core/ids.dart';

import '../support/fake_sync_server.dart';
import 'sync_engine_test.dart' show bookJson, userA, userB, userBookJson;

List<JsonMap> push(FakeSyncServer s, String table, List<JsonMap> rows) {
  final resp = s.handle(userA, {
    'cursor': s.seq,
    'changes': {
      for (final t in SyncTableName.all) t: t == table ? rows : <JsonMap>[],
    },
  });
  return [for (final c in resp['conflicts'] as List) (c as Map).cast<String, dynamic>()];
}

void main() {
  test('fake_server_matches_real_push_order', () {
    final s = FakeSyncServer();

    // LWW runs first: a stale row is silently ignored, even one that would fail validation.
    s.seed('books', bookJson('b1', 'Guardado', mod: 2000, createdBy: userB));
    expect(push(s, 'books', [bookJson('b1', 'Velho', mod: 1000, isbn13: '9780306406158')]), isEmpty);
    expect(s.row('books', 'b1')!['title'], 'Guardado');

    s.seed('user_books', userBookJson('b1', mod: 2000), owner: userA);
    final staleOrphan = userBookJson('b1', mod: 1000)..['book_id'] = 'no-such-book';
    expect(push(s, 'user_books', [staleOrphan]), isEmpty);
    expect(s.row('user_books', userBookId(userA, 'b1'))!['book_id'], 'b1');

    // A newer row is validated: same input, now a conflict with the stored row.
    final newerOrphan = userBookJson('b1', mod: 3000)..['book_id'] = 'no-such-book';
    final c = push(s, 'user_books', [newerOrphan]).single;
    expect(c['reason'], 'missing_book');
    expect((c['server_row'] as Map)['book_id'], 'b1');

    // Only live books own an ISBN: a tombstone never blocks a new book.
    const isbn = '9780306406157';
    s.seed('books', bookJson('manual', 'Apagado', isbn13: isbn, createdBy: userA)..['deleted'] = true);
    expect(push(s, 'books', [bookJson(bookIdForIsbn(isbn), 'Novo', isbn13: isbn, createdBy: userA)]), isEmpty);
    expect(s.row('books', bookIdForIsbn(isbn))!['title'], 'Novo');

    // Deleted incoming rows skip the ISBN checks.
    final tomb = bookJson('manual', 'Apagado', mod: 5000, isbn13: isbn, createdBy: userA)..['deleted'] = true;
    expect(push(s, 'books', [tomb]), isEmpty);

    // A live duplicate is still rejected, carrying its own stored row.
    s.seed('books', bookJson('other', 'Outro', createdBy: userA));
    final dup = push(s, 'books', [bookJson('other', 'Outro', mod: 6000, isbn13: isbn, createdBy: userA)]).single;
    expect(dup['reason'], 'isbn_exists');
    expect(dup['canonical_id'], bookIdForIsbn(isbn));
    expect((dup['server_row'] as Map)['id'], 'other');
  });
}
