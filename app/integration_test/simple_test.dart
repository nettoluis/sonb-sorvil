import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:sorvil/src/rust/api/bridge.dart';
import 'package:sorvil/src/rust/frb_generated.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => await RustLib.init());
  test('native bridge loads', () {
    expect(bridgeVersion(), startsWith('sorvil-bridge '));
  });
}
