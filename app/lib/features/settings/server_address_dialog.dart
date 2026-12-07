import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/auth_controller.dart';
import '../../app/providers.dart';
import '../../core/api/errors.dart';

typedef ServerAddressResult = ({ServerChange result, String baseUrl});

/// "Mudar endereço do servidor" (the PC's IP changed): checks the new address
/// for the same account. Pops with the outcome, or null when cancelled.
class ServerAddressDialog extends ConsumerStatefulWidget {
  const ServerAddressDialog({super.key, required this.current});

  final String current;

  @override
  ConsumerState<ServerAddressDialog> createState() => _ServerAddressDialogState();
}

class _ServerAddressDialogState extends ConsumerState<ServerAddressDialog> {
  late final _url = TextEditingController(text: widget.current);
  bool _busy = false;
  String? _error;

  @override
  void dispose() {
    _url.dispose();
    super.dispose();
  }

  Future<void> _check() async {
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final r = await ref.read(authControllerProvider.notifier).changeServerAddress(_url.text);
      if (mounted) Navigator.pop<ServerAddressResult>(context, r);
    } catch (e) {
      if (mounted) setState(() => _error = describeError(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: const Text('Mudar endereço do servidor'),
    content: Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const Text(
          'Use quando o IP do computador mudou. Se for a mesma conta, a sessão e os dados '
          'deste aparelho são mantidos.',
        ),
        const SizedBox(height: 12),
        TextField(
          controller: _url,
          autofocus: true,
          keyboardType: TextInputType.url,
          autocorrect: false,
          onSubmitted: (_) => _busy ? null : _check(),
          decoration: InputDecoration(
            labelText: 'Novo endereço',
            hintText: 'http://192.168.0.10:8080',
            errorText: _error,
            errorMaxLines: 5,
          ),
        ),
      ],
    ),
    actions: [
      TextButton(onPressed: _busy ? null : () => Navigator.pop(context), child: const Text('Cancelar')),
      FilledButton(
        onPressed: _busy ? null : _check,
        child: _busy
            ? const SizedBox.square(dimension: 18, child: CircularProgressIndicator(strokeWidth: 2))
            : const Text('Verificar e salvar'),
      ),
    ],
  );
}
