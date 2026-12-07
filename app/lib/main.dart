import 'package:material_ui/material_ui.dart';
import 'package:sorvil/src/rust/api/bridge.dart';
import 'package:sorvil/src/rust/frb_generated.dart';

Future<void> main() async {
  await RustLib.init();
  runApp(
    MaterialApp(
      home: Scaffold(body: Center(child: Text(bridgeVersion()))),
    ),
  );
}
