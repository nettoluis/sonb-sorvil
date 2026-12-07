import 'dart:async';

import 'package:dio/dio.dart';

import '../auth/session.dart';
import 'models.dart';

/// Adds the bearer token and, on 401, refreshes it **once** for all concurrent
/// failures (single-flight), then retries each request with the new token.
///
/// Refresh tokens rotate and reusing a revoked one revokes the whole family, so a
/// second refresh with a stale token would end the session: every decision here is
/// taken synchronously against [SessionHolder.current]. A rejected refresh flags
/// the session as expired (re-login needed); network errors never touch it.
class AuthInterceptor extends Interceptor {
  AuthInterceptor({required this.session, required this.refreshDio, this.onSessionExpired});

  final SessionHolder session;

  /// Plain dio (no interceptors) for `/v1/auth/refresh`.
  final Dio refreshDio;
  final Future<void> Function()? onSessionExpired;
  late Dio _dio;
  Future<String?>? _refreshing;

  static const _retried = 'sorvil_retried';

  /// The [StoredSession] a request was sent with: a 401 is only retried for the
  /// same account (never with the tokens of whoever logged in meanwhile).
  static const _sentWith = 'sorvil_session';

  void attach(Dio dio) => _dio = dio;

  @override
  void onRequest(RequestOptions options, RequestInterceptorHandler handler) {
    // A retry keeps the token chosen for it in [onError].
    if (options.extra[_retried] == true) return handler.next(options);
    final s = session.current;
    if (s != null) {
      options.headers['Authorization'] = 'Bearer ${s.accessToken}';
      options.extra[_sentWith] ??= s;
    }
    handler.next(options);
  }

  @override
  Future<void> onError(DioException err, ErrorInterceptorHandler handler) async {
    final opts = err.requestOptions;
    if (err.response?.statusCode != 401 || opts.extra[_retried] == true || !_isExpiredAccess(err)) {
      return handler.next(err);
    }
    try {
      final token = await _freshToken(
        opts.extra[_sentWith] as StoredSession?,
        opts.headers['Authorization'] as String?,
      );
      if (token == null) return handler.next(err); // session is gone
      final retry = opts.copyWith(
        headers: {...opts.headers, 'Authorization': 'Bearer $token'},
        extra: {...opts.extra, _retried: true},
      );
      handler.resolve(await _dio.fetch<dynamic>(retry));
    } on DioException catch (e) {
      handler.next(e);
    } catch (e) {
      handler.next(DioException(requestOptions: opts, error: e));
    }
  }

  /// Only `401 unauthorized` (or a 401 without a code) means "access token expired";
  /// other 401 codes such as `invalid_credentials` are real answers.
  static bool _isExpiredAccess(DioException err) {
    final data = err.response?.data;
    final code = (data is Map && data['error'] is Map) ? (data['error'] as Map)['code'] : null;
    return code == null || code == 'unauthorized';
  }

  /// The token to retry with: the current one if someone already refreshed after
  /// this request was sent, otherwise the result of the (shared) refresh. Null
  /// when the session is gone or now belongs to another account.
  Future<String?> _freshToken(StoredSession? sentWith, String? sentAuthorization) {
    final current = session.current;
    if (current == null || current.expired || sentWith == null || current.user.id != sentWith.user.id) {
      return Future.value(null); // gone, waiting for a re-login, or someone else's
    }
    if (sentAuthorization != 'Bearer ${current.accessToken}') {
      return Future.value(current.accessToken);
    }
    return _refreshing ??= _refresh(current).whenComplete(() => _refreshing = null);
  }

  Future<String?> _refresh(StoredSession current) async {
    try {
      final r = await refreshDio.post<Map<String, dynamic>>(
        '/v1/auth/refresh',
        data: {'refresh_token': current.refreshToken},
      );
      final auth = AuthResponse.fromJson(r.data!);
      if (await session.replaceIf(current, current.withTokens(auth))) return auth.accessToken;
      // Logged out (or in again) while refreshing: drop the rotated tokens. A
      // fresh login of the same account may still serve this request.
      final now = session.current;
      return now != null && now.user.id == current.user.id ? now.accessToken : null;
    } on DioException catch (e) {
      final status = e.response?.statusCode;
      if (status == 401 || status == 400 || status == 403) {
        // `invalid_refresh_token` (expired, revoked or reused): flag the session
        // for a re-login, unless it was already replaced. Not a logout: the app
        // stays usable offline and keeps the local data.
        if (await session.replaceIf(current, current.markExpired())) await onSessionExpired?.call();
        return null;
      }
      rethrow; // offline/timeout: keep the session, fail this request
    }
  }
}
