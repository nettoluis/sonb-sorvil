import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:path_provider/path_provider.dart';

/// E-book files kept on this device: `<app documents>/ebooks/<sha256>.<ext>`.
/// Files are never synced; `user_books.ebook_hash` says which file a book uses.
class EbookStore {
  EbookStore({Future<Directory> Function()? baseDir}) : _baseDir = baseDir ?? getApplicationDocumentsDirectory;

  static const extensions = ['epub', 'mobi', 'azw3', 'azw'];

  final Future<Directory> Function() _baseDir;
  Directory? _dir;

  /// Lower-case extension of [name] when it is an accepted e-book type.
  static String? acceptedExtension(String name) {
    final dot = name.lastIndexOf('.');
    if (dot < 0 || dot == name.length - 1) return null;
    final ext = name.substring(dot + 1).toLowerCase();
    return extensions.contains(ext) ? ext : null;
  }

  Future<Directory> dir() async {
    final have = _dir;
    if (have != null) return have;
    final d = Directory('${(await _baseDir()).path}/ebooks');
    await d.create(recursive: true);
    return _dir = d;
  }

  /// Path of the stored file for [hash], or null when it is not on this device.
  Future<String?> pathFor(String hash) async {
    if (!RegExp(r'^[0-9a-f]{64}$').hasMatch(hash)) return null;
    try {
      final d = await dir();
      for (final ext in extensions) {
        final f = File('${d.path}/$hash.$ext');
        if (await f.exists()) return f.path;
      }
    } catch (e) {
      debugPrint('ebook store: $e');
    }
    return null;
  }

  /// Copies [source] into the store as `<hash>.<ext>` (skipped when present).
  /// Returns the stored path and whether it was already there.
  Future<({String path, bool existed})> put(String source, String hash, String ext) async {
    final d = await dir();
    final dest = File('${d.path}/$hash.$ext');
    if (await dest.exists()) return (path: dest.path, existed: true);
    final tmp = File('${dest.path}.${Random().nextInt(1 << 32)}.part');
    try {
      await File(source).copy(tmp.path);
      await tmp.rename(dest.path);
    } catch (_) {
      if (await tmp.exists()) await tmp.delete();
      rethrow;
    }
    return (path: dest.path, existed: false);
  }

  /// Writes a picked file that has no local path (content stream) to a
  /// temporary file inside the store.
  Future<File> spool(Stream<List<int>> bytes) async {
    final d = await dir();
    final tmp = File('${d.path}/import-${DateTime.now().microsecondsSinceEpoch}.part');
    final sink = tmp.openWrite();
    try {
      await sink.addStream(bytes);
    } finally {
      await sink.close();
    }
    return tmp;
  }

  Future<void> delete(String path) async {
    try {
      final f = File(path);
      if (await f.exists()) await f.delete();
    } catch (e) {
      debugPrint('ebook store: $e');
    }
  }
}
