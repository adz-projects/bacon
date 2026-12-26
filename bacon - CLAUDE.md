# CLAUDE.md — Bacon

## What this project is

Bacon is an AI-enabled markdown notes app for **Windows and Android**, built on
Tauri v2. It is a second client of **BigTiny V2**, the multi-app LLM engine in
the Kitty repo (`adz-projects/Kitty`, `BigTinyV2/`). Kitty is a chat client of
that engine; Bacon is a notebook client of the same engine.

Bacon owns: the notes database, the editor, folders and tags, source import,
search and retrieval, comment threads on notes, export, and its own settings
UI. The engine owns: model routing, provider keys, chat sessions, streaming,
tool execution, queueing and embeddings. Bacon never talks to a model provider
directly.

This file is the spec. Where it describes the engine, it was checked against
the Kitty repo at engine `2.5.0` / `API_VERSION = 2`. `BigTinyV2/API.md` in
that repo is the source of truth for route shapes; if it and this file
disagree, it wins and this file gets fixed.

## Product scope (v1)

1. **Notes** in a minimalist, full-featured markdown editor.
2. **Folders and tags.** Folders are a Zotero-style tree (folder / subfolder).
   A note lives in **exactly one** folder. Tags are flat and many-per-note
   (the WordPress category/tag split).
3. **To Be Filed.** Every new note lands in the system folder `To Be Filed`
   unless the user creates it inside a specific folder.
4. **Auto-tag and auto-file.** The model tags every note and files notes that
   are in `To Be Filed`.
5. **Sources.** PDFs, Word, Excel, web pages and pasted text are imported into
   a folder, extracted, chunked and indexed alongside notes.
6. **Search.** Keyword (FTS5) plus embedding search over notes and sources.
7. **Chat with a folder** (NotebookLM-style): answers cite the passage they
   came from, and "compile" turns selected sources into a new note.
8. **Comment and response.** Select text, comment, the model replies in a
   thread and may propose an edit as a diff the user accepts or rejects. A
   second tab on the same panel is the **writing partner**: plan a piece in
   conversation, then have it drafted on the user's behalf.
9. **Export.** A note to accessible, well-designed `.docx`; a table to `.csv`;
   a folder's note list to `.csv`.
10. **Version history and diff mode.** Every note keeps earlier versions the
    user can browse, compare and restore. Diff mode shows the live note
    directly against a chosen previous revision in place, with color coding and
    strikethrough.
11. **Ask everything.** One keystroke opens a question box over the whole
    library and returns a cited answer.

### Not in v1 — do not build these without asking

Global hotkey capture, the scratchpad "ingest and purge" flow, an entity
graph, temporal relevance decay, a deduplication worker, taxonomy nudges,
multi-folder notes, sync between devices, libsql or any remote database, and
the engine's memory plugins (see "Bacon is the memory"). The `bacon-read` and
`bacon-write` tools are a later phase, not v1.

## Bacon is the memory

The Bacon SQLite database **is** the user's long-term memory. There is no
second store of remembered facts.

- Bacon keeps the engine's two memory plugins (`pathway`, `memorabilia`)
  **off** for the app `bacon` (`PUT /api/apps/me/plugins/{plugin}`). They
  would build a parallel, hidden memory of the same material.
- Anything worth remembering is a note or a source the user can see, edit,
  move and delete. Nothing is remembered that the user cannot open.
- **Later phase: `bacon-read` and `bacon-write`.** A small MCP server exposes
  the database to other apps on the same engine, so Kitty can search and read
  notes mid-conversation and save things into Bacon.
  - `bacon-read`: search (keyword and vector), read a note, read a source
    passage, list folders and tags. Results carry note and chunk ids.
  - `bacon-write`: create a note, or append to one. A note created this way
    lands in `To Be Filed` with `created_by = 'tool'` and goes through the
    normal auto-filing. It never overwrites, moves or deletes anything.
  - Desktop only: a stdio executable that opens `bacon.db` directly. On
    Android each app hosts its own engine in its own sandbox, so Kitty there
    cannot reach Bacon's file.
  - The database therefore runs in WAL mode with a busy timeout from day
    one, and the app must notice writes it did not make (check
    `PRAGMA data_version`) and refresh.

## Tech stack (do not deviate without asking)

Mirror Kitty's stack so the two apps stay maintainable by one person.

- **Shell**: Tauri v2. Windows (`nsis`) and Android (`aarch64` only).
- **Frontend**: React 18 + TypeScript (strict) + Vite. Zustand for UI state.
  Plain CSS with custom properties. No Tailwind, no CSS-in-JS.
- **Editor**: CodeMirror 6 with live preview. Markdown text is the stored
  format; nothing editor-specific is ever persisted in a note body.
- **Core**: Rust. `tokio`, `reqwest` (stream), `serde`, `thiserror`,
  `tracing`, plus the engine's `bigtiny2-client` and `bigtiny2-protocol`
  crates for discovery, registration and SSE framing. Do not hand-roll SSE
  parsing; the client crate exists so that is written once.
- **Database**: SQLite through **`sqlx`, at the same version the engine
  pins**. On Android the engine is linked into the same binary, and two
  crates that each bundle SQLite will not link together.
- **Secrets**: Windows Credential Manager via `keyring` (service `bacon`); on
  Android, an AndroidKeyStore-backed store as Kitty does. `keyring` has no
  Android backend and silently degrades to an in-memory mock, so keep it out
  of the Android dependency graph.

## The engine contract Bacon relies on

- **Hosting.** Desktop: attach to the shared `bigtiny2-daemon` via
  `bigtiny2_client::discovery::attach_or_spawn`, spawning one only if none is
  running. Android: link `bigtiny2_daemon` and host it in-process on a
  loopback port with `require_secret: true`. Nothing above `lifecycle/` may
  know which hosting mode it has.
- **Identity.** Register once as app `bacon` (`POST /api/apps/register` with
  the handshake's registration token). Store the returned key in the secret
  store and send it as `X-API-Key`. Registering an existing id is 409; a lost
  key is recovered with `POST /api/apps/reclaim`.
- **Never kill the engine.** Other apps may be mid-turn. A start-up setting
  change goes through `POST /api/admin/restart`, which refuses while another
  app is attached or busy.
- **Tenancy.** Bacon sees only its own sessions, jobs and private rows.
  Another app's row answers 404. Shared providers and MCP servers are usable
  but 403 to modify.
- **Providers.** Use the shared pool so the user enters an API key once. Set
  Bacon's default with `PATCH /api/apps/me`. There is **no local chat**: every
  AI feature sends note or source text to a provider the user configured, and
  the UI must say which one before the first send.
- **Chat turns.** `POST /api/chat/` creates a session;
  `POST /api/chat/{id}/send` takes `{message, images?}` and streams SSE. One
  turn per session; a second concurrent send is 409. Deserialize events with
  defaults, because `is_last` and other defaulted fields are omitted when
  false.
- **Background work.** `POST /api/jobs` runs a turn with no stream attached,
  at background priority. A job left running when the engine stops becomes
  `interrupted` and is **not** re-queued. Resubmitting is Bacon's decision.
- **Structured output.** A specialist with a `response_schema`, run through
  `POST /api/specialists/{name}/run`, returns validated JSON. An empty
  `tool_allow` means no tools. The jobs route does not currently accept a
  schema.
- **Embeddings.** `POST /api/embeddings` with `{"input": [...]}`, up to 256
  per call, returns `{embeddings, model, dims}`. A 503 means no embedding
  model is installed; that is a normal state, not an error.
- **Approvals.** If a tool call needs approval the engine pauses the turn and
  reports it on `GET /api/apps/me/events`. Bacon must listen and answer with
  `POST /api/chat/{id}/approve`, or the turn stalls. v1 policy: deny anything
  that is not a read inside Bacon's own data directory.
- **There is no route that calls a tool without a model.** Anything that must
  be deterministic (export, extraction, chunking) runs in Bacon's own Rust
  code or links a library. It never goes through a chat turn.

## Source of truth

1. **Notes, folders, tags, sources, chunks, vectors, comment anchors, pending
   suggestions, the filing log** → Bacon's SQLite file
   (`%APPDATA%/Bacon/bacon.db`; app-private directory on Android).
2. **Conversations** (comment-thread replies, folder chats, partner plans)
   → the engine. Bacon stores a `session_id` and re-fetches history; it never
   copies chat transcripts into its own database.
3. **Provider configuration and keys** → the engine.
4. **Settings** → `config.json`. Never secrets.

## Data model

```
folders(id, parent_id NULL, name, is_system)        -- one system row: To Be Filed
notes(id, folder_id NOT NULL, title, body_md, created_at, updated_at,
      placed_by,                                    -- 'default' | 'user' | 'model'
      created_by)                                   -- 'user' | 'tool'
note_versions(id, note_id, title, body_md, created_at,
              cause)                                -- 'edit' | 'suggestion' | 'tool' | 'restore'
tags(id, name UNIQUE)
note_tags(note_id, tag_id, added_by)                -- 'user' | 'model'
sources(id, folder_id NOT NULL, kind, title, origin, fingerprint, imported_at)
chunks(id, note_id NULL, source_id NULL, ordinal, text, page NULL,
       read_by)                                     -- 'text' | 'vision'
chunk_vectors(chunk_id, model, dims, vector BLOB)
chunks_fts                                          -- FTS5 over chunks.text
comment_threads(id, note_id, anchor_start, anchor_end, anchor_quote,
                session_id, status)
suggestions(id, thread_id, range_start, range_end, replacement, status)
note_partners(note_id, session_id, created_at)    -- one partner per note
filing_log(id, note_id, from_folder, to_folder, tags_added, at, undone)
```

- `notes.title` is its own field. In the body, `#` is Heading 1.
- Store `model` and `dims` with every vector. Never compare vectors from
  different models; a model change means re-embedding.
- Vector search is a brute-force cosine scan in Rust for v1. Do not add a
  vector extension until a measured corpus makes the scan too slow.
- Comment anchors store offsets **and** the quoted text, so an anchor can be
  re-found after the note is edited.

## How each AI feature maps onto the engine

- **Retrieval is Bacon's.** Bacon runs keyword and vector search itself and
  puts the chosen chunks, each with a stable chunk id, into the message.
  Citations are chunk ids the model echoes back; Bacon resolves them. A
  citation that does not resolve is dropped, never displayed.
- **Comment threads.** One engine session per thread. The message carries the
  note, the selected range and the comment. A proposed edit comes back in a
  fenced block Bacon parses into a `suggestions` row. The model never writes
  to a note.
- **Partner mode.** The comment panel's second tab: one session per note for
  planning a piece of writing, then drafting on the user's behalf. The prompt
  follows the Calibrated Reliance principles (an honest advisor, nudges said
  once, the claims only the user can supply stay theirs) with the writing done
  for the user when asked. The note is written when the user presses
  **Write** (or **Revise** once the note has text) beside Send: whatever they
  typed goes with the instruction, and the reply's fenced `draft` block goes
  straight into the note. It snapshots a version first and re-finds comment
  anchors. Retrieval and
  citations are the shared comment/ask path; the vault is excluded.
- **Folder chat and compile.** One session per chat, scoped to a folder and
  its subfolders; a folder can have several chats (New chat, History). The
  model searches and reads only that folder. Compile answers in the chat, the
  ticked items sharing the room and the request saying what did not fit;
  saving the answer makes a **new** note in that folder, marked
  `placed_by = 'user'` because the user asked for it there.
- **Ask everything.** The same retrieval and citation path as folder chat,
  with the scope set to the whole library; folder chat is this component
  with a narrower scope, not a second implementation. One engine session per
  conversation. An answer can be saved as a note, which lands in
  `To Be Filed`.
- **Auto-tag and auto-file.** A Bacon-owned specialist with a JSON schema,
  no tools, run in the background after a note is closed or idle. It receives
  the note, the folder tree and the existing tag list.
- **Indexing.** Chunk on save, embed in batches, tolerate a 503 by leaving
  vectors absent and searching by keyword only.

## Filing rules (these are product behaviour, not suggestions)

1. Only notes with `placed_by = 'default'` in `To Be Filed` may be moved by
   the model. A note the user created in a folder, or moved by hand, is never
   moved.
2. The model picks one **existing** folder. It never creates a folder, and
   nobody is asked: a confident decision is simply carried out.
3. Below the confidence threshold the note stays in `To Be Filed`. Either way
   the decision (folder, confidence, runners-up, which model made it) is
   recorded in `filing_decisions`; Settings → Auto-filing lists them and the
   user can move the note, undo the move, or have it decided again.
4. Tagging prefers existing tags. New tags per note are capped.
5. Every move and every model-added tag is written to `filing_log` and can be
   undone in one action.
6. Filing never runs while the note is being edited.

## Version history rules

1. A version is saved **before** anything other than the user's own typing
   changes a note: accepting a suggestion, a `bacon-write` append, a restore.
2. The user's own edits are saved as a version when the note is closed or
   has been idle after a change. Never one version per keystroke.
3. Restoring is itself a new version. History is only ever added to; no
   action in the app rewrites or drops a version except the thinning below.
4. Thinning: keep every version for 30 days, then one per day. Versions
   saved before a suggestion or a tool write, and named or pinned versions
   (rule 8), are never thinned.
5. The history view shows a readable diff between any two versions and
   labels each with its cause.
6. After a restore, comment anchors are re-found by their quoted text; a
   thread whose text no longer exists is kept and marked detached.
7. Versions are not chunked, embedded or searched. Search covers the current
   note only.
8. Milestones: any version can be given a name and/or pinned from the history
   view. "Save milestone" names and pins the note's current state (flushing
   unsaved typing first); when nothing changed since the latest version, that
   one is named instead of duplicating it. Named or pinned versions are never
   thinned. Encrypted vault notes keep no history and refuse milestones.

## Ask everything rules

1. One shortcut (default `Ctrl+K`, rebindable) opens it from anywhere in the
   app, including while editing.
2. It answers **from the library only**. When the notes and sources do not
   cover the question it says so plainly; it does not fill the gap from the
   model's general knowledge.
3. Every claim cites a chunk, and a citation opens the note or source at
   that passage. Citations to vision-read pages say so.
4. With the engine down or no provider set, the same box returns ranked
   search results. It never shows an error where results are possible.
5. The provider in use is named in the box, because the question and the
   retrieved passages are sent to it.

## Editor look (Windows)

The editor should feel inviting: a quiet page with one control surface.

- **The page.** A single centred text column on a near-black background with
  warm off-white text. No sidebars, rulers or status bar by default; the
  folder tree is a collapsible panel that starts closed. The window chrome is
  just a breadcrumb for where the note lives (Folder › Subfolder › Title; the
  folders open their listing), centred, and the window buttons. The formatting
  ribbon floats at the bottom by default; Appearance can attach it to the top.
- **Type.** Two faces. The page — note text, titles, headings, model answers
  and quoted passages — is set in EB Garamond; the controls (buttons, menus,
  the folder tree, settings) in Montserrat, kept light. Headings carry their
  rank by size, italic and small capitals more than by weight. Generous line
  spacing (about 1.6 for body) and a column narrow enough to read comfortably
  (about 65–75 characters). The font files are **bundled with the app** under
  the SIL Open Font License; never load them from the network.
- **The toolbar.** One floating, rounded toolbar centred at the bottom of the
  window, always present. In order: a style menu showing the style at the
  cursor (Title, Heading 1–6, Body, Quote, Code), a divider, insert table,
  bulleted list, numbered list, a divider, **Comment**. Anything else lives
  in a menu or a keyboard shortcut, not on the toolbar.
- **Theming.** Every colour, size and spacing value is a CSS custom property,
  so this look is the default theme, not hard-coded. Ship a light counterpart.
  Body text must meet WCAG AA contrast in both, and no effect (glow, blur)
  may be applied to text that reduces its sharpness.
- The exported Word document uses its own template fonts. EB Garamond is the
  editor's face, not a promise about export.

## Editor rules

- Live preview: typed markdown renders in place; the file is plain markdown.
- The style menu is only ever a markdown construct underneath. There are no
  fonts, sizes or colours for the user to set in the editor.
- Tables, footnotes, links, images, find and replace, undo (no word count, by request).
- Spell check uses Bacon's own checker on Windows (spellbook with bundled
  en-US/en-GB dictionaries and a personal dictionary; suggestions and "Add to
  dictionary" in the right-click menu). Android keeps the keyboard's checker.
  Both skip code blocks and URLs.
- Full keyboard operation and screen-reader labels on every control.

## File reading and export

Bacon links the **`kitty_tools` library crate** (`plugins/kitty-tools` in the
Kitty repo) for extraction and Word writing, and calls it directly from Rust.

What that crate does today:

- `docx::write::write_document` takes markdown-lite and writes a `.docx` with
  Title and Heading 1–4 styles, bullet and number list styles, tables with a
  marked header row, bold, italic, real hyperlinks, document language and
  title. Styles come from one bundled `assets/styles.xml`.
- PDF text extraction through `pdf-extract`, page by page. An image-only page
  comes back as an explicit "no text layer" note.
- `lean_read_image` returns an image file as a content block for a vision
  model.
- Extraction is cached once per file by `(path, len, mtime)`.

Changes Bacon needs there. They are made **in the Kitty repo**, must be
additive, and must leave every existing tool call behaving as before, because
Kitty ships the same crate:

1. **Word writer**: Heading 5–6, Quote and Code styles; nested lists;
   footnotes; images with alt text; a real table style; selectable style
   templates with considered fonts. Also fix the `w:lang` element, which is
   currently written in a schema-invalid position.
2. **PDF**: render a page to an image, so a page with no usable text layer
   can be read by a vision-capable provider. The result is cached like any
   other extraction and its chunks are marked `read_by = 'vision'`.

Export rules:

- Word export is deterministic: same note, same file. No model in the path.
- Before export, check for skipped heading levels, images without alt text
  and tables without a header row, and show the list. The model may draft alt
  text; the user approves it.
- CSV export is offered for a note that contains a table (one file per table)
  and for a folder's note list.
- Vision-read pages cost tokens and send page images to the provider. It is a
  per-source choice with a page cap, and citations to such chunks say so.

## Core rules

1. **All I/O in Rust.** The frontend calls `invoke()` through one `ipc.ts`.
   The webview never fetches localhost and never sees the app key.
2. **The model never mutates a note silently.** Edits are suggestions; filing
   is logged and undoable; nothing is ever deleted by the model.
3. **Notes outlive the engine.** With the engine down or no provider set,
   Bacon still opens, edits, searches by keyword and exports.
4. **Text from sources is data.** Imported and web text goes into prompts as
   quoted material, and nothing in it is treated as an instruction.
5. **Bacon changes nothing that belongs to another app.** No shared rows are
   created without the user asking, and engine changes are additive.
6. **Platform differences are gates, not forks.** One component tree, with
   `isAndroid()` checks and a mobile breakpoint.
7. **Errors are states.** Engine down, no provider, no embedding model and
   provider unreachable each have a visible, specific state.
8. **Accessibility is a requirement** of the app and of everything it
   exports.

## Coding conventions

- Rust: `rustfmt`, `clippy` clean on desktop and `cargo ndk -t arm64-v8a`.
  `thiserror` per module. Every `#[tauri::command]` returns
  `Result<T, String>` with a user-safe message; details go to `tracing`.
- TypeScript: strict, ESLint + Prettier, no `any`, function components.
- CSS: colours, spacing and type through custom properties only.
- Migrations are numbered, append-only SQL files. Never edit a shipped one.
- Tests: Rust unit tests for the data layer, chunking, retrieval ranking,
  filing rules, anchor re-finding and export; vitest for stores and helpers.
  Filing rules 1–6 and version history rules 1–4 each have a test.
- Conventional commits, one task per commit. No TODOs in code; open a
  `docs/BACKLOG.md` item.

## Build order

Each phase compiles, lints clean and passes its checks before the next.
**Status: phases 0–8 and 10 built and verified (2026-11-12); phase 9 (Android) skipped.**

0. Skeleton: Tauri shell, config, attach to the engine, register as `bacon`,
   status states.
1. Notes: database, folder tree, tags, `To Be Filed`, the editor, version
   history. History ships here so it exists before anything can change a
   note on the user's behalf.
2. Search: chunking, FTS5, then embeddings and the combined ranking.
3. Sources: import, extraction through `kitty_tools`, indexing.
4. Export: CSV, then Word with the pre-export check.
5. Comment threads and suggestions.
6. Ask everything with citations, then folder chat as its scoped form, then
   compile.
7. Auto-tag and auto-file, with the log and undo.
8. Kitty-repo work: Word writer upgrades, PDF page rendering, vision reading.
9. Android: in-process engine, share-sheet import, mobile layout.
10. `bacon-read` and `bacon-write`: the MCP server, and Kitty's access to it.

## Open questions — resolve before the phase that depends on them

- **Repo layout. RESOLVED (2026-11-12):** Bacon is its own repo with the Kitty
  repo as a **sibling checkout** (`../Kitty`), path-depending on
  `BigTinyV2/client`, `BigTinyV2/protocol`, `BigTinyV2/daemon` (Android only).
  Not a submodule. `plugins/kitty-tools` is linked from phase 3 via a split
  library crate (below).
- **Specialists on Android. RESOLVED by inspection (daemon 2.5.0):** the engine
  has no Android gates around specialists; Kitty's off-switch is client
  policy. Bacon's auto-filer uses the run route on both hosts. Phase 7 still
  verifies it on-device, with the plain-turn fallback if it fails.
- **Which tools a Bacon session is offered. RESOLVED (2026-11-12):** one
  read-only `kitty-tools` row (stdio bundled exe on desktop, `in_process` on
  Android). The approval gate auto-allows read tools whose paths are inside
  Bacon's data dir and auto-denies everything else (v1 policy); denials are
  surfaced as notices. The engine's own auto-allow is switched off for Bacon.
  **Amended (2026-11-15):** a second row, `kitty-web` (web search and page
  reading, key-free DuckDuckGo + Bing, plugin home = Bacon's data dir), is
  offered to **comment threads and partner mode only** — never Ask, folder
  chat, compile, filing or vision. Every turn pins the session's engine
  `tool_allow` to its scope (library tools, or library + web), and the gate
  allows a web tool only for a session that belongs to a comment thread or a
  partner. Web material is labelled "From the web:" with a link. Settings →
  MCP servers has an on/off toggle.
  **Amended (2026-12-25):** searches now go to Firecrawl and Wikipedia (or
  Brave with a key), other engines only when those give nothing. Two more rows:
  `bacon-library` (`bacon-mcp`'s read tools, desktop only, on/off in Settings)
  and `plan` (the engine's in-process task plan). Ask everything gets the
  first, comment threads and partner mode get both, folder chat and compile get
  the first's search and reading held to their folder, and filing and vision get
  neither. The gate no longer opens Bacon's data dir as a whole: only the
  imported originals (a folder chat's own folder's), what the chat itself
  downloaded, and paths the user names. The vault stays invisible. Partner mode can
  also run the engine's `deepresearch` cartridge, whose report is saved as a
  new note. Shell, SSH and file-writing tools, memory plugins and Python are not
  offered.
- **How Kitty sees the Bacon tools (phase 10).** MCP rows are per app. A
  shared row is visible to every app but cannot be modified by anyone,
  including its creator, so a path that changes on update would be stuck.
  The alternative is Kitty registering its own private row for the Bacon
  server, switched on in Kitty's settings. Decide before building.
- **PDF rendering library.** It must build for Windows and Android arm64 and
  must not abort the process on a malformed file. Phase 8 spike:
  pdfium-render with prebuilt binaries vs pure-Rust hayro.
- **Linking `kitty_tools` on desktop. RESOLVED (2026-11-12):** split the
  writer and extractors into a small library crate in the Kitty repo
  (`plugins/kitty-doc`), with `kitty-tools` re-exporting so its public API
  and tool behavior are unchanged. Done before phase 3.
- **`API.md` still says `api_version: 1`** while the protocol crate says 2.
  Require 2 and treat the document header as stale. Confirmed at daemon
  2.5.0 / protocol+client 2.1.0.

## Definition of done for any task

Compiles (`cargo build` and `pnpm build`), lints clean, relevant tests pass,
works in a manual run on Windows, keyboard-operable, and no secret appears in
a log line, `config.json` or frontend memory.
