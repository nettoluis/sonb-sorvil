import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../app/auth_controller.dart';
import '../app/providers.dart';
import '../app/router.dart';
import '../app/sync_controller.dart';

/// Small app-bar icon reflecting the sync status; tap opens the settings (or the
/// re-login screen while the session is expired).
class SyncIndicator extends ConsumerWidget {
  const SyncIndicator({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final status = ref.watch(syncControllerProvider);
    final errors = ref.watch(syncErrorCountProvider).value ?? 0;
    final pending = ref.watch(pendingCountProvider).value ?? 0;
    final (IconData icon, String tip) = switch (status.phase) {
      SyncPhase.paused => (Icons.lock_clock_outlined, sessionExpiredMessage),
      SyncPhase.syncing => (Icons.sync, 'Sincronizando…'),
      SyncPhase.error when status.offline => (Icons.cloud_off_outlined, 'Sem conexão: $pending alterações aguardando'),
      SyncPhase.error => (Icons.sync_problem_outlined, status.error ?? 'Erro ao sincronizar'),
      SyncPhase.idle when errors > 0 => (Icons.sync_problem_outlined, '$errors registros recusados pelo servidor'),
      SyncPhase.idle when pending > 0 => (Icons.cloud_upload_outlined, '$pending alterações aguardando envio'),
      SyncPhase.idle => (Icons.cloud_done_outlined, 'Tudo sincronizado'),
    };
    return IconButton(
      tooltip: tip,
      icon: status.phase == SyncPhase.syncing
          ? const SizedBox.square(dimension: 20, child: CircularProgressIndicator(strokeWidth: 2))
          : Icon(icon),
      onPressed: () =>
          status.phase == SyncPhase.paused ? context.go(Routes.login) : context.push(Routes.settings),
    );
  }
}
