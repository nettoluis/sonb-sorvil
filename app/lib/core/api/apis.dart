/// Abstract API surfaces so the sync engine, auth and catalog flows can be tested
/// against fakes. Dio implementations live in `dio_apis.dart`.
library;

import 'models.dart';

abstract class AuthApi {
  Future<AuthResponse> login({required String email, required String password});

  Future<AuthResponse> register({
    required String email,
    required String password,
    required String displayName,
    String? inviteCode,
  });

  Future<AuthResponse> refresh(String refreshToken);

  Future<void> logout(String refreshToken);
}

abstract class AccountApi {
  /// `GET /v1/me`: who the current access token belongs to.
  Future<ApiUser> me();
}

abstract class SyncApi {
  Future<SyncResponse> sync(SyncRequest request);
}

abstract class CatalogApi {
  /// Server-side ISBN lookup; returns the book row, or null when not found (404).
  Future<JsonMap?> lookupIsbn(String isbn13);
}

class HealthInfo {
  const HealthInfo(this.version);
  final String version;
}
