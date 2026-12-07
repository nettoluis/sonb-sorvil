import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/auth_controller.dart';
import '../../app/providers.dart';
import '../../app/router.dart';

/// Persistent strip shown while the session is expired: the app keeps working
/// on local data; "Entrar" opens the re-login screen (same server and e-mail).
class SessionExpiredBanner extends ConsumerWidget {
  const SessionExpiredBanner({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final auth = ref.watch(authControllerProvider);
    if (auth is! LoggedIn || !auth.sessionExpired) return const SizedBox.shrink();
    final t = Theme.of(context);
    final fg = t.colorScheme.onTertiaryContainer;
    return Material(
      color: t.colorScheme.tertiaryContainer,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 4, 8, 4),
        child: Row(
          children: [
            Icon(Icons.lock_clock_outlined, size: 20, color: fg),
            const SizedBox(width: 12),
            Expanded(
              child: Text(sessionExpiredMessage, style: t.textTheme.bodyMedium?.copyWith(color: fg)),
            ),
            TextButton(
              // `go`, not `push`: the router's redirect only sees the base
              // location, and it must leave /login once the re-login succeeds.
              onPressed: () => context.go(Routes.login),
              child: const Text('Entrar'),
            ),
          ],
        ),
      ),
    );
  }
}
