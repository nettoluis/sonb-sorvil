# Sorvil — Contrato da API e do motor de leitura

> Fonte da verdade para servidor (`server/`), app (`app/`) e motor (`crates/reader-core`). Mudanças aqui exigem atualizar os três.

## REST + Sync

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

