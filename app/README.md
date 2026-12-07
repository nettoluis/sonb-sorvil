# Sorvil app (Flutter + flutter_rust_bridge)

Offline-first: the UI reads/writes only the local drift database; `SyncEngine`
exchanges changes with the server through `POST /v1/sync` (contract: `../docs/api.md`).

```bash
source ../scripts/env.sh
flutter pub get
dart run build_runner build -d            # drift (lib/core/db/database.g.dart)
flutter_rust_bridge_codegen generate      # Rust API in rust/src/api/ -> lib/src/rust/
flutter analyze && flutter test
flutter build apk --debug --target-platform android-arm64
```

## Layout

| Path | What |
|---|---|
| `lib/core/db/` | drift tables (contract mirror + `dirty`/`sync_error`), `sync_state` |
| `lib/core/hlc.dart` | HLC-lite `modified_at` clock |
| `lib/core/ids.dart`, `isbn.dart` | uuid v5/v7 ids, ISBN normalization |
| `lib/core/api/` | dio client, single-flight refresh interceptor, typed APIs |
| `lib/core/sync/` | `SyncEngine` (push/pull/conflicts), row codecs |
| `lib/data/` | repositories; **all local writes go through `LocalWriter.run`** |
| `lib/domain/` | streak/heatmap and "Registrar leitura" rules (pure Dart) |
| `lib/app/` | Riverpod providers, auth controller, sync scheduler, router, theme |
| `lib/features/` | screens |
| `lib/features/reader/` | e-book reader: `EbookEngine` (bridge behind an interface; fake in tests), `paginator.dart` (TextPainter pages of line slices), `reader_controller.dart` (lazy sections, cache, navigation, locator), auto sessions, settings |
| `lib/features/import/` | e-book import: file picker, `<documents>/ebooks/<sha256>.<ext>`, catalog match by ISBN |
| `rust/` | FRB bridge crate (own `[workspace]`, path dep on `../../crates/reader-core`); `src/api/reader.rs` = reader API (flat DTOs, opaque `BookHandle`) |

Bridge check against the real sample books (EPUB, MOBI6; KF8 until supported may report
`unsupported_format`):

```bash
cd rust && SORVIL_SAMPLES=/path/to/.samples cargo test -- --ignored --nocapture
```
