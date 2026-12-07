import 'dart:io' show SocketException;

import 'package:dio/dio.dart';

import 'models.dart';

/// Converts a dio failure into an [ApiException] carrying the server error code.
ApiException mapDioError(DioException e) {
  switch (e.type) {
    case DioExceptionType.connectionTimeout:
    case DioExceptionType.sendTimeout:
    case DioExceptionType.receiveTimeout:
    case DioExceptionType.transformTimeout:
      return const ApiException(ApiErrorKind.timeout);
    case DioExceptionType.cancel:
      return const ApiException(ApiErrorKind.cancelled);
    case DioExceptionType.badCertificate:
      return ApiException(ApiErrorKind.network, message: e.message);
    case DioExceptionType.connectionError:
      final text = '${e.error ?? ''} ${e.message ?? ''}';
      if (_isRefused(e.error, text)) {
        return ApiException(ApiErrorKind.refused, message: e.message);
      }
      if (_isUnreachable(e.error, text)) {
        return ApiException(ApiErrorKind.unreachable, message: e.message);
      }
      if (text.contains('Failed host lookup')) {
        return ApiException(ApiErrorKind.badUrl, message: e.message);
      }
      return ApiException(ApiErrorKind.network, message: e.message);
    case DioExceptionType.badResponse:
      final status = e.response?.statusCode;
      final data = e.response?.data;
      String? code;
      String? message;
      if (data is Map && data['error'] is Map) {
        code = (data['error'] as Map)['code'] as String?;
        message = (data['error'] as Map)['message'] as String?;
      }
      return ApiException(
        status == 401 ? ApiErrorKind.unauthorized : ApiErrorKind.server,
        status: status,
        code: code ?? (status == 429 ? 'rate_limited' : null),
        message: message,
      );
    case DioExceptionType.unknown:
      if (e.error is FormatException) return const ApiException(ApiErrorKind.notSorvil);
      final text = '${e.error ?? ''}';
      if (_isRefused(e.error, text)) return const ApiException(ApiErrorKind.refused);
      if (_isUnreachable(e.error, text)) return const ApiException(ApiErrorKind.unreachable);
      return ApiException(ApiErrorKind.network, message: e.message);
  }
}

// errno values: Linux/Android first, then macOS/iOS.
const _econnrefused = {111, 61};
const _ehostunreach = {113, 65};

int? _errno(Object? error) => error is SocketException ? error.osError?.errorCode : null;

bool _isRefused(Object? error, String text) =>
    _econnrefused.contains(_errno(error)) || text.contains('Connection refused');

/// firewalld's default REJECT (ICMP host-prohibited) and a wrong/stale LAN IP
/// both surface as "No route to host".
bool _isUnreachable(Object? error, String text) =>
    _ehostunreach.contains(_errno(error)) || text.contains('No route to host');

/// Runs [call], mapping dio failures and malformed responses to [ApiException].
Future<T> guardApi<T>(Future<T> Function() call) async {
  try {
    return await call();
  } on DioException catch (e) {
    throw mapDioError(e);
  } on TypeError {
    throw const ApiException(ApiErrorKind.notSorvil);
  } on FormatException {
    throw const ApiException(ApiErrorKind.notSorvil);
  }
}

const _codeMessages = {
  'invalid_credentials': 'E-mail ou senha incorretos.',
  'email_taken': 'Já existe uma conta com esse e-mail.',
  'invalid_invite': 'Código de convite inválido.',
  'rate_limited': 'Muitas tentativas. Aguarde um minuto e tente de novo.',
  'too_many_requests': 'Muitas tentativas. Aguarde um minuto e tente de novo.',
  'invalid_isbn': 'ISBN inválido.',
  'not_found': 'Não encontrado.',
  'weak_password': 'A senha precisa ter pelo menos 8 caracteres.',
  'invalid_email': 'E-mail inválido.',
  'invalid_display_name': 'Informe um nome válido.',
  'unauthorized': 'Sua sessão expirou. Entre novamente.',
  'invalid_refresh_token': 'Sua sessão expirou. Entre novamente.',
  'too_many_rows': 'Envio grande demais para o servidor.',
  'payload_too_large': 'Envio grande demais para o servidor.',
  'invalid_request': 'O servidor recusou a requisição (dados incompletos).',
};

/// pt-BR text for a sync conflict reason stored in `sync_error`.
String describeSyncReason(String reason) => switch (reason) {
  'missing_book' => 'o livro não existe no servidor',
  'invalid_isbn' => 'ISBN inválido',
  'isbn_exists' => 'já existe outro livro com esse ISBN',
  'bad_id' => 'identificador do livro não confere com o ISBN',
  'forbidden' => 'sem permissão (registro de outra pessoa)',
  _ => reason,
};

const _firewallHint =
    'Confira o IP do computador (ele pode mudar quando o roteador reinicia) e se o firewall '
    'dele libera a porta 8080.';

/// pt-BR message for any error shown to the user.
String describeError(Object error) {
  if (error is! ApiException) return 'Algo deu errado: $error';
  switch (error.kind) {
    case ApiErrorKind.badUrl:
      return 'Endereço inválido ou não encontrado. Use algo como http://192.168.0.10:8080.';
    case ApiErrorKind.timeout:
      return 'O servidor não respondeu a tempo. Confira o endereço e se o servidor está '
          'ligado e na mesma rede Wi-Fi.';
    case ApiErrorKind.refused:
      return 'Conexão recusada: nada respondeu nessa porta. Confira se o servidor está rodando. '
          '$_firewallHint';
    case ApiErrorKind.unreachable:
      return 'Servidor inacessível nesse endereço. $_firewallHint';
    case ApiErrorKind.network:
      return 'Sem conexão com o servidor. Confira a rede Wi-Fi e o endereço.';
    case ApiErrorKind.notSorvil:
      return 'Esse endereço respondeu, mas não é um servidor Sorvil.';
    case ApiErrorKind.cancelled:
      return 'Operação cancelada.';
    case ApiErrorKind.unauthorized:
    case ApiErrorKind.server:
      final byCode = _codeMessages[error.code];
      if (byCode != null) return byCode;
      if (error.message != null && error.message!.isNotEmpty) return error.message!;
      if (error.kind == ApiErrorKind.unauthorized) return _codeMessages['unauthorized']!;
      return 'Erro no servidor (código ${error.status ?? '?'}).';
  }
}
