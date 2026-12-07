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

## Rodar o servidor (na sua rede de casa)

Com Docker:

```bash
docker compose up -d --build          # porta 8080, dados no volume "sorvil-data"
SORVIL_PORT=8081 docker compose up -d # se a 8080 já estiver em uso por outro programa
# opcional: exigir código de convite no cadastro
REGISTRATION_CODE=minha-senha-de-convite docker compose up -d --build
```

Sem Docker:

```bash
source scripts/env.sh
DATABASE_URL=sqlite://server/data/sorvil.db cargo run --release -p sorvil-server
```

O servidor escuta em `0.0.0.0:8080`. Descubra o IP do PC na rede (`ip -4 addr`) e, se houver
firewall (firewalld/ufw), libere a porta 8080/tcp. Backup = copiar o arquivo `.db`.

## Instalar e testar o app

1. Gere o APK: `scripts/build-apk.sh` (saída em `dist/`; use `dist/sorvil-arm64-v8a.apk`
   na maioria dos celulares; `--universal` gera um APK único para todas as ABIs).
2. Copie o APK para o celular e instale (permita "instalar apps desconhecidos").
3. Na tela de login, em **Servidor**, informe `http://<IP-do-PC>:8080` e toque em
   **Testar conexão**; depois crie a conta.
4. Depois do primeiro login o app funciona offline; a sincronização acontece sozinha
   quando o servidor estiver alcançável.

## Testes

```bash
source scripts/env.sh
cargo test --workspace                                  # servidor + motor de leitura
SORVIL_SAMPLE_BOOKS=.samples cargo test -p reader-core --release -- --ignored   # livros reais (opcional)
(cd app && flutter analyze && flutter test)             # app
# E2E de sincronização contra um servidor real:
DATABASE_URL=sqlite:///tmp/sorvil-e2e.db BIND_ADDR=127.0.0.1:18080 cargo run -p sorvil-server &
(cd app && SORVIL_E2E_URL=http://127.0.0.1:18080 flutter test test/e2e)
```

## Licença

MIT — veja [LICENSE](LICENSE).
