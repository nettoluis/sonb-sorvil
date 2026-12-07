import 'package:dio/dio.dart';

import 'apis.dart';
import 'errors.dart';
import 'models.dart';

JsonMap _map(Object? data) {
  if (data is Map) return data.cast<String, dynamic>();
  throw const ApiException(ApiErrorKind.notSorvil);
}

class DioAuthApi implements AuthApi {
  DioAuthApi(this._dio);
  final Dio _dio;

  Future<AuthResponse> _post(String path, JsonMap body) => guardApi(() async {
    final r = await _dio.post<Object?>(path, data: body);
    return AuthResponse.fromJson(_map(r.data));
  });

  @override
  Future<AuthResponse> login({required String email, required String password}) =>
      _post('/v1/auth/login', {'email': email, 'password': password});

  @override
  Future<AuthResponse> register({
    required String email,
    required String password,
    required String displayName,
    String? inviteCode,
  }) => _post('/v1/auth/register', {
    'email': email,
    'password': password,
    'display_name': displayName,
    if (inviteCode != null && inviteCode.isNotEmpty) 'invite_code': inviteCode,
  });

  @override
  Future<AuthResponse> refresh(String refreshToken) =>
      _post('/v1/auth/refresh', {'refresh_token': refreshToken});

  @override
  Future<void> logout(String refreshToken) => guardApi(() async {
    await _dio.post<Object?>(
      '/v1/auth/logout',
      data: {'refresh_token': refreshToken},
      options: Options(receiveTimeout: const Duration(seconds: 5)),
    );
  });
}

class DioAccountApi implements AccountApi {
  DioAccountApi(this._dio);
  final Dio _dio;

  @override
  Future<ApiUser> me() => guardApi(() async {
    final r = await _dio.get<Object?>('/v1/me');
    return ApiUser.fromJson(_map(r.data));
  });
}

class DioSyncApi implements SyncApi {
  DioSyncApi(this._dio);
  final Dio _dio;

  @override
  Future<SyncResponse> sync(SyncRequest request) => guardApi(() async {
    final r = await _dio.post<Object?>('/v1/sync', data: request.toJson());
    return SyncResponse.fromJson(_map(r.data));
  });
}

class DioCatalogApi implements CatalogApi {
  DioCatalogApi(this._dio);
  final Dio _dio;

  @override
  Future<JsonMap?> lookupIsbn(String isbn13) async {
    try {
      return await guardApi(() async {
        final r = await _dio.get<Object?>('/v1/isbn/$isbn13');
        return _map(r.data);
      });
    } on ApiException catch (e) {
      // 404 also covers "every provider failed or timed out": offer the manual form.
      if (e.status == 404) return null;
      rethrow;
    }
  }
}
