/// Draws one [ReaderPage]: the paginator's own painters, clipped to each slice's
/// lines, plus images, list markers, quote bars and rules.
library;

import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

import 'paginator.dart';
import 'reader_settings.dart';

class ReaderPageView extends StatelessWidget {
  const ReaderPageView({
    super.key,
    required this.page,
    required this.size,
    required this.palette,
    required this.loadImage,
  });

  final ReaderPage page;

  /// The content box the page was laid out for.
  final Size size;
  final ReaderPalette palette;
  final Future<Uint8List?> Function(String resourceId) loadImage;

  @override
  Widget build(BuildContext context) {
    final dpr = MediaQuery.devicePixelRatioOf(context);
    return Semantics(
      container: true,
      label: page.text,
      child: SizedBox.fromSize(
        size: size,
        child: Stack(
          clipBehavior: Clip.hardEdge,
          children: [
            Positioned.fill(
              child: RepaintBoundary(
                child: CustomPaint(painter: PagePainter(page: page, palette: palette)),
              ),
            ),
            for (final item in page.items.whereType<ImageItem>())
              Positioned.fromRect(
                rect: item.rect,
                child: _PageImage(item: item, palette: palette, dpr: dpr, load: loadImage),
              ),
          ],
        ),
      ),
    );
  }
}

class PagePainter extends CustomPainter {
  PagePainter({required this.page, required this.palette});

  final ReaderPage page;
  final ReaderPalette palette;

  @override
  void paint(Canvas canvas, Size size) {
    for (final item in page.items) {
      switch (item) {
        case TextSlice():
          final l = item.layout;
          canvas.save();
          // Exactly the slice's lines; generous horizontally for italic overhang.
          canvas.clipRect(Rect.fromLTRB(-16, item.top, size.width + 16, item.bottom));
          l.painter.paint(canvas, Offset(l.dx, item.top - item.srcTop));
          canvas.restore();
          if (item.start == 0 && l.marker != null) {
            final m = l.marker!;
            final firstLineTop = item.top;
            m.paint(canvas, Offset(l.markerRight - m.width, firstLineTop + (l.lineBottom(0) - l.lineTop(0) - m.height) / 2));
          }
          if (l.quoteBar) {
            final x = l.dx / 3;
            canvas.drawRect(
              Rect.fromLTWH(x, item.top + 2, 3, item.height - 4),
              Paint()..color = palette.muted.withValues(alpha: 0.45),
            );
          }
        case RuleItem():
          final y = item.top + item.height / 2;
          final w = size.width * 0.3;
          canvas.drawLine(
            Offset((size.width - w) / 2, y),
            Offset((size.width + w) / 2, y),
            Paint()
              ..color = palette.muted.withValues(alpha: 0.6)
              ..strokeWidth = 1,
          );
        case ImageItem():
          break; // widgets (decoded at display size)
      }
    }
  }

  @override
  bool shouldRepaint(PagePainter old) => old.page != page || old.palette != palette;
}

/// Link under [local] (content-box coordinates), with a small touch slop.
String? linkAtPoint(ReaderPage page, Offset local) {
  for (final s in page.slices) {
    if (local.dy < s.top - 6 || local.dy > s.bottom + 6) continue;
    final l = s.layout;
    final inBlock = Offset(local.dx - l.dx, local.dy - s.top + s.srcTop);
    final pos = l.painter.getPositionForOffset(inBlock).offset;
    for (final o in [pos, pos - 1]) {
      if (o < s.start || o >= s.end) continue;
      final link = l.linkAt(o);
      if (link == null) continue;
      // Confirm the finger is on the link's glyphs, not on blank space nearby.
      final boxes = l.painter.getBoxesForSelection(TextSelection(baseOffset: o, extentOffset: o + 1));
      if (boxes.any((b) => b.toRect().inflate(10).contains(inBlock))) return link;
    }
  }
  return null;
}

class _PageImage extends StatelessWidget {
  const _PageImage({required this.item, required this.palette, required this.dpr, required this.load});

  final ImageItem item;
  final ReaderPalette palette;
  final double dpr;
  final Future<Uint8List?> Function(String id) load;

  Widget _placeholder() => Container(
    decoration: BoxDecoration(
      border: Border.all(color: palette.muted.withValues(alpha: 0.4)),
      borderRadius: BorderRadius.circular(6),
    ),
    alignment: Alignment.center,
    padding: const EdgeInsets.all(8),
    child: Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(Icons.broken_image_outlined, color: palette.muted, size: 20),
        if (item.alt != null && item.alt!.isNotEmpty) ...[
          const SizedBox(width: 8),
          Flexible(
            child: Text(
              item.alt!,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(color: palette.muted, fontStyle: FontStyle.italic, fontSize: 13),
            ),
          ),
        ],
      ],
    ),
  );

  @override
  Widget build(BuildContext context) {
    if (item.broken) return _placeholder();
    return FutureBuilder<Uint8List?>(
      future: load(item.resourceId),
      builder: (context, snap) {
        final bytes = snap.data;
        if (bytes == null) return snap.connectionState == ConnectionState.done ? _placeholder() : const SizedBox();
        return Image.memory(
          bytes,
          // Decode at display size, not at the (often huge) intrinsic size.
          cacheWidth: (item.rect.width * dpr).round().clamp(1, 4096),
          fit: BoxFit.contain,
          gaplessPlayback: true,
          semanticLabel: item.alt,
          errorBuilder: (_, _, _) => _placeholder(),
        );
      },
    );
  }
}
