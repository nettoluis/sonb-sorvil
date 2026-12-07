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
    account = DioAccountApi(dio);
    sync = DioSyncApi(dio);
    catalog = DioCatalogApi(dio);
  }

  late final Dio dio;
  late final AuthApi auth;
  late final AccountApi account;
  late final SyncApi sync;
  late final CatalogApi catalog;
}

/// What another address says about the current account ("Mudar endereço do
/// servidor"): see [probeServer].
class ServerProbe {
  const ServerProbe(this.baseUrl, this.user, this.session);

  /// The normalized address.
  final String baseUrl;

  /// Who the current tokens belong to there; null if that server rejected them.
  final ApiUser? user;

  /// The tokens as they are now (rotated if a refresh happened there: the old
  /// refresh token is then revoked and must not be used again).
  final StoredSession session;
}

/// Checks [rawUrl] with `/health`, then `/v1/me` with the tokens of [session]
/// (refreshing them there if needed). Works on a scratch copy of the session:
/// nothing done there (rotation, rejection) touches the real one. Throws
/// [ApiException] for an invalid or unreachable address.
Future<ServerProbe> probeServer(String rawUrl, StoredSession session, {HttpClientAdapter? adapter}) async {
  final base = normalizeServerUrl(rawUrl);
  if (base == null) throw const ApiException(ApiErrorKind.badUrl);
  await checkHealth(base, adapter: adapter);
  final scratch = SessionHolder(MemoryTokenStore(), session.withServer(base));
  final client = ApiClient(baseUrl: base, session: scratch, adapter: adapter);
  try {
    final user = await client.account.me();
    return ServerProbe(base, user, scratch.current!);
  } on ApiException catch (e) {
    if (e.kind == ApiErrorKind.unauthorized) return ServerProbe(base, null, scratch.current ?? session);
    rethrow;
  }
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
