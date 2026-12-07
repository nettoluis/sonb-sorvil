import 'package:dio/dio.dart';

import '../auth/session.dart';
import 'apis.dart';
import 'auth_interceptor.dart';
import 'dio_apis.dart';
import 'errors.dart';
import 'models.dart';

const connectTimeout = Duration(seconds: 5);
const receiveTimeout = Duration(seconds: 20);

/// Normalizes what the user typed in "Servidor": trims, adds `http://` when no
/// scheme is given and drops trailing slashes. Returns null if it is not a URL.
String? normalizeServerUrl(String raw) {
  var s = raw.trim();
  if (s.isEmpty) return null;
  if (!s.contains('://')) s = 'http://$s';
  while (s.endsWith('/')) {
    s = s.substring(0, s.length - 1);
  }
  final uri = Uri.tryParse(s);
  if (uri == null || !(uri.scheme == 'http' || uri.scheme == 'https') || uri.host.isEmpty) return null;
  if (uri.hasQuery || uri.hasFragment) return null;
  return s;
}

BaseOptions apiOptions(String baseUrl, {Duration receive = receiveTimeout}) => BaseOptions(
  baseUrl: baseUrl,
  connectTimeout: connectTimeout,
  receiveTimeout: receive,
  sendTimeout: receive,
  contentType: Headers.jsonContentType,
  responseType: ResponseType.json,
  headers: {'Accept': 'application/json'},
);

/// Authenticated client for one server: dio with the refresh interceptor, plus the
/// typed APIs. Pure Dart (usable from VM tests against a real server).
class ApiClient {
  ApiClient({
    required String baseUrl,
    required SessionHolder session,
    HttpClientAdapter? adapter,
    Future<void> Function()? onSessionExpired,
  }) {
    dio = Dio(apiOptions(baseUrl));
    final refreshDio = Dio(apiOptions(baseUrl));
    if (adapter != null) {
      dio.httpClientAdapter = adapter;
      refreshDio.httpClientAdapter = adapter;
    }
    dio.interceptors.add(
      AuthInterceptor(session: session, refreshDio: refreshDio, onSessionExpired: onSessionExpired)
        ..attach(dio),
    );
    auth = DioAuthApi(dio);
    sync = DioSyncApi(dio);
    catalog = DioCatalogApi(dio);
  }

  late final Dio dio;
  late final AuthApi auth;
  late final SyncApi sync;
  late final CatalogApi catalog;
}

/// Unauthenticated auth API for the login screen (any server URL).
AuthApi publicAuthApi(String baseUrl, {HttpClientAdapter? adapter}) {
  final dio = Dio(apiOptions(baseUrl));
  if (adapter != null) dio.httpClientAdapter = adapter;
  return DioAuthApi(dio);
}

/// "Testar conexão": GET /health with short timeouts; throws [ApiException].
Future<HealthInfo> checkHealth(String rawUrl, {HttpClientAdapter? adapter}) async {
  final base = normalizeServerUrl(rawUrl);
  if (base == null) throw const ApiException(ApiErrorKind.badUrl);
  final dio = Dio(apiOptions(base, receive: const Duration(seconds: 5)));
  if (adapter != null) dio.httpClientAdapter = adapter;
  try {
    final r = await dio.get<Object?>('/health');
    final data = r.data;
    if (data is Map && data['ok'] == true) {
      return HealthInfo((data['version'] ?? '?').toString());
    }
    throw const ApiException(ApiErrorKind.notSorvil);
  } on DioException catch (e) {
    final mapped = mapDioError(e);
    // Anything that answers HTTP but not like Sorvil (404 page, router UI...).
    if (mapped.kind == ApiErrorKind.server || mapped.kind == ApiErrorKind.unauthorized) {
      throw ApiException(ApiErrorKind.notSorvil, status: mapped.status);
    }
    throw mapped;
  }
}
