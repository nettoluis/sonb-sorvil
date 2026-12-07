import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../app/theme.dart';
import '../core/dates.dart';
import '../domain/streak.dart';

// ------------------------------------------------------------------ goal ring

class GoalRing extends StatelessWidget {
  const GoalRing({super.key, required this.progress, this.size = 112});

  final GoalProgress progress;
  final double size;

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    return Semantics(
      label: 'Hoje: ${progress.pages} de ${progress.goal} páginas',
      child: SizedBox.square(
        dimension: size,
        child: CustomPaint(
          painter: _RingPainter(
            fraction: progress.fraction.clamp(0.0, 1.0),
            track: t.colorScheme.surfaceContainerHighest,
            fill: t.colorScheme.primary,
          ),
          child: Center(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text('${progress.pages}', style: t.textTheme.headlineMedium?.copyWith(height: 1)),
                const SizedBox(height: 2),
                Text(
                  progress.reached ? 'meta batida' : 'de ${progress.goal} pág.',
                  style: t.textTheme.labelSmall?.copyWith(color: t.colorScheme.onSurfaceVariant),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _RingPainter extends CustomPainter {
  _RingPainter({required this.fraction, required this.track, required this.fill});
  final double fraction;
  final Color track;
  final Color fill;

  @override
  void paint(Canvas canvas, Size size) {
    const stroke = 10.0;
    final rect = Offset.zero & size;
    final r = rect.deflate(stroke / 2);
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = stroke
      ..strokeCap = StrokeCap.round;
    canvas.drawArc(r, 0, math.pi * 2, false, paint..color = track);
    if (fraction > 0) {
      canvas.drawArc(r, -math.pi / 2, math.pi * 2 * fraction, false, paint..color = fill);
    }
  }

  @override
  bool shouldRepaint(_RingPainter old) => old.fraction != fraction || old.track != track || old.fill != fill;
}

// ------------------------------------------------------------------ heatmap

/// Intensity level 0..4 of a day relative to the daily goal.
int heatLevel(int pages, int goal) {
  if (pages <= 0) return 0;
  final g = goal <= 0 ? 20 : goal;
  if (pages < g / 2) return 1;
  if (pages < g) return 2;
  if (pages < g * 2) return 3;
  return 4;
}

/// 12-week reading heatmap (Monday-first columns). Tap a cell to read its value.
class ReadingHeatmap extends StatefulWidget {
  const ReadingHeatmap({super.key, required this.days, required this.goal});

  final List<HeatDay> days;
  final int goal;

  @override
  State<ReadingHeatmap> createState() => _ReadingHeatmapState();
}

class _ReadingHeatmapState extends State<ReadingHeatmap> {
  int? _selected;

  static const _labelW = 18.0;
  static const _monthH = 16.0;
  static const _gap = 3.0;

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    final weeks = widget.days.length ~/ 7;
    final ramp = SorvilColors.heat(t.brightness);
    final selected = _selected == null ? null : widget.days[_selected!];
    return LayoutBuilder(
      builder: (context, c) {
        final cell = math.min(22.0, (c.maxWidth - _labelW - _gap * (weeks - 1)) / weeks);
        final height = _monthH + cell * 7 + _gap * 6;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            GestureDetector(
              onTapUp: (d) {
                final col = ((d.localPosition.dx - _labelW) / (cell + _gap)).floor();
                final row = ((d.localPosition.dy - _monthH) / (cell + _gap)).floor();
                if (col < 0 || col >= weeks || row < 0 || row > 6) return;
                final i = col * 7 + row;
                if (widget.days[i].isFuture) return;
                setState(() => _selected = _selected == i ? null : i);
              },
              child: Semantics(
                label: 'Mapa de leitura das últimas $weeks semanas',
                child: CustomPaint(
                  size: Size(_labelW + weeks * cell + (weeks - 1) * _gap, height),
                  painter: _HeatPainter(
                    days: widget.days,
                    goal: widget.goal,
                    cell: cell,
                    ramp: ramp,
                    empty: t.colorScheme.surfaceContainerHighest,
                    ring: t.colorScheme.onSurface,
                    labelStyle: t.textTheme.labelSmall!.copyWith(color: t.colorScheme.onSurfaceVariant),
                    selected: _selected,
                  ),
                ),
              ),
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: Text(
                    selected == null
                        ? 'Toque num dia para ver as páginas'
                        : '${formatDay(selected.date)} · ${selected.pages} ${selected.pages == 1 ? 'página' : 'páginas'}',
                    style: t.textTheme.bodySmall?.copyWith(color: t.colorScheme.onSurfaceVariant),
                  ),
                ),
                Text('Menos ', style: t.textTheme.labelSmall?.copyWith(color: t.colorScheme.onSurfaceVariant)),
                for (final color in [t.colorScheme.surfaceContainerHighest, ...ramp])
                  Container(
                    width: 10,
                    height: 10,
                    margin: const EdgeInsets.symmetric(horizontal: 1.5),
                    decoration: BoxDecoration(color: color, borderRadius: BorderRadius.circular(2.5)),
                  ),
                Text(' Mais', style: t.textTheme.labelSmall?.copyWith(color: t.colorScheme.onSurfaceVariant)),
              ],
            ),
          ],
        );
      },
    );
  }
}

class _HeatPainter extends CustomPainter {
  _HeatPainter({
    required this.days,
    required this.goal,
    required this.cell,
    required this.ramp,
    required this.empty,
    required this.ring,
    required this.labelStyle,
    required this.selected,
  });

  final List<HeatDay> days;
  final int goal;
  final double cell;
  final List<Color> ramp;
  final Color empty;
  final Color ring;
  final TextStyle labelStyle;
  final int? selected;

  void _text(Canvas canvas, String s, Offset at) {
    final tp = TextPainter(text: TextSpan(text: s, style: labelStyle), textDirection: TextDirection.ltr)..layout();
    tp.paint(canvas, at);
  }

  @override
  void paint(Canvas canvas, Size size) {
    const labelW = _ReadingHeatmapState._labelW;
    const monthH = _ReadingHeatmapState._monthH;
    const gap = _ReadingHeatmapState._gap;
    for (final row in [0, 2, 4]) {
      _text(canvas, weekdaysInitialPt[row], Offset(0, monthH + row * (cell + gap) + (cell - 12) / 2));
    }
    final weeks = days.length ~/ 7;
    String? lastMonth;
    for (var col = 0; col < weeks; col++) {
      final firstDay = days[col * 7].date;
      final month = firstDay.substring(5, 7);
      if (month != lastMonth && (col == 0 || int.parse(firstDay.substring(8)) <= 7)) {
        if (col < weeks - 1 || lastMonth == null) {
          _text(canvas, monthsShortPt[int.parse(month) - 1], Offset(labelW + col * (cell + gap), 0));
        }
        lastMonth = month;
      }
      for (var row = 0; row < 7; row++) {
        final i = col * 7 + row;
        final d = days[i];
        if (d.isFuture) continue;
        final level = heatLevel(d.pages, goal);
        final rect = RRect.fromRectAndRadius(
          Rect.fromLTWH(labelW + col * (cell + gap), monthH + row * (cell + gap), cell, cell),
          const Radius.circular(4),
        );
        canvas.drawRRect(rect, Paint()..color = level == 0 ? empty : ramp[level - 1]);
        if (i == selected) {
          canvas.drawRRect(
            rect.inflate(1),
            Paint()
              ..style = PaintingStyle.stroke
              ..strokeWidth = 2
              ..color = ring,
          );
        }
      }
    }
  }

  @override
  bool shouldRepaint(_HeatPainter old) =>
      old.days != days || old.goal != goal || old.cell != cell || old.selected != selected || old.ramp != ramp;
}

// ------------------------------------------------------------------ bars

class BarDatum {
  const BarDatum(this.label, this.value, this.detail);
  final String label;
  final int value;

  /// Text shown when the bar is selected, e.g. "nov/2026: 3 livros".
  final String detail;
}

/// Simple single-series bar chart: thin bars rounded at the top and anchored to
/// the baseline; tap a bar for its value.
class SimpleBars extends StatefulWidget {
  const SimpleBars({super.key, required this.data, this.height = 140});

  final List<BarDatum> data;
  final double height;

  @override
  State<SimpleBars> createState() => _SimpleBarsState();
}

class _SimpleBarsState extends State<SimpleBars> {
  late int _selected = widget.data.length - 1;

  @override
  Widget build(BuildContext context) {
    final t = Theme.of(context);
    final n = widget.data.length;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          n == 0 ? '' : widget.data[_selected.clamp(0, n - 1)].detail,
          style: t.textTheme.bodyMedium?.copyWith(color: t.colorScheme.onSurfaceVariant),
        ),
        const SizedBox(height: 12),
        LayoutBuilder(
          builder: (context, c) => GestureDetector(
            onTapUp: (d) {
              if (n == 0) return;
              final i = (d.localPosition.dx / (c.maxWidth / n)).floor().clamp(0, n - 1);
              setState(() => _selected = i);
            },
            child: CustomPaint(
              size: Size(c.maxWidth, widget.height),
              painter: _BarsPainter(
                data: widget.data,
                selected: _selected,
                bar: t.colorScheme.primary,
                barMuted: t.colorScheme.primary.withValues(alpha: 0.45),
                axis: t.colorScheme.outlineVariant,
                labelStyle: t.textTheme.labelSmall!.copyWith(color: t.colorScheme.onSurfaceVariant),
                valueStyle: t.textTheme.labelMedium!.copyWith(color: t.colorScheme.onSurface),
              ),
            ),
          ),
        ),
      ],
    );
  }
}

class _BarsPainter extends CustomPainter {
  _BarsPainter({
    required this.data,
    required this.selected,
    required this.bar,
    required this.barMuted,
    required this.axis,
    required this.labelStyle,
    required this.valueStyle,
  });

  final List<BarDatum> data;
  final int selected;
  final Color bar;
  final Color barMuted;
  final Color axis;
  final TextStyle labelStyle;
  final TextStyle valueStyle;

  @override
  void paint(Canvas canvas, Size size) {
    if (data.isEmpty) return;
    const labelH = 18.0;
    const valueH = 16.0;
    final plotH = size.height - labelH - valueH;
    final baseY = valueH + plotH;
    final maxV = data.map((d) => d.value).fold(0, math.max);
    final slot = size.width / data.length;
    final barW = math.min(22.0, slot * 0.5);
    canvas.drawLine(Offset(0, baseY), Offset(size.width, baseY), Paint()..color = axis..strokeWidth = 1);
    for (var i = 0; i < data.length; i++) {
      final d = data[i];
      final cx = slot * i + slot / 2;
      if (d.value > 0 && maxV > 0) {
        final h = math.max(4.0, plotH * d.value / maxV);
        final r = RRect.fromRectAndCorners(
          Rect.fromLTWH(cx - barW / 2, baseY - h, barW, h),
          topLeft: const Radius.circular(4),
          topRight: const Radius.circular(4),
        );
        canvas.drawRRect(r, Paint()..color = i == selected ? bar : barMuted);
        if (i == selected) {
          final tp = TextPainter(text: TextSpan(text: '${d.value}', style: valueStyle), textDirection: TextDirection.ltr)
            ..layout();
          tp.paint(canvas, Offset(cx - tp.width / 2, baseY - h - tp.height - 2));
        }
      }
      final lp = TextPainter(
        text: TextSpan(text: d.label, style: i == selected ? labelStyle.copyWith(fontWeight: FontWeight.w700) : labelStyle),
        textDirection: TextDirection.ltr,
      )..layout(maxWidth: slot);
      lp.paint(canvas, Offset(cx - lp.width / 2, baseY + 4));
    }
  }

  @override
  bool shouldRepaint(_BarsPainter old) => old.data != data || old.selected != selected || old.bar != bar;
}
