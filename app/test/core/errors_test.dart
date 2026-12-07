import 'dart:io';

import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/core/api/errors.dart';
import 'package:sorvil/core/api/models.dart';

DioException connectionError(Object error, {DioExceptionType type = DioExceptionType.connectionError}) =>
    DioException(
      requestOptions: RequestOptions(path: '/health', baseUrl: 'http://192.168.0.10:8080'),
      type: type,
      error: error,
      message: 'The connection errored: $error',
    );

void main() {
  test('no_route_to_host_maps_to_unreachable_hint', () {
    // firewalld's default REJECT answers with ICMP host-prohibited: EHOSTUNREACH (113).
    final noRoute = SocketException(
      'Connection failed',
      osError: const OSError('No route to host', 113),
      address: InternetAddress('192.168.0.10'),
      port: 8080,
    );
    final refused = SocketException(
      'Connection refused',
      osError: const OSError('Connection refused', 111),
      address: InternetAddress('192.168.0.10'),
      port: 8080,
    );

    for (final type in [DioExceptionType.connectionError, DioExceptionType.unknown]) {
      final e = mapDioError(connectionError(noRoute, type: type));
      expect(e.kind, ApiErrorKind.unreachable, reason: '$type');
      expect(e.isOffline, isTrue, reason: 'an unreachable server is "offline" for the sync status');
      final text = describeError(e);
      expect(text, contains('IP'));
      expect(text, contains('8080'));
      expect(text, contains('firewall'));
    }
    // Only the errno, as some platforms word the message differently.
    expect(
      mapDioError(connectionError(const SocketException('x', osError: OSError('', 113)))).kind,
      ApiErrorKind.unreachable,
    );

    // "Connection refused" keeps its kind and gets the same firewall/IP hint.
    final r = mapDioError(connectionError(refused));
    expect(r.kind, ApiErrorKind.refused);
    expect(describeError(r), contains('8080'));
    expect(describeError(r), contains('IP'));

    // Anything else stays generic.
    expect(mapDioError(connectionError(const SocketException('Network is down'))).kind, ApiErrorKind.network);
  });
}
