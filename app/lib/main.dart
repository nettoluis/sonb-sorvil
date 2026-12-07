import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'app/app.dart';
import 'app/providers.dart';
import 'core/auth/secure_token_store.dart';
import 'core/db/connection.dart';
import 'src/rust/frb_generated.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  try {
    await RustLib.init();
  } catch (e) {
    // The tracker works without the native bridge (only the e-book reader needs it).
    debugPrint('RustLib.init failed: $e');
  }
  final store = SecureTokenStore();
  final session = await store.read();
  final lastServerUrl = await store.readServerUrl();
  runApp(
    ProviderScope(
      overrides: [
        databaseProvider.overrideWithValue(openAppDatabase()),
        tokenStoreProvider.overrideWithValue(store),
        bootstrapProvider.overrideWithValue(Bootstrap(session: session, lastServerUrl: lastServerUrl)),
      ],
      child: const SorvilApp(),
    ),
  );
}
