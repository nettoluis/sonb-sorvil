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
| `rust/` | FRB bridge crate (own `[workspace]`, path dep on `../../crates/reader-core`) |
