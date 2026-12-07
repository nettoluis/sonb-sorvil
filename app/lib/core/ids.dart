/// ID derivation (docs/api.md "IDs"). Pure Dart.
library;

import 'package:uuid/uuid.dart';

/// Namespace shared by app and server for deterministic ids.
const sorvilNamespace = '8b0e4c3a-6d2f-4b7e-9a51-3c2d1e0f9a7b';

const _uuid = Uuid();

/// Book id derived from its ISBN-13: the same ISBN yields the same book everywhere.
String bookIdForIsbn(String isbn13) => _uuid.v5(sorvilNamespace, 'isbn:$isbn13');

/// One `user_books` row per (user, book).
String userBookId(String userId, String bookId) =>
    _uuid.v5(sorvilNamespace, 'ub:$userId:$bookId');

/// Random, time-ordered id for everything else (uuid v7).
String newId() => _uuid.v7();
