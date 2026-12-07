import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/ids.dart';
import 'package:sorvil/core/isbn.dart';

void main() {
  test('isbn_vectors', () {
    expect(normalizeIsbn('0-306-40615-2'), '9780306406157');
    expect(normalizeIsbn('080442957x'), '9780804429573');
    expect(normalizeIsbn('080442957X'), '9780804429573');
    expect(normalizeIsbn('978 0306 40615 7'), '9780306406157');
    expect(normalizeIsbn('9780306406157'), '9780306406157');
    expect(normalizeIsbn('9780306406158'), isNull, reason: 'check digit');
    expect(normalizeIsbn('abc'), isNull);
    expect(normalizeIsbn(''), isNull);
    expect(normalizeIsbn('0306406153'), isNull, reason: 'bad ISBN-10 check');
    expect(isbn13To10('9780306406157'), '0306406152');
    expect(isbn13To10('9780804429573'), '080442957X');
    expect(isbn13To10('9791234567896'), isNull, reason: '979 has no ISBN-10');
    expect(isIsbnBarcode('9780306406157'), isTrue);
    expect(isIsbnBarcode('7891234567895'), isFalse, reason: 'not 978/979');
  });

  test('id_vectors', () {
    const bookId = '6bdf5dc7-eacf-58b6-b0cb-e1c298001417';
    expect(bookIdForIsbn('9780306406157'), bookId);
    expect(
      userBookId('01890a5d-ac96-774b-bcce-b302099a8057', bookId),
      'e6acdec8-95ce-5a60-b497-27691cea29ff',
    );
    final a = newId();
    final b = newId();
    expect(a, isNot(b));
    expect(a[14], '7', reason: 'uuid v7');
  });
}
