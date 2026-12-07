// End-to-end check on the host: the real Rust bridge (host build of app/rust)
// opens the sample books, the Dart side maps the DTOs and the paginator lays out
// real chapters. Skipped unless both are available:
//   (cd rust && cargo build) && SORVIL_SAMPLES=/path/to/.samples flutter test test/features/reader/real_books_test.dart
import 'dart:io';

import 'package:flutter/painting.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sorvil/features/reader/ebook_engine.dart';
import 'package:sorvil/features/reader/frb_ebook_engine.dart';
import 'package:sorvil/features/reader/paginator.dart';
import 'package:sorvil/features/reader/reader_controller.dart';
import 'package:sorvil/src/rust/frb_generated.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final samples = Platform.environment['SORVIL_SAMPLES'];
  final lib = Platform.environment['SORVIL_BRIDGE_LIB'] ?? 'rust/target/debug/librust_lib_sorvil.so';
  final skip = (samples == null || !File(lib).existsSync())
      ? 'needs SORVIL_SAMPLES and the host bridge library ($lib)'
      : null;

  setUpAll(() async {
    if (skip == null) await RustLib.init(externalLibrary: ExternalLibrary.open(lib));
  });

  test('real books: bridge -> Dart model -> paginator, no text lost, no overflow', () async {
    const engine = FrbEbookEngine();
    final files = [
      for (final sub in ['gutenberg', 'calibre'])
        ...Directory('$samples/$sub').listSync().whereType<File>().map((f) => f.path),
    ]..sort();
    expect(files, isNotEmpty);
    final formats = <String, int>{};
    const spec = LayoutSpec(pageSize: Size(340, 560), fontSize: 18, lineHeight: 1.5);
    for (final path in files) {
      final hash = await engine.contentHash(path);
      expect(hash, matches(RegExp(r'^[0-9a-f]{64}$')));
      final EbookDocument doc;
      try {
        doc = await engine.open(path);
      } on EbookException catch (e) {
        // KF8 until the engine supports it; anything else is a failure.
        expect(e.code, 'unsupported_format', reason: path);
        expect(e.message, 'Formato ainda não suportado.');
        continue;
      }
      final info = doc.info;
      formats[info.format] = (formats[info.format] ?? 0) + 1;
      final counts = await doc.sectionCharCounts();
      expect(counts, hasLength(info.sectionCount));
      var pages = 0;
      var images = 0;
      // All sections of EPUBs, a sample of the others (time).
      final which = info.format == 'epub'
          ? List.generate(info.sectionCount, (i) => i)
          : {0, 1, 2, info.sectionCount ~/ 2, info.sectionCount - 1}.where((i) => i < info.sectionCount);
      for (final i in which) {
        final s = await doc.section(i);
        expect(s.charCount, counts[i], reason: '$path §$i');
        expect(s.blocks.fold<int>(0, (n, b) => n + b.charCount), s.charCount, reason: '$path §$i');
        final sizes = <String, Size>{};
        for (final b in s.blocks.where((b) => b.kind == BlockKind.image)) {
          final bytes = await doc.resource(b.resourceId);
          final size = await decodeImageSize(bytes);
          if (size != null) {
            sizes[b.resourceId] = size;
            images++;
          }
        }
        final result = const Paginator(spec).paginate(s, imageSizes: sizes);
        final text = <int, StringBuffer>{};
        for (final p in result.pages) {
          expect(p.bottom, lessThanOrEqualTo(spec.height + 0.01), reason: '$path §$i p${p.index}');
          for (final sl in p.slices) {
            final buf = text.putIfAbsent(sl.block, StringBuffer.new);
            expect(sl.start, buf.length, reason: '$path §$i block ${sl.block}');
            buf.write(sl.text);
          }
        }
        for (var b = 0; b < s.blocks.length; b++) {
          final block = s.blocks[b];
          if (block.isText && block.charCount > 0) {
            expect(text[b]?.toString(), block.plainText, reason: '$path §$i block $b');
          }
        }
        pages += result.length;
        result.dispose();
      }
      // ignore: avoid_print
      print('${info.format} "${info.title}" ${info.sectionCount} sections, ${info.toc.length} toc, '
          '$pages pages in ${which.length} sections, $images images');
      doc.dispose();
    }
    expect(formats['epub'], greaterThanOrEqualTo(1));
    expect(formats['mobi6'], greaterThanOrEqualTo(1));
  }, skip: skip, timeout: const Timeout(Duration(minutes: 10)));
}
