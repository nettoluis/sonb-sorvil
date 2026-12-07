# Sorvil — App Android de leitura (Flutter + Rust): design (spec)

> Plano de implementação: `docs/superpowers/plans/2026-12-06-sorvil.md`. Contrato da API: `docs/api.md`.

## Contexto

O repositório `sonb-sorvil` está vazio, sem nenhum commit. O usuário quer um app Android, para uso pessoal e com amigos, que:

- registre os livros lidos;
- calcule a sequência de dias de leitura (streak);
- registre as páginas lidas em cada dia;
- tenha login, lista "quero ler" e catálogo com cadastro de livros novos, inclusive por ISBN;
- tenha um leitor próprio de EPUB e MOBI.

As prioridades são **eficiência, sincronização e funcionalidade**. O resultado final é um APK para teste.

A máquina **não tem Flutter, Rust nem Android SDK/NDK**. Tem Java 17 (o padrão é o 27), Docker, clang/cmake, 7,5 GB de RAM, zram de 7,5 GB e 194 GB livres em disco.

**Decisões do usuário:**
- Público: uso pessoal / amigos.
- Backend: servidor próprio em Rust, com banco **SQLite**.
- Sincronizar só o progresso; os arquivos de e-book ficam no aparelho.
- Leitor de **EPUB + MOBI6 + KF8/AZW3 já na v1**.
- Acesso **só pela rede de casa (HTTP na LAN) por enquanto**.
- Ferramentas instaladas na home, sem sudo.

**Decisões minhas (podem ser corrigidas):**
- Catálogo **compartilhado** entre todos os usuários do servidor (os amigos). Estantes, sessões e progresso são **privados** de cada um.
- Interface em pt-BR, Material 3, temas claro e escuro.
- Nome do app "Sorvil", applicationId `dev.sorvil.app`, minSdk 24.
- Login obrigatório na primeira abertura. Depois disso o app funciona 100% offline.
- O leitor desenha o texto de forma nativa no Flutter, a partir de um modelo de documento que o Rust normaliza. Não uso WebView. Alternativa descartada: WebView com XHTML/CSS dá mais fidelidade de layout, mas abre mais devagar, gasta mais memória e torna a sincronização da posição frágil.
- DRM (EPUB criptografado, MOBI/AZW3 com encryption≠0) **não é suportado**: o app mostra um erro claro.
- Arquivo .mobi "combo" (MOBI6+KF8): lido pela parte KF8, que tem layout melhor; se ela falhar, cai para a parte MOBI6.
- mobile_scanner com ML Kit **embutido**: soma de 3 a 10 MB por ABI, mas escaneia offline e não depende do Play Services.

## Arquitetura

```
sonb-sorvil/
  Cargo.toml              workspace: crates/reader-core, server; exclude = ["app/rust"]
  crates/reader-core/     motor EPUB/MOBI6/KF8 em Rust puro (sem FFI), testado isoladamente
  server/                 API axum + SQLite (sqlx), auth JWT, sync, lookup de ISBN
  app/                    Flutter (Android)
    rust/                 crate ponte flutter_rust_bridge v2 (workspace próprio: `[workspace]` vazio) → path dep ../../crates/reader-core
    rust_builder/         cargokit (gerado pelo FRB; compila o Rust no Gradle, target dir próprio em app/build)
    lib/                  core/ (api, auth, db drift, sync) + features/ (auth, home, library, catalog, book, logging, reader, import, stats, settings)
  docs/api.md             CONTRATO REST + sync (fonte da verdade para os agentes)
  docs/superpowers/{specs,plans}/   este design e o plano
  scripts/env.sh          PATH/ANDROID_HOME/JAVA_HOME/limites de build
  scripts/build-apk.sh    build release + cópia para dist/
  docker-compose.yml, server/Dockerfile
```

**Fluxo de dados (offline-first):**
- A UI lê e escreve só no banco local (drift/SQLite), que é reativo via streams.
- O motor de sync em Dart troca diferenças com o servidor por meio de um único endpoint (`POST /v1/sync`), com cursor monotônico do servidor e resolução de conflito *last-writer-wins* por linha, usando um relógio HLC-lite.
- As sessões de leitura são registros *append-only*, então não há conflito quando dois aparelhos registram páginas no mesmo dia.
- Os IDs são determinísticos onde há chave natural: o mesmo ISBN gera o mesmo livro em qualquer aparelho, sem precisar de deduplicação.

**Onde o Rust entra:** no servidor inteiro e no motor de leitura no app (abrir o arquivo, descompactar PalmDOC/HUFF, montar o KF8, normalizar o HTML, dividir capítulos grandes, calcular o hash do arquivo). A ponte FRB roda tudo em threads de trabalho, então a UI nunca trava.

### Stack
- **Servidor:** axum 0.8, tokio, sqlx (sqlite, `migrate!` embutido, queries em tempo de execução, sem macros de compilação), argon2id, jsonwebtoken, uuid (v5/v7), tower-http (gzip, trace, timeout, limite de body), reqwest (rustls) com timeout de 5 s e User-Agent genérico `Sorvil/0.1 (self-hosted reading tracker)`, tracing.
- **reader-core:** zip, roxmltree (OPF/NCX/nav), html5ever (via `scraper` ou `markup5ever_rcdom`) para XHTML e o HTML bagunçado do MOBI, sha2, thiserror, encoding_rs (cp1252).
- **App:** Flutter estável mais recente, flutter_rust_bridge v2, flutter_riverpod, go_router, dio, drift + drift_flutter, flutter_secure_storage, mobile_scanner (código de barras EAN-13, embutido), file_picker, path_provider, cached_network_image, connectivity_plus, uuid (v5/v7), intl.

## Restrições globais (valem para todas as tarefas)

- Toda a interface em pt-BR. Datas no formato `dd/MM/yyyy`.
- **Android:**
  - minSdk 24, applicationId `dev.sorvil.app`, nome "Sorvil".
  - HTTP em texto puro liberado via `network_security_config`, porque o servidor fica na LAN. URLs `https://` também são aceitas.
- **Bibliotecas Rust nativas alinhadas a páginas de 16 KB:** se o NDK for anterior ao r28, adicionar `-Wl,-z,max-page-size=16384` via `build.rs` do crate ponte. Conferir o `.so` final com `llvm-readelf -l`.
- **Gradle sempre com JDK 17:** `flutter config --jdk-dir /usr/lib/jvm/java-17-openjdk`, porque o `java` padrão da máquina é o 27.
- **Offsets de texto em unidades UTF-16** (`reader_locator`, `char_count`, progresso), que são as unidades de Dart e do `TextPainter`. No Rust: `encode_utf16().count()`.
- **O reader-core nunca entra em pânico com entrada malformada:** sempre retorna `Err`. Limites anti zip-bomb: 64 MiB por entrada e 512 MiB no total. Profundidade de HTML limitada a 256.
- Toda chamada de rede tem timeout. Nenhuma tela espera a rede para mostrar dados locais.
- **Perfil release do Rust:** `lto = "fat"`, `codegen-units = 1`, `strip = true`, `opt-level = 3`. Esse perfil precisa ser **repetido em `app/rust/Cargo.toml`**, porque o crate é excluído do workspace e não herda o perfil da raiz. APK com `--split-per-abi` e R8 ligado.
- **Limites de build nesta máquina:** `CARGO_BUILD_JOBS=3` e, no Gradle, `org.gradle.jvmargs=-Xmx2g` com `org.gradle.workers.max=2`. Sempre fazer `source scripts/env.sh`.
- Commits pequenos e frequentes no branch do agente. Mensagens terminam com `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Contrato (vira `docs/api.md` na Tarefa 0)

**Base:** `/v1`, JSON UTF-8, respostas com gzip. Erros no formato `{"error":{"code":"snake_case","message":"pt-BR"}}`. Autenticação com `Authorization: Bearer <access>`.

| Método | Rota | Corpo → Resposta |
|---|---|---|
| GET | `/health` | → `{ok:true, version}` |
| POST | `/v1/auth/register` | `{email, password(≥8), display_name, invite_code?}` → 201 `AuthResponse` · 403 `invalid_invite` se `REGISTRATION_CODE` estiver definido e não bater · 409 `email_taken` |
| POST | `/v1/auth/login` | `{email, password}` → `AuthResponse` · 401 `invalid_credentials` (máx. 10 tentativas/min por IP do socket + email → 429) |
| POST | `/v1/auth/refresh` | `{refresh_token}` → `AuthResponse`. Com rotação: reusar um token revogado revoga a família inteira (401 `invalid_refresh_token`), **exceto** na janela de 60 s após a rotação enquanto o sucessor ainda não foi usado (resposta perdida na rede): aí gira de novo na mesma família e invalida o sucessor não usado |
| POST | `/v1/auth/logout` | `{refresh_token}` → 204 |
| GET | `/v1/me` | → `User` |
| POST | `/v1/sync` | `SyncRequest` → `SyncResponse` |
| GET | `/v1/isbn/{isbn}` | → `Book` · 400 `invalid_isbn` · 404 `not_found` |

- `AuthResponse = {user: User, access_token, refresh_token, expires_in: 900}`. O access token é um JWT HS256 de 15 min. O refresh token é opaco, vale 30 dias e o servidor guarda só o hash SHA-256.
- `User = {id, email, display_name}`.

**Campos comuns de toda linha sincronizada:** `id` (UUID string), `modified_at` (i64, HLC-lite em ms) e `deleted` (bool).

| Tabela | Campos próprios |
|---|---|
| `books` (compartilhada) | `isbn13?`, `isbn10?`, `title`, `subtitle?`, `authors: [string]`, `publisher?`, `published_year?`, `page_count?`, `language?`, `cover_url?`, `description?`, `created_by` (o cliente envia o próprio user id; o servidor valida no insert e mantém o valor salvo nos updates) |
| `user_books` | `book_id`, `status: "want_to_read"\|"reading"\|"finished"\|"abandoned"`, `current_page` (int, padrão 0), `started_on?`, `finished_on?` (YYYY-MM-DD), `rating?` (1–5), `notes?`, `ebook_hash?` (sha256 hex do arquivo), `reader_locator?` (string JSON `{"c":seção,"b":bloco,"o":offset_utf16}`), `reader_progress?` (0.0–1.0) |
| `reading_sessions` | `book_id`, `date` (YYYY-MM-DD, data **local** do aparelho), `pages` (int > 0), `start_page?`, `end_page?`, `duration_sec?`, `source: "manual"\|"reader"`, `created_at` (ms) |
| `user_settings` | `id = user_id`, `daily_goal_pages` (padrão 20) |

**IDs:**
- `NS = 8b0e4c3a-6d2f-4b7e-9a51-3c2d1e0f9a7b`.
- Livro com ISBN: `id = uuidv5(NS, "isbn:" + isbn13)`.
- `user_books`: `id = uuidv5(NS, "ub:" + user_id + ":" + book_id)`.
- O resto usa uuidv7.
- Vetores de teste (servidor e app afirmam os dois):
  - `9780306406157` → `6bdf5dc7-eacf-58b6-b0cb-e1c298001417`
  - user `01890a5d-ac96-774b-bcce-b302099a8057` + esse livro → `e6acdec8-95ce-5a60-b497-27691cea29ff`

**ISBN:**
- Normalizar: remover hífens e espaços; aceitar ISBN-10, com `X` maiúsculo ou minúsculo, e converter para 13.
- Vetores:
  - `0-306-40615-2` → `9780306406157`
  - `080442957x` → `9780804429573`
  - `9780306406158` é inválido (dígito verificador)
  - `abc` é inválido

**Sync:**
- `SyncRequest = {cursor: i64, changes: {books:[], user_books:[], reading_sessions:[], user_settings:[]}}`, com no máximo 500 linhas por requisição. O cliente divide em lotes e manda **todos os `books` sujos antes** das linhas que dependem deles.
- `SyncResponse = {cursor, has_more, server_time, changes:{...mesmo formato}, conflicts:[{table, id, reason, canonical_id?, server_row?}]}`.

**Servidor:** tudo acontece em **uma única transação `BEGIN IMMEDIATE`**, com push e pull juntos. O `server_seq` é atribuído dentro dela, e o SQLite serializa os escritores, então não aparece seq menor depois do cursor.
1. **Push**, na ordem books → user_books → reading_sessions → user_settings.
   - Para cada linha: a que chega vence sse `modified_at` dela for **maior** que o salvo; em empate, fica o salvo.
   - Cada escrita aceita recebe `server_seq = próximo valor do contador global`. O servidor **não altera** campos de linhas aceitas.
2. **Validações**, nesta ordem. Uma falha vira entrada em `conflicts`, com a versão atual do servidor em `server_row` quando ela existir, e não aborta o lote.
   1. `user_books`, `reading_sessions` e `user_settings` ficam presos ao usuário do token. O `user_id` nunca vem do cliente.
   2. `book_id` precisa existir no banco (`missing_book`).
   3. `isbn13` presente precisa ser válido (`invalid_isbn`).
   4. Outro livro com id diferente já tem esse `isbn13` → `isbn_exists` com `canonical_id`. Isso cobre o livro manual, de id aleatório, que ganhou um ISBN depois.
   5. **Insert** de livro novo com `isbn13` e id diferente do derivado → `bad_id`. Num update de um livro de id aleatório, adicionar um ISBN é permitido.
   6. Só o `created_by` salvo pode marcar `deleted = true` num livro (`forbidden`).
3. **Pull:**
   - `SELECT` das linhas visíveis ao usuário com `server_seq > cursor` (todos os `books`; as linhas `user_*` e sessões só dele), em ordem de seq, `LIMIT 501`.
   - `has_more = (vieram 501)`. Devolve as 500 primeiras, e o cursor novo é o seq da última devolvida.
   - As linhas escritas por este mesmo request **voltam no pull**, como eco; o merge do cliente é idempotente. Não há filtragem, o que evita buraco no cursor.

**Cliente:**
- **Relógio:** `modified_at = max(agora_ms, último_emitido + 1, maior_visto_remoto + 1)`, persistido. `server_time` e todo `modified_at` recebido entram em "maior visto".
- Escrita local marca `dirty = 1`.
- **Push:** só limpa `dirty` se o `modified_at` local ainda for igual ao enviado.
- **Conflitos:**
  - Com `server_row`: sobrescreve a linha local e limpa `dirty`.
  - Sem `server_row`: limpa `dirty`, grava `sync_error = reason` e mostra o erro na tela de status do sync.
  - `isbn_exists`:
    1. Para cada `user_book` local do livro duplicado, calcula o novo id com `canonical_id`.
    2. Se já existir `user_book` com esse id, fica o de `modified_at` maior; senão, cria o novo.
    3. Marca o antigo como `deleted`.
    4. Aponta as sessões para `canonical_id`.
    5. Apaga o livro duplicado.
    6. Tudo fica `dirty`.
- **Pull:** aplica a linha remota se não houver linha local, ou se a local não estiver suja, ou se o `modified_at` remoto for maior que o local.
- O cursor só avança depois do commit da transação local. Repete enquanto `has_more`.
- O banco local **não força foreign keys**, porque uma sessão pode chegar antes do livro dela na paginação.
- **Gatilhos do sync:** abrir o app, logo após o login, voltar ao primeiro plano, a conexão voltar, 3 s depois da última escrita local (debounce), puxar para atualizar, e a cada 5 min em primeiro plano. Uma execução por vez (*single-flight*).

**Lookup de ISBN (servidor):**
- Ordem de busca: banco local → BrasilAPI → Open Library → Google Books.
  - BrasilAPI: `/api/isbn/v1/{isbn}` devolve `title, subtitle, authors[], publisher, synopsis, year, page_count, cover_url`.
  - Open Library: `/api/books?bibkeys=ISBN:{isbn}&format=json&jscmd=data`. A chave vem como `"ISBN:…"`, os autores são objetos e o ano é extraído de `publish_date`, que é texto livre.
  - Google Books: `/books/v1/volumes?q=isbn:{isbn}`.
- Normaliza, insere em `books` com o id derivado e `created_by` = quem pediu, e devolve o livro. O livro também chega aos outros usuários pelo sync.
- Timeout de 5 s por provedor. Cache negativo de 24 h para ISBN não encontrado.

**Sequência e páginas (calculadas no app, offline):**
- Um dia conta se `SUM(pages) > 0` nas sessões não apagadas.
- A sequência atual conta dias consecutivos até hoje. Se hoje ainda não tem leitura, conta até ontem, e a sequência continua viva até o fim do dia.
- Também são calculados a maior sequência, o total de páginas no dia contra a meta e um heatmap das últimas 12 semanas.
- **Registrar leitura:** "Li N páginas" ou "Li até a página X". Na segunda forma, `pages = X − current_page`, e `current_page` é atualizado.
- **Leitor:** ao sair ou ir para segundo plano, gera uma sessão com `source = "reader"` e `pages = round(Δprogresso × page_count)`. Sem `page_count`, usa as páginas virtuais do leitor. Só registra se `pages > 0`.

## API do reader-core (consumida pela ponte FRB)

"Seção" é a unidade de leitura: um item do spine, ou um pedaço dele. O reader-core divide **qualquer capítulo com mais de ~30 mil unidades UTF-16 em seções menores, sempre na fronteira de um bloco**. Assim um MOBI sem quebras de página não trava a paginação, que roda na thread de UI.

```rust
pub fn open(path: &Path) -> Result<Book, ReaderError>;            // detecta EPUB (zip+mimetype) ou PDB "BOOKMOBI" (MOBI6 / KF8 / combo)
pub struct Book { /* Send + Sync: arquivo/zip e cache LRU atrás de Mutex */ }
impl Book {
  pub fn format(&self) -> Format;                                 // Epub | Mobi6 | Kf8
  pub fn metadata(&self) -> &Metadata;                            // title, authors, language, publisher, description, identifiers: Vec<String> (crus; o app normaliza ISBN)
  pub fn toc(&self) -> &[TocEntry];                               // {title, level: u8, section: u32, anchor: Option<String>}
  pub fn section_count(&self) -> u32;
  pub fn section(&self, index: u32) -> Result<Section, ReaderError>; // cache LRU interno (8 seções)
  pub fn resource(&self, id: &str) -> Result<Vec<u8>, ReaderError>;  // imagens sob demanda
  pub fn cover(&self) -> Option<Vec<u8>>;
  pub fn section_char_counts(&self) -> Result<Vec<u32>, ReaderError>; // UTF-16; para o progresso global
}
pub fn content_hash(path: &Path) -> Result<String, ReaderError>;   // sha256 hex, leitura em streaming
pub struct Section { pub index: u32, pub blocks: Vec<Block>, pub anchors: Vec<(String, u32)>, pub char_count: u32 }
pub enum Block { Heading{level:u8, spans:Vec<Span>}, Paragraph{spans:Vec<Span>, align:Align}, Quote{spans:Vec<Span>},
                 ListItem{ordered:bool, depth:u8, spans:Vec<Span>}, Pre{text:String}, Image{resource_id:String, alt:Option<String>}, Separator }
pub struct Span { pub text: String, pub style: u8 /* 1 bold 2 italic 4 underline 8 mono 16 sup 32 sub */, pub link: Option<String> }
pub enum ReaderError { Io, UnsupportedFormat, Drm, Malformed(String), NotFound(String), TooLarge }
```

A ponte FRB não traduz tipos de outro crate diretamente. Por isso o `app/rust` define DTOs espelho (ou usa `#[frb(mirror)]`) e expõe `Book` como `RustOpaque`.

**Comum ao MOBI6 e ao KF8:**
- Cabeçalho PDB `BOOKMOBI`.
- Registro 0: PalmDOC (compressão 1/2/17480; encryption ≠ 0 → `Drm`) e cabeçalho MOBI (encoding 1252/65001, `first_image_index`, offset/contagem de HUFF, `extra_data_flags` em 0xF2).
- EXTH: 100 autor, 101 editora, 103 descrição, 104 ISBN, 201 capa, 503 título, 524 idioma, 121 fronteira KF8.
- **Remover as *trailing entries*** de cada registro de texto conforme `extra_data_flags`. É a fonte clássica de texto corrompido.
- Imagens: `recindex` / `kindle:embed:XXXX` → registro `first_image_index + n − 1`.

**MOBI6:**
- Os capítulos são separados por `<mbp:pagebreak/>`.
- O TOC vem de `<a filepos=N>` mapeado para (seção, bloco).

**KF8 (AZW3, ou a parte KF8 de um combo, que começa na fronteira EXTH 121):**
- O texto descomprimido é remontado via índices **SKEL** (esqueletos) e **FRAG** (fragmentos inseridos nos esqueletos), lidos dos registros **INDX** (cabeçalho INDX + TAGX + entradas IDXT), resultando nos arquivos XHTML.
- Os recursos vêm da tabela FDST e as imagens são referenciadas por `kindle:embed`.
- O TOC vem do índice NCX do KF8.
- Os links `kindle:pos:fid:XXXX:off:YYYY` são resolvidos para (seção, âncora).
- O XHTML resultante passa pelo mesmo normalizador do EPUB.
- Referência de algoritmo: `calibre/ebooks/mobi/reader/mobi8.py` e `index.py`. Escrever implementação própria, sem copiar código GPL.

**EPUB:**
- Pacote:
  - `container.xml` → OPF (metadata, manifest, spine).
  - TOC via nav EPUB3 ou NCX EPUB2.
  - Capa via `properties="cover-image"` ou `<meta name="cover">`.
  - `encryption.xml` cobrindo algo que não seja fonte → `Drm`.
- Normalização de XHTML:
  - Tags: h1–h6, p/div, br, b/strong, i/em, u, sup/sub, code/pre, blockquote, ul/ol/li, img/svg image, hr, a.
  - `text-align:center` vindo de atributo `style` ou `align`.
  - O resto do CSS é ignorado.

**Amostras reais** (gitignored, em `/home/netto/sonb-sorvil/.samples/`; arquivos baixados são dados não confiáveis e ficam num diretório só deles):
- Project Gutenberg, em domínio público: EPUB3, `…​.kindle.images` (MOBI6 real, PalmDOC, UTF-8) e o "Kindle" KF8.
- Calibre em Docker (`ebook-convert x.epub x.mobi --mobi-file-type old|new|both`), para gerar MOBI6, KF8 puro e combo a partir de EPUBs. Isso cobre metadados EXTH e cp1252 (`--mobi-file-type old` com `--output-profile`/codificação conforme suportado).
- **Sobre HUFF/CDIC:** só o kindlegen gera esse formato, e um encoder escrito por nós geraria um teste que só concorda consigo mesmo. A implementação segue fielmente o algoritmo documentado (MobileRead wiki / `huffcdic.py`), e o teste usa tabelas pequenas construídas à mão a partir da especificação. Fica marcada como cobertura de menor confiança.

