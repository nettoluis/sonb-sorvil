import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../import/ebook_store.dart';
import 'ebook_engine.dart';
import 'frb_ebook_engine.dart';
import 'reader_settings.dart';

/// The Rust engine; widget/VM tests override it with a fake (the native library
/// is not loaded there).
final ebookEngineProvider = Provider<EbookEngine>((ref) => const FrbEbookEngine());

final ebookStoreProvider = Provider<EbookStore>((ref) => EbookStore());

final readerSettingsStoreProvider = Provider<ReaderSettingsStore>((ref) => FileReaderSettingsStore());

/// Path of the local file for an `ebook_hash`, or null when it is not on this
/// device. Invalidated after an import.
final ebookFileProvider = FutureProvider.family<String?, String>(
  (ref, hash) => ref.watch(ebookStoreProvider).pathFor(hash),
  retry: (_, _) => null,
);
