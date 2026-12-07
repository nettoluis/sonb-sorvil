import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../features/auth/login_screen.dart';
import '../features/auth/session_expired_banner.dart';
import '../features/book/book_detail_screen.dart';
import '../features/book/book_form_screen.dart';
import '../features/catalog/catalog_screen.dart';
import '../features/catalog/scanner_screen.dart';
import '../features/home/home_screen.dart';
import '../features/library/library_screen.dart';
import '../features/reader/reader_screen.dart';
import '../features/settings/settings_screen.dart';
import '../features/stats/stats_screen.dart';
import 'auth_controller.dart';
import 'providers.dart';

abstract final class Routes {
  static const login = '/login';
  static const home = '/hoje';
  static const library = '/estante';
  static const catalog = '/catalogo';
  static const stats = '/estatisticas';
  static const settings = '/configuracoes';
  static const scanner = '/escanear';
  static const newBook = '/livro-novo';
  static String book(String id) => '/livro/$id';
  static String editBook(String id) => '/livro/$id/editar';
  static String reader(String bookId) => '/ler/$bookId';
}

final routerProvider = Provider<GoRouter>((ref) {
  final auth = ValueNotifier<AuthState>(ref.read(authControllerProvider));
  ref.listen(authControllerProvider, (_, next) => auth.value = next);
  ref.onDispose(auth.dispose);

  return GoRouter(
    initialLocation: Routes.home,
    refreshListenable: auth,
    redirect: (context, state) {
      final a = auth.value;
      final atLogin = state.matchedLocation == Routes.login;
      if (a is! LoggedIn) return atLogin ? null : Routes.login;
      // An expired session keeps the app usable; /login is then only the
      // re-login screen the user opens from the banner.
      if (atLogin && !a.sessionExpired) return Routes.home;
      return null;
    },
    routes: [
      GoRoute(path: Routes.login, builder: (_, _) => const LoginScreen()),
      StatefulShellRoute.indexedStack(
        builder: (_, _, shell) => AppShell(shell: shell),
        branches: [
          StatefulShellBranch(routes: [GoRoute(path: Routes.home, builder: (_, _) => const HomeScreen())]),
          StatefulShellBranch(routes: [GoRoute(path: Routes.library, builder: (_, _) => const LibraryScreen())]),
          StatefulShellBranch(routes: [GoRoute(path: Routes.catalog, builder: (_, _) => const CatalogScreen())]),
          StatefulShellBranch(routes: [GoRoute(path: Routes.stats, builder: (_, _) => const StatsScreen())]),
        ],
      ),
      GoRoute(path: Routes.settings, builder: (_, _) => const SettingsScreen()),
      GoRoute(path: Routes.scanner, builder: (_, _) => const ScannerScreen()),
      GoRoute(
        path: Routes.newBook,
        builder: (_, s) => BookFormScreen(initialIsbn: s.uri.queryParameters['isbn']),
      ),
      GoRoute(path: '/ler/:id', builder: (_, s) => ReaderScreen(bookId: s.pathParameters['id']!)),
      GoRoute(
        path: '/livro/:id',
        builder: (_, s) => BookDetailScreen(bookId: s.pathParameters['id']!),
        routes: [
          GoRoute(path: 'editar', builder: (_, s) => BookFormScreen(bookId: s.pathParameters['id'])),
        ],
      ),
    ],
  );
});

class AppShell extends StatelessWidget {
  const AppShell({super.key, required this.shell});

  final StatefulNavigationShell shell;

  @override
  Widget build(BuildContext context) => Scaffold(
    body: shell,
    bottomNavigationBar: Column(mainAxisSize: MainAxisSize.min, children: [const SessionExpiredBanner(), _nav()]),
  );

  Widget _nav() => NavigationBar(
      selectedIndex: shell.currentIndex,
      onDestinationSelected: (i) => shell.goBranch(i, initialLocation: i == shell.currentIndex),
      destinations: const [
        NavigationDestination(icon: Icon(Icons.wb_sunny_outlined), selectedIcon: Icon(Icons.wb_sunny), label: 'Hoje'),
        NavigationDestination(
          icon: Icon(Icons.auto_stories_outlined),
          selectedIcon: Icon(Icons.auto_stories),
          label: 'Estante',
        ),
        NavigationDestination(
          icon: Icon(Icons.local_library_outlined),
          selectedIcon: Icon(Icons.local_library),
          label: 'Catálogo',
        ),
        NavigationDestination(
          icon: Icon(Icons.insights_outlined),
          selectedIcon: Icon(Icons.insights),
          label: 'Estatísticas',
        ),
      ],
    );
}
