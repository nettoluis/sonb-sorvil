import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/auth_controller.dart';
import '../../app/providers.dart';
import '../../app/router.dart';
import '../../core/api/client.dart';
import '../../core/api/errors.dart';

enum _Mode { login, register }

class LoginScreen extends ConsumerStatefulWidget {
  const LoginScreen({super.key});

  @override
  ConsumerState<LoginScreen> createState() => _LoginScreenState();
}

class _LoginScreenState extends ConsumerState<LoginScreen> {
  final _form = GlobalKey<FormState>();
  late final TextEditingController _server;
  final _email = TextEditingController();
  final _password = TextEditingController();
  final _name = TextEditingController();
  final _invite = TextEditingController();
  _Mode _mode = _Mode.login;
  bool _busy = false;
  bool _testing = false;
  bool _showPassword = false;
  String? _error;
  ({bool ok, String text})? _health;

  @override
  void initState() {
    super.initState();
    final auth = ref.read(authControllerProvider);
    _server = TextEditingController(
      text: switch (auth) {
        LoggedOut a => a.serverUrl ?? '',
        LoggedIn a => a.serverUrl, // re-login after an expired session
      },
    );
    if (auth is LoggedIn) _email.text = auth.user.email;
    _server.addListener(() {
      if (_health != null) setState(() => _health = null);
    });
  }

  @override
  void dispose() {
    for (final c in [_server, _email, _password, _name, _invite]) {
      c.dispose();
    }
    super.dispose();
  }

  Future<void> _testConnection() async {
    setState(() {
      _testing = true;
      _health = null;
    });
    try {
      final info = await checkHealth(_server.text);
      _health = (ok: true, text: 'Conectado ao servidor Sorvil (versão ${info.version}).');
    } catch (e) {
      _health = (ok: false, text: describeError(e));
    } finally {
      if (mounted) setState(() => _testing = false);
    }
  }

  /// Re-login only: back to the app (still usable offline) without logging in.
  void _leave() => context.go(Routes.home);

  Future<void> _submit() async {
    if (!_form.currentState!.validate()) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    final auth = ref.read(authControllerProvider.notifier);
    final relogin = ref.read(authControllerProvider) is LoggedIn;
    try {
      // On success the router's redirect leaves /login (re-login included).
      if (_mode == _Mode.login || relogin) {
        await auth.login(serverUrl: _server.text, email: _email.text, password: _password.text);
      } else {
        await auth.register(
          serverUrl: _server.text,
          email: _email.text,
          password: _password.text,
          displayName: _name.text,
          inviteCode: _invite.text,
        );
      }
    } catch (e) {
      if (mounted) setState(() => _error = describeError(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    final auth = ref.watch(authControllerProvider);
    // Re-login: the app stays usable meanwhile, and a new account would wipe the
    // local data, so this is login-only and can be left without logging in.
    final relogin = auth is LoggedIn;
    final notice = switch (auth) {
      LoggedOut a => a.notice,
      LoggedIn _ => 'Sua sessão expirou. Entre de novo para voltar a sincronizar; '
          'os dados deste aparelho continuam aqui.',
    };
    final register = !relogin && _mode == _Mode.register;
    final screen = Scaffold(
      body: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.fromLTRB(24, 32, 24, 24),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 440),
              child: Form(
                key: _form,
                child: AutofillGroup(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      _Brand(),
                      const SizedBox(height: 32),
                      if (notice != null) ...[
                        _Banner(icon: Icons.lock_clock_outlined, text: notice, color: t.colorScheme.tertiaryContainer),
                        const SizedBox(height: 16),
                      ],
                      TextFormField(
                        controller: _server,
                        keyboardType: TextInputType.url,
                        autocorrect: false,
                        textInputAction: TextInputAction.next,
                        decoration: const InputDecoration(
                          labelText: 'Servidor',
                          hintText: 'http://192.168.0.10:8080',
                          prefixIcon: Icon(Icons.dns_outlined),
                        ),
                        validator: (v) => normalizeServerUrl(v ?? '') == null
                            ? 'Informe o endereço do servidor, ex.: http://192.168.0.10:8080'
                            : null,
                      ),
                      Align(
                        alignment: Alignment.centerLeft,
                        child: TextButton.icon(
                          onPressed: _testing ? null : _testConnection,
                          icon: _testing
                              ? const SizedBox.square(dimension: 16, child: CircularProgressIndicator(strokeWidth: 2))
                              : const Icon(Icons.wifi_tethering),
                          label: const Text('Testar conexão'),
                        ),
                      ),
                      if (_health != null)
                        _Banner(
                          icon: _health!.ok ? Icons.check_circle_outline : Icons.error_outline,
                          text: _health!.text,
                          color: _health!.ok ? t.colorScheme.secondaryContainer : t.colorScheme.errorContainer,
                        ),
                      const SizedBox(height: 20),
                      if (!relogin) ...[
                        SegmentedButton<_Mode>(
                          segments: const [
                            ButtonSegment(value: _Mode.login, label: Text('Entrar')),
                            ButtonSegment(value: _Mode.register, label: Text('Criar conta')),
                          ],
                          selected: {_mode},
                          onSelectionChanged: (s) => setState(() {
                            _mode = s.first;
                            _error = null;
                          }),
                        ),
                        const SizedBox(height: 20),
                      ],
                      if (register) ...[
                        TextFormField(
                          controller: _name,
                          textCapitalization: TextCapitalization.words,
                          textInputAction: TextInputAction.next,
                          autofillHints: const [AutofillHints.name],
                          decoration: const InputDecoration(labelText: 'Nome', prefixIcon: Icon(Icons.person_outline)),
                          validator: (v) => (v ?? '').trim().isEmpty ? 'Informe seu nome' : null,
                        ),
                        const SizedBox(height: 12),
                      ],
                      TextFormField(
                        controller: _email,
                        keyboardType: TextInputType.emailAddress,
                        autocorrect: false,
                        textInputAction: TextInputAction.next,
                        autofillHints: const [AutofillHints.email],
                        decoration: const InputDecoration(labelText: 'E-mail', prefixIcon: Icon(Icons.mail_outline)),
                        validator: (v) {
                          final s = (v ?? '').trim();
                          return (s.contains('@') && s.length >= 3) ? null : 'Informe um e-mail válido';
                        },
                      ),
                      const SizedBox(height: 12),
                      TextFormField(
                        controller: _password,
                        obscureText: !_showPassword,
                        textInputAction: register ? TextInputAction.next : TextInputAction.done,
                        autofillHints: [register ? AutofillHints.newPassword : AutofillHints.password],
                        onFieldSubmitted: (_) => register ? null : _submit(),
                        decoration: InputDecoration(
                          labelText: 'Senha',
                          prefixIcon: const Icon(Icons.key_outlined),
                          helperText: register ? 'Pelo menos 8 caracteres' : null,
                          suffixIcon: IconButton(
                            tooltip: _showPassword ? 'Esconder senha' : 'Mostrar senha',
                            icon: Icon(_showPassword ? Icons.visibility_off_outlined : Icons.visibility_outlined),
                            onPressed: () => setState(() => _showPassword = !_showPassword),
                          ),
                        ),
                        validator: (v) {
                          final s = v ?? '';
                          if (s.isEmpty) return 'Informe a senha';
                          if (register && s.length < 8) return 'A senha precisa ter pelo menos 8 caracteres';
                          return null;
                        },
                      ),
                      if (register) ...[
                        const SizedBox(height: 12),
                        TextFormField(
                          controller: _invite,
                          autocorrect: false,
                          textInputAction: TextInputAction.done,
                          onFieldSubmitted: (_) => _submit(),
                          decoration: const InputDecoration(
                            labelText: 'Código de convite (opcional)',
                            prefixIcon: Icon(Icons.confirmation_number_outlined),
                          ),
                        ),
                      ],
                      if (_error != null) ...[
                        const SizedBox(height: 16),
                        _Banner(icon: Icons.error_outline, text: _error!, color: t.colorScheme.errorContainer),
                      ],
                      const SizedBox(height: 24),
                      FilledButton(
                        onPressed: _busy ? null : _submit,
                        child: _busy
                            ? const SizedBox.square(dimension: 22, child: CircularProgressIndicator(strokeWidth: 2.5))
                            : Text(register ? 'Criar conta' : 'Entrar'),
                      ),
                      if (relogin) ...[
                        const SizedBox(height: 8),
                        TextButton(
                          onPressed: _busy ? null : _leave,
                          child: const Text('Continuar sem sincronizar'),
                        ),
                      ],
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
    if (!relogin) return screen;
    // Back from the re-login screen returns to the app instead of closing it.
    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _leave();
      },
      child: screen,
    );
  }
}

class _Brand extends StatelessWidget {
  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    return Column(
      children: [
        Container(
          width: 72,
          height: 72,
          decoration: BoxDecoration(color: t.colorScheme.primary, borderRadius: BorderRadius.circular(22)),
          child: Icon(Icons.menu_book_rounded, size: 40, color: t.colorScheme.onPrimary),
        ),
        const SizedBox(height: 16),
        Text('Sorvil', style: t.textTheme.displaySmall),
        const SizedBox(height: 4),
        Text(
          'Seu diário de leitura, no seu servidor.',
          style: t.textTheme.bodyLarge?.copyWith(color: t.colorScheme.onSurfaceVariant),
          textAlign: TextAlign.center,
        ),
      ],
    );
  }
}

class _Banner extends StatelessWidget {
  const _Banner({required this.icon, required this.text, required this.color});
  final IconData icon;
  final String text;
  final Color color;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.all(12),
    decoration: BoxDecoration(color: color, borderRadius: BorderRadius.circular(14)),
    child: Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Icon(icon, size: 20),
        const SizedBox(width: 10),
        Expanded(child: Text(text)),
      ],
    ),
  );
}
