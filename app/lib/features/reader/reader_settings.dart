/// Reader typography / theme preferences: device-local (never synced), stored as a
/// small JSON file next to the app's data.
library;

import 'dart:convert';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

enum ReaderFont {
  serif('serif', 'Serifada'),
  sans('sans-serif', 'Sem serifa');

  const ReaderFont(this.family, this.label);

  /// Android generic family.
  final String family;
  final String label;
}

enum ReaderThemeMode {
  light('Claro'),
  sepia('Sépia'),
  dark('Escuro');

  const ReaderThemeMode(this.label);
  final String label;
}

@immutable
class ReaderPalette {
  const ReaderPalette({
    required this.background,
    required this.text,
    required this.muted,
    required this.link,
    required this.chrome,
    required this.brightness,
  });

  final Color background;
  final Color text;
  final Color muted;
  final Color link;

  /// Background of the top / bottom bars.
  final Color chrome;
  final Brightness brightness;

  static ReaderPalette of(ReaderThemeMode mode) => switch (mode) {
    ReaderThemeMode.light => const ReaderPalette(
      background: Color(0xFFFFFDF8),
      text: Color(0xFF1C1B19),
      muted: Color(0xFF77736B),
      link: Color(0xFF2E6B5E),
      chrome: Color(0xFFF1ECE2),
      brightness: Brightness.light,
    ),
    ReaderThemeMode.sepia => const ReaderPalette(
      background: Color(0xFFF3E7CF),
      text: Color(0xFF4A3B2A),
      muted: Color(0xFF8C7A62),
      link: Color(0xFF7A4E1F),
      chrome: Color(0xFFE8D8B8),
      brightness: Brightness.light,
    ),
    ReaderThemeMode.dark => const ReaderPalette(
      background: Color(0xFF121413),
      text: Color(0xFFCFCBC2),
      muted: Color(0xFF85817A),
      link: Color(0xFF86CBB5),
      chrome: Color(0xFF1E2321),
      brightness: Brightness.dark,
    ),
  };
}

@immutable
class ReaderSettings {
  const ReaderSettings({
    this.font = ReaderFont.serif,
    this.fontSize = 19,
    this.lineHeight = 1.5,
    this.margin = 22,
    this.theme = ReaderThemeMode.light,
    this.justify = true,
  });

  static const minFontSize = 13.0;
  static const maxFontSize = 32.0;
  static const minLineHeight = 1.2;
  static const maxLineHeight = 2.0;
  static const margins = {'Estreita': 12.0, 'Média': 22.0, 'Larga': 36.0};

  final ReaderFont font;
  final double fontSize;
  final double lineHeight;

  /// Horizontal page margin (logical px).
  final double margin;
  final ReaderThemeMode theme;
  final bool justify;

  ReaderPalette get palette => ReaderPalette.of(theme);

  ReaderSettings copyWith({
    ReaderFont? font,
    double? fontSize,
    double? lineHeight,
    double? margin,
    ReaderThemeMode? theme,
    bool? justify,
  }) => ReaderSettings(
    font: font ?? this.font,
    fontSize: fontSize ?? this.fontSize,
    lineHeight: lineHeight ?? this.lineHeight,
    margin: margin ?? this.margin,
    theme: theme ?? this.theme,
    justify: justify ?? this.justify,
  );

  Map<String, Object> toJson() => {
    'font': font.name,
    'fontSize': fontSize,
    'lineHeight': lineHeight,
    'margin': margin,
    'theme': theme.name,
    'justify': justify,
  };

  factory ReaderSettings.fromJson(Map<String, dynamic> j) {
    const d = ReaderSettings();
    double clampNum(Object? v, double def, double lo, double hi) => v is num ? v.toDouble().clamp(lo, hi) : def;
    return ReaderSettings(
      font: ReaderFont.values.where((f) => f.name == j['font']).firstOrNull ?? d.font,
      fontSize: clampNum(j['fontSize'], d.fontSize, minFontSize, maxFontSize),
      lineHeight: clampNum(j['lineHeight'], d.lineHeight, minLineHeight, maxLineHeight),
      margin: clampNum(j['margin'], d.margin, 4, 64),
      theme: ReaderThemeMode.values.where((t) => t.name == j['theme']).firstOrNull ?? d.theme,
      justify: j['justify'] is bool ? j['justify'] as bool : d.justify,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is ReaderSettings &&
      other.font == font &&
      other.fontSize == fontSize &&
      other.lineHeight == lineHeight &&
      other.margin == margin &&
      other.theme == theme &&
      other.justify == justify;

  @override
  int get hashCode => Object.hash(font, fontSize, lineHeight, margin, theme, justify);
}

abstract class ReaderSettingsStore {
  Future<ReaderSettings> load();
  Future<void> save(ReaderSettings settings);
}

class MemoryReaderSettingsStore implements ReaderSettingsStore {
  MemoryReaderSettingsStore([this.value = const ReaderSettings()]);
  ReaderSettings value;

  @override
  Future<ReaderSettings> load() async => value;

  @override
  Future<void> save(ReaderSettings settings) async => value = settings;
}

/// `<application support>/reader_settings.json`. Failures fall back to defaults:
/// preferences are never worth an error screen.
class FileReaderSettingsStore implements ReaderSettingsStore {
  FileReaderSettingsStore({Future<Directory> Function()? dir}) : _dir = dir ?? getApplicationSupportDirectory;

  final Future<Directory> Function() _dir;

  Future<File> _file() async => File('${(await _dir()).path}/reader_settings.json');

  @override
  Future<ReaderSettings> load() async {
    try {
      final f = await _file();
      if (!await f.exists()) return const ReaderSettings();
      final j = jsonDecode(await f.readAsString());
      return j is Map<String, dynamic> ? ReaderSettings.fromJson(j) : const ReaderSettings();
    } catch (e) {
      debugPrint('reader settings: $e');
      return const ReaderSettings();
    }
  }

  @override
  Future<void> save(ReaderSettings settings) async {
    try {
      final f = await _file();
      await f.parent.create(recursive: true);
      final tmp = File('${f.path}.tmp');
      await tmp.writeAsString(jsonEncode(settings.toJson()), flush: true);
      await tmp.rename(f.path);
    } catch (e) {
      debugPrint('reader settings: $e');
    }
  }
}

/// Bottom sheet; every change is applied immediately through [onChanged].
Future<void> showReaderSettingsSheet(
  BuildContext context, {
  required ReaderSettings initial,
  required ValueChanged<ReaderSettings> onChanged,
}) {
  var s = initial;
  return showModalBottomSheet<void>(
    context: context,
    useSafeArea: true,
    showDragHandle: true,
    builder: (sheet) => StatefulBuilder(
      builder: (context, setSheet) {
        void set(ReaderSettings next) {
          setSheet(() => s = next);
          onChanged(next);
        }

        final t = Theme.of(context);
        Widget label(String text) => Padding(
          padding: const EdgeInsets.only(top: 12, bottom: 6),
          child: Text(text, style: t.textTheme.labelLarge),
        );
        return SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(24, 0, 24, 24),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text('Aparência', style: t.textTheme.titleLarge),
              label('Fonte'),
              SegmentedButton<ReaderFont>(
                segments: [
                  for (final f in ReaderFont.values)
                    ButtonSegment(
                      value: f,
                      label: Text(f.label, style: TextStyle(fontFamily: f.family)),
                    ),
                ],
                selected: {s.font},
                onSelectionChanged: (v) => set(s.copyWith(font: v.first)),
              ),
              label('Tamanho da letra: ${s.fontSize.round()}'),
              Row(
                children: [
                  IconButton(
                    tooltip: 'Diminuir letra',
                    icon: const Icon(Icons.text_decrease),
                    onPressed: s.fontSize > ReaderSettings.minFontSize
                        ? () => set(s.copyWith(fontSize: s.fontSize - 1))
                        : null,
                  ),
                  Expanded(
                    child: Slider(
                      value: s.fontSize,
                      min: ReaderSettings.minFontSize,
                      max: ReaderSettings.maxFontSize,
                      divisions: (ReaderSettings.maxFontSize - ReaderSettings.minFontSize).round(),
                      label: '${s.fontSize.round()}',
                      onChanged: (v) => set(s.copyWith(fontSize: v.roundToDouble())),
                    ),
                  ),
                  IconButton(
                    tooltip: 'Aumentar letra',
                    icon: const Icon(Icons.text_increase),
                    onPressed: s.fontSize < ReaderSettings.maxFontSize
                        ? () => set(s.copyWith(fontSize: s.fontSize + 1))
                        : null,
                  ),
                ],
              ),
              label('Entrelinha: ${s.lineHeight.toStringAsFixed(1)}'),
              Slider(
                value: s.lineHeight,
                min: ReaderSettings.minLineHeight,
                max: ReaderSettings.maxLineHeight,
                divisions: 8,
                label: s.lineHeight.toStringAsFixed(1),
                onChanged: (v) => set(s.copyWith(lineHeight: (v * 10).roundToDouble() / 10)),
              ),
              label('Margens'),
              SegmentedButton<double>(
                segments: [
                  for (final e in ReaderSettings.margins.entries) ButtonSegment(value: e.value, label: Text(e.key)),
                ],
                selected: {
                  ReaderSettings.margins.values.contains(s.margin) ? s.margin : ReaderSettings.margins['Média']!,
                },
                onSelectionChanged: (v) => set(s.copyWith(margin: v.first)),
              ),
              label('Tema'),
              SegmentedButton<ReaderThemeMode>(
                segments: [for (final m in ReaderThemeMode.values) ButtonSegment(value: m, label: Text(m.label))],
                selected: {s.theme},
                onSelectionChanged: (v) => set(s.copyWith(theme: v.first)),
              ),
              const SizedBox(height: 8),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: const Text('Justificar o texto'),
                value: s.justify,
                onChanged: (v) => set(s.copyWith(justify: v)),
              ),
            ],
          ),
        );
      },
    ),
  );
}
