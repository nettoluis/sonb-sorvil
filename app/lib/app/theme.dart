import 'package:material_ui/material_ui.dart';

/// "Paper and ink": deep green ink, warm paper surfaces, amber reserved for the
/// streak flame.
abstract final class SorvilColors {
  static const seed = Color(0xFF2E6B5E);
  static const flame = Color(0xFFE8A33D);
  static const paper = Color(0xFFFBF8F1);
  static const ink = Color(0xFF111615);

  /// Sequential ramp (one hue, light -> dark) for "pages read" intensity.
  static const heatLight = [Color(0xFFCBE4DB), Color(0xFF8EC3B1), Color(0xFF4E9581), Color(0xFF2E6B5E)];

  /// Dark mode has its own steps (brighter = more), not a flip of the light ramp.
  static const heatDark = [Color(0xFF24443C), Color(0xFF2F6658), Color(0xFF4C927F), Color(0xFF86CBB5)];

  static List<Color> heat(Brightness b) => b == Brightness.dark ? heatDark : heatLight;
}

const _serif = 'serif'; // Noto Serif on Android

ThemeData buildTheme(Brightness brightness) {
  final dark = brightness == Brightness.dark;
  final base = ColorScheme.fromSeed(seedColor: SorvilColors.seed, brightness: brightness);
  final scheme = base.copyWith(
    surface: dark ? SorvilColors.ink : SorvilColors.paper,
    surfaceContainerLowest: dark ? const Color(0xFF0C100F) : const Color(0xFFFFFDF8),
    surfaceContainerLow: dark ? const Color(0xFF181D1C) : const Color(0xFFF6F2E9),
    surfaceContainer: dark ? const Color(0xFF1C2220) : const Color(0xFFF1ECE2),
    surfaceContainerHigh: dark ? const Color(0xFF232A28) : const Color(0xFFEBE6DB),
    surfaceContainerHighest: dark ? const Color(0xFF2B3230) : const Color(0xFFE4DFD3),
  );
  final typography = Typography.material2021(platform: TargetPlatform.android);
  final text = (dark ? typography.white : typography.black).apply(
    bodyColor: scheme.onSurface,
    displayColor: scheme.onSurface,
  );
  TextStyle? serif(TextStyle? s, {FontWeight weight = FontWeight.w600}) =>
      s?.copyWith(fontFamily: _serif, fontWeight: weight, letterSpacing: -0.2);

  return ThemeData(
    colorScheme: scheme,
    brightness: brightness,
    scaffoldBackgroundColor: scheme.surface,
    textTheme: text.copyWith(
      displaySmall: serif(text.displaySmall),
      headlineLarge: serif(text.headlineLarge),
      headlineMedium: serif(text.headlineMedium),
      headlineSmall: serif(text.headlineSmall),
      titleLarge: serif(text.titleLarge),
    ),
    appBarTheme: AppBarTheme(
      backgroundColor: scheme.surface,
      surfaceTintColor: Colors.transparent,
      scrolledUnderElevation: 0,
      centerTitle: false,
      titleTextStyle: serif(text.titleLarge)?.copyWith(color: scheme.onSurface, fontSize: 24),
    ),
    cardTheme: CardThemeData(
      elevation: 0,
      margin: EdgeInsets.zero,
      color: scheme.surfaceContainerLow,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(20),
        side: BorderSide(color: scheme.outlineVariant.withValues(alpha: 0.5)),
      ),
    ),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: scheme.surfaceContainerLowest,
      border: OutlineInputBorder(borderRadius: BorderRadius.circular(14)),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(14),
        borderSide: BorderSide(color: scheme.outlineVariant),
      ),
    ),
    filledButtonTheme: FilledButtonThemeData(
      style: FilledButton.styleFrom(
        minimumSize: const Size(64, 52),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(16)),
        textStyle: text.titleMedium?.copyWith(fontWeight: FontWeight.w600),
      ),
    ),
    outlinedButtonTheme: OutlinedButtonThemeData(
      style: OutlinedButton.styleFrom(
        minimumSize: const Size(64, 48),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(16)),
      ),
    ),
    navigationBarTheme: NavigationBarThemeData(
      backgroundColor: scheme.surfaceContainerLow,
      indicatorColor: scheme.secondaryContainer,
      surfaceTintColor: Colors.transparent,
    ),
    bottomSheetTheme: BottomSheetThemeData(
      backgroundColor: scheme.surface,
      showDragHandle: true,
      shape: const RoundedRectangleBorder(borderRadius: BorderRadius.vertical(top: Radius.circular(28))),
    ),
    snackBarTheme: const SnackBarThemeData(behavior: SnackBarBehavior.floating),
    listTileTheme: const ListTileThemeData(contentPadding: EdgeInsets.symmetric(horizontal: 20)),
    dividerTheme: DividerThemeData(color: scheme.outlineVariant.withValues(alpha: 0.6), space: 1),
  );
}
