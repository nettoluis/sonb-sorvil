# Sorvil

App Android (Flutter + Rust) para registrar leituras: sequência de dias lidos, páginas por dia,
estante ("quero ler", lendo, lidos), catálogo compartilhado com cadastro por ISBN e leitor próprio
de EPUB, MOBI e AZW3 (KF8). Sincroniza com um servidor próprio em Rust (axum + SQLite).

- Design: `docs/superpowers/specs/2026-12-06-sorvil-design.md`
- Plano: `docs/superpowers/plans/2026-12-06-sorvil.md`
- Contrato da API: `docs/api.md`

## Estrutura

| Pasta | O quê |
|---|---|
| `crates/reader-core/` | Motor de leitura EPUB/MOBI6/KF8 em Rust puro |
| `server/` | Servidor de sync, login e catálogo (axum + SQLite) |
| `app/` | App Flutter (Android); `app/rust/` é a ponte flutter_rust_bridge |
| `scripts/` | `setup-toolchain.sh` (instala tudo na home, sem sudo), `env.sh`, `build-apk.sh` |

## Preparar o ambiente

```bash
scripts/setup-toolchain.sh     # Rust, Flutter, Android SDK/NDK, flutter_rust_bridge_codegen
source scripts/env.sh          # em todo terminal novo
```
