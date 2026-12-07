import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/auth_controller.dart';
import '../../app/providers.dart';
import '../../app/router.dart';
import '../../app/sync_controller.dart';
import '../../core/dates.dart';
import '../../src/rust/api/bridge.dart';
import '../../ui/widgets.dart';
import 'server_address_dialog.dart';

/// Native bridge version (overridden in widget tests, where Rust isn't loaded).
final bridgeVersionProvider = Provider<String>((ref) {
  try {
    return bridgeVersion();
  } catch (_) {
    return 'indisponível';
  }
});

class SettingsScreen extends ConsumerWidget {
  const SettingsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final t = Theme.of(context);
    final auth = ref.watch(authControllerProvider);
    final goal = ref.watch(dailyGoalProvider).value ?? 20;
    final status = ref.watch(syncControllerProvider);
    final lastSync = ref.watch(syncStateProvider).value?.lastSyncAt;
    final errors = ref.watch(syncErrorCountProvider).value ?? 0;
    final pending = ref.watch(pendingCountProvider).value ?? 0;
    final user = auth is LoggedIn ? auth.user : null;
    final server = auth is LoggedIn ? auth.serverUrl : '';

    final paused = status.phase == SyncPhase.paused;
    final syncLine = switch (status.phase) {
      SyncPhase.paused => sessionExpiredMessage,
      SyncPhase.syncing => 'Sincronizando…',
      SyncPhase.error => status.error ?? 'Erro ao sincronizar',
      SyncPhase.idle =>
        lastSync == null
            ? 'Ainda não sincronizado'
            : 'Última sincronização: ${formatDateTime(DateTime.fromMillisecondsSinceEpoch(lastSync))}',
    };

    return Scaffold(
      appBar: AppBar(title: const Text('Configurações')),
      body: ListView(
        padding: const EdgeInsets.only(bottom: 32),
        children: [
          const _Group('Leitura'),
          ListTile(
            leading: const Icon(Icons.flag_outlined),
            title: const Text('Meta diária'),
            subtitle: Text('$goal páginas por dia'),
            trailing: const Icon(Icons.chevron_right),
            onTap: () => _editGoal(context, ref, goal),
          ),
          const _Group('Sincronização'),
          ListTile(
            leading: Icon(
              switch (status.phase) {
                SyncPhase.paused => Icons.lock_clock_outlined,
                SyncPhase.error => status.offline ? Icons.cloud_off_outlined : Icons.sync_problem_outlined,
                _ => Icons.cloud_done_outlined,
              },
            ),
            title: Text(syncLine),
            subtitle: Text(
              pending == 0 ? 'Nenhuma alteração pendente' : '$pending ${pending == 1 ? 'alteração aguardando' : 'alterações aguardando'} envio',
            ),
            trailing: paused
                ? TextButton(onPressed: () => context.go(Routes.login), child: const Text('Entrar'))
                : null,
          ),
          if (errors > 0)
            ListTile(
              leading: Icon(Icons.report_outlined, color: t.colorScheme.error),
              title: Text('$errors ${errors == 1 ? 'registro recusado' : 'registros recusados'} pelo servidor'),
              subtitle: const Text('Eles ficam só neste aparelho. Toque para tentar de novo.'),
              onTap: () async {
                final n = await ref.read(syncControllerProvider.notifier).retryFailed();
                if (context.mounted) showSnack(context, 'Reenviando $n registros…');
              },
            ),
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 8, 20, 8),
            child: FilledButton.tonalIcon(
              onPressed: status.phase == SyncPhase.syncing || paused
                  ? null
                  : () => ref.read(syncControllerProvider.notifier).syncNow(),
              icon: const Icon(Icons.sync),
              label: const Text('Sincronizar agora'),
            ),
          ),
          const _Group('Conta'),
          if (user != null)
            ListTile(
              leading: const Icon(Icons.person_outline),
              title: Text(user.displayName.isEmpty ? user.email : user.displayName),
              subtitle: Text(user.email),
            ),
          ListTile(
            leading: const Icon(Icons.dns_outlined),
            title: const Text('Servidor'),
            subtitle: Text(server),
            trailing: TextButton(
              onPressed: () => _changeAddress(context, ref, server, pending),
              child: const Text('Mudar endereço'),
            ),
          ),
          ListTile(
            leading: const Icon(Icons.swap_horiz),
            title: const Text('Entrar em outro servidor'),
            subtitle: const Text('Sai da conta e apaga os dados deste aparelho'),
            onTap: () => _changeServer(context, ref, pending),
          ),
          ListTile(
            leading: Icon(Icons.logout, color: t.colorScheme.error),
            title: Text('Sair', style: TextStyle(color: t.colorScheme.error)),
            subtitle: const Text('Apaga os dados deste aparelho'),
            onTap: () => _logout(context, ref, pending),
          ),
          const _Group('Sobre'),
          ListTile(
            leading: const Icon(Icons.info_outline),
            title: const Text('Sorvil 1.0.0'),
            subtitle: Text('Ponte nativa: ${ref.watch(bridgeVersionProvider)}'),
          ),
        ],
      ),
    );
  }

  Future<void> _editGoal(BuildContext context, WidgetRef ref, int goal) async {
    final c = TextEditingController(text: '$goal');
    final value = await showDialog<int>(
      context: context,
      builder: (d) => AlertDialog(
        title: const Text('Meta diária'),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            TextField(
              controller: c,
              autofocus: true,
              keyboardType: TextInputType.number,
              inputFormatters: [FilteringTextInputFormatter.digitsOnly],
              decoration: const InputDecoration(suffixText: 'páginas por dia'),
            ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              children: [
                for (final v in [10, 20, 30, 50])
                  ActionChip(label: Text('$v'), onPressed: () => Navigator.pop(d, v)),
              ],
            ),
          ],
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(d), child: const Text('Cancelar')),
          FilledButton(onPressed: () => Navigator.pop(d, int.tryParse(c.text)), child: const Text('Salvar')),
        ],
      ),
    );
    c.dispose();
    final user = ref.read(currentUserProvider);
    if (value == null || value <= 0 || user == null) return;
    await ref.read(settingsRepositoryProvider).setDailyGoal(user.id, value);
  }

  String _pendingWarning(int pending) => pending == 0
      ? ''
      : '\n\nAtenção: $pending ${pending == 1 ? 'alteração ainda não foi enviada' : 'alterações ainda não foram enviadas'} '
            'ao servidor e serão perdidas.';

  /// Same server at a new address: keeps the session and the local data when the
  /// same account answers there; only another account goes through logout + wipe.
  Future<void> _changeAddress(BuildContext context, WidgetRef ref, String server, int pending) async {
    final auth = ref.read(authControllerProvider.notifier);
    final state = ref.read(authControllerProvider);
    if (state is LoggedIn && state.sessionExpired) {
      // Tokens are dead anyway: the re-login screen has an editable address.
      context.go(Routes.login);
      return;
    }
    final r = await showDialog<ServerAddressResult>(
      context: context,
      builder: (_) => ServerAddressDialog(current: server),
    );
    if (r == null || !context.mounted) return;
    switch (r.result) {
      case ServerChange.changed:
        showSnack(context, 'Endereço atualizado. Seus dados foram mantidos.');
      case ServerChange.otherAccount:
        await _changeServer(context, ref, pending, nextServerUrl: r.baseUrl, otherAccount: true);
      case ServerChange.notRecognized:
        final ok = await _confirm(
          context,
          title: 'Sessão não reconhecida',
          body: 'Esse servidor não reconheceu sua sessão. Entre de novo nele: com a mesma conta, os dados '
              'deste aparelho são mantidos.',
          action: 'Entrar nesse servidor',
        );
        if (!ok) return;
        await auth.reloginAt(r.baseUrl);
        if (context.mounted) context.go(Routes.login);
    }
  }

  Future<void> _changeServer(
    BuildContext context,
    WidgetRef ref,
    int pending, {
    String? nextServerUrl,
    bool otherAccount = false,
  }) async {
    final ok = await _confirm(
      context,
      title: otherAccount ? 'Outra conta nesse servidor' : 'Trocar de servidor?',
      body: '${otherAccount ? 'Esse servidor respondeu com outra conta. ' : ''}'
          'Para usar outro servidor é preciso sair e entrar de novo. Os dados deste aparelho serão apagados '
          '(o que já foi sincronizado continua no servidor atual).${_pendingWarning(pending)}',
      action: 'Sair e trocar',
    );
    if (ok) await ref.read(authControllerProvider.notifier).logout(nextServerUrl: nextServerUrl);
  }

  Future<void> _logout(BuildContext context, WidgetRef ref, int pending) async {
    final ok = await _confirm(
      context,
      title: 'Sair da conta?',
      body: 'Os dados locais serão apagados deste aparelho. O que já foi sincronizado volta quando você '
          'entrar de novo.${_pendingWarning(pending)}',
      action: 'Sair',
    );
    if (ok) await ref.read(authControllerProvider.notifier).logout();
  }

  Future<bool> _confirm(BuildContext context, {required String title, required String body, required String action}) async =>
      await showDialog<bool>(
        context: context,
        builder: (d) => AlertDialog(
          title: Text(title),
          content: Text(body),
          actions: [
            TextButton(onPressed: () => Navigator.pop(d, false), child: const Text('Cancelar')),
            FilledButton(onPressed: () => Navigator.pop(d, true), child: Text(action)),
          ],
        ),
      ) ??
      false;
}

class _Group extends StatelessWidget {
  const _Group(this.title);
  final String title;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(20, 24, 20, 4),
    child: Text(
      title.toUpperCase(),
      style: Theme.of(context).textTheme.labelMedium?.copyWith(
        color: Theme.of(context).colorScheme.primary,
        letterSpacing: 1.1,
        fontWeight: FontWeight.w700,
      ),
    ),
  );
}
