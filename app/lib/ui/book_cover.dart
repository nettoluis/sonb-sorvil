import 'package:cached_network_image/cached_network_image.dart';
import 'package:material_ui/material_ui.dart';

import '../core/text.dart';

/// Book cover from `cover_url`, or a generated placeholder: title initials on a
/// muted color derived from the title hash.
class BookCover extends StatelessWidget {
  const BookCover({super.key, required this.title, this.coverUrl, this.width = 56, this.radius = 8});

  final String title;
  final String? coverUrl;
  final double width;
  final double radius;

  @override
  Widget build(BuildContext context) {
    final height = width * 1.5;
    final placeholder = CoverPlaceholder(title: title, width: width, height: height);
    final url = coverUrl;
    final child = (url == null || url.isEmpty || !(url.startsWith('http://') || url.startsWith('https://')))
        ? placeholder
        : CachedNetworkImage(
            imageUrl: url,
            width: width,
            height: height,
            fit: BoxFit.cover,
            fadeInDuration: const Duration(milliseconds: 150),
            placeholder: (_, _) => placeholder,
            errorWidget: (_, _, _) => placeholder,
          );
    return Semantics(
      label: 'Capa de $title',
      image: true,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(radius),
        child: SizedBox(width: width, height: height, child: child),
      ),
    );
  }
}

class CoverPlaceholder extends StatelessWidget {
  const CoverPlaceholder({super.key, required this.title, required this.width, required this.height});

  final String title;
  final double width;
  final double height;

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final hue = (stableHash(title) % 360).toDouble();
    final bg = HSLColor.fromAHSL(1, hue, dark ? 0.28 : 0.32, dark ? 0.30 : 0.42).toColor();
    final spine = HSLColor.fromAHSL(1, hue, 0.30, dark ? 0.22 : 0.34).toColor();
    return DecoratedBox(
      decoration: BoxDecoration(
        gradient: LinearGradient(colors: [spine, bg], stops: const [0.08, 0.08]),
      ),
      child: Center(
        child: Padding(
          padding: EdgeInsets.only(left: width * 0.08),
          child: Text(
            titleInitials(title),
            style: TextStyle(
              fontFamily: 'serif',
              fontWeight: FontWeight.w700,
              fontSize: width * 0.36,
              color: Colors.white.withValues(alpha: 0.92),
              letterSpacing: 0.5,
            ),
          ),
        ),
      ),
    );
  }
}
