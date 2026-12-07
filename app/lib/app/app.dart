import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'auth_controller.dart';
import 'providers.dart';
import 'router.dart';
import 'theme.dart';

class SorvilApp extends ConsumerWidget {
  const SorvilApp({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final router = ref.watch(routerProvider);
    return MaterialApp.router(
      title: 'Sorvil',
      debugShowCheckedModeBanner: false,
      theme: buildTheme(Brightness.light),
      darkTheme: buildTheme(Brightness.dark),
      locale: const Locale('pt', 'BR'),
      supportedLocales: const [Locale('pt', 'BR')],
      localizationsDelegates: GlobalMaterialLocalizations.delegates,
      routerConfig: router,
      builder: (context, child) => SyncTriggers(child: child!),
    );
  }
}

/// Wires the sync triggers: app start, right after login, back to foreground,
/// connectivity regained, and the 5-minute foreground timer (the 3 s write
/// debounce lives in [LocalWriter] → SyncController).
class SyncTriggers extends ConsumerStatefulWidget {
  const SyncTriggers({super.key, required this.child});
  final Widget child;

  @override
  ConsumerState<SyncTriggers> createState() => _SyncTriggersState();
}

class _SyncTriggersState extends ConsumerState<SyncTriggers> {
  late final AppLifecycleListener _lifecycle;
  StreamSubscription<bool>? _connectivity;
  bool _online = true;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(
      onResume: () {
        ref.invalidate(todayProvider); // the day may have changed (no midnight timer while suspended)
        _sync();
        ref.read(syncControllerProvider.notifier).startForeground();
      },
      onHide: () => ref.read(syncControllerProvider.notifier).stopForeground(),
    );
    _connectivity = ref.read(connectivityProvider).listen((online) {
      if (online && !_online) _sync();
      _online = online;
    }, onError: (_) {});
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      ref.read(syncControllerProvider.notifier).startForeground();
      _sync(); // app start
    });
  }

  void _sync() {
    if (ref.read(authControllerProvider) is LoggedIn) {
      unawaited(ref.read(syncControllerProvider.notifier).syncNow());
    }
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    _connectivity?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(authControllerProvider, (prev, next) {
      if (next is LoggedIn && prev is! LoggedIn) _sync(); // right after login
      if (next is! LoggedIn) ref.read(syncControllerProvider.notifier).stopForeground();
      if (next is LoggedIn && prev is! LoggedIn) ref.read(syncControllerProvider.notifier).startForeground();
    });
    return widget.child;
  }
}
