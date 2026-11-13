# AGENTS.md — Bacon

## Repo state

- Phases 0–8 and 10 of the spec are built: Tauri shell + engine attach, providers/MCP settings, notes/folders/tags, CodeMirror editor, version history, chunking + FTS5 + embedding search (RRF), source import (files/web/paste) via the `kitty-doc` library, deterministic Word/CSV export with pre-export checks, comment threads + edit suggestions, ask-everything/folder chat/compile with citations, auto-tag/auto-file with the filing rules engine, vision reading + upgraded Word writer (phase 8), and the `bacon-mcp` server (phase 10). Phase 9 (Android) is deliberately skipped; `docs/BACKLOG.md` tracks deferred items.
- `bacon - CLAUDE.md` (note the space in the filename) is the authoritative spec. Read it before any task; do not restate or override it here.
- For engine route shapes, `BigTinyV2/API.md` in the Kitty repo wins over the spec. Require `api_version: 2`; the doc header saying 1 is stale. Engine verified at daemon 2.5.0 / protocol+client 2.1.0.

## Cross-repo dependencies

- Kitty is a **sibling checkout** at `../Kitty` (decision locked; not a submodule). Path deps from `src-tauri`: `../../Kitty/BigTinyV2/{client,protocol}`, `daemon` Android-only, and `../../Kitty/plugins/kitty-doc` (the document library split out of kitty-tools in phase 3).
- **kitty-doc** holds docx read/write, PDF/Excel/text extraction and the document cache; `kitty-tools` re-exports it at the original paths. Changes are made in the Kitty repo, must be additive, and must keep kitty-tools' conformance suites green (Python oracles: python-docx/pymupdf/openpyxl). The docx writer uses fixed zip timestamps — Word export is byte-deterministic; don't reintroduce a clock.
- `sqlx` is pinned `=0.8.6` to match the engine's resolved version (one `libsqlite3-sys` on Android). If the engine bumps sqlx, bump this pin in the same change.
- **calamine 0.26.1 breaks with zip ≥ 2.6**: both Bacon's and kitty-doc's locks pin `zip 2.4.2` (`cargo update -p zip@2.x --precise 2.4.2` after any lock refresh).
- Use `bigtiny2-client` for discovery, registration, and SSE framing; never hand-roll SSE parsing. `SSEEvent.recoverable` defaults to **true** when omitted; `is_last` is omitted when false.
- `keyring` has no Android backend (silently degrades to an in-memory mock); it is gated out of the Android dependency graph. Android secrets go through `src/android/secrets.rs`.

## Locked stack — do not deviate without asking

Tauri v2 (Windows nsis, Android aarch64 only) · React 18 + strict TypeScript + Vite · Zustand · plain CSS custom properties (no Tailwind, no CSS-in-JS) · CodeMirror 6 · Rust core (tokio, reqwest, serde, thiserror, tracing) · SQLite via sqlx.

## Commands

| Command                                                                   | Where        | What                                                                                                                                  |
| ------------------------------------------------------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------- |
| `pnpm install`                                                            | root         | Frontend deps (pnpm 11; `allowBuilds` for esbuild lives in `pnpm-workspace.yaml`, NOT package.json)                                   |
| `.\scripts\fetch-binaries.ps1`                                            | root         | Copy engine + kitty-tools + LiteRT DLLs from `../Kitty` into `src-tauri/binaries` (gitignored, ~230 MB). Required after a fresh clone |
| `pnpm tauri dev`                                                          | root         | Full dev loop (Vite :1420 + Rust)                                                                                                     |
| `pnpm build` / `pnpm lint` / `pnpm test`                                  | root         | `tsc && vite build` / eslint+prettier / vitest                                                                                        |
| `cargo build` / `cargo test` / `cargo clippy --all-targets` / `cargo fmt` | `src-tauri/` | Rust                                                                                                                                  |
| `cargo run --example attach`                                              | `src-tauri/` | Diagnostic: attach/spawn the engine standalone                                                                                        |
| `cargo ndk -t arm64-v8a --platform 26 check --lib`                        | `src-tauri/` | Android gate — **not yet runnable here: no NDK installed** (BACKLOG)                                                                  |

## Gotchas (each one cost real debugging)

- **Stop the running engine before `cargo build`/`test`**: tauri-build re-copies the sidecars into `target/debug`, and a running `kitty-tools.exe` child locks its copy → `Access is denied` in build.rs.
- **The daemon imports the LiteRT DLLs** — they must sit beside the daemon exe or be on PATH. `default_bigtiny_launch()` prefers the `src-tauri/binaries` copy (DLLs beside it) over the exe-adjacent copy `tauri dev` drops in `target/debug` (no DLLs → instant `STATUS_DLL_NOT_FOUND` death). Release bundles the DLLs via `bundle.resources`.
- **A real daemon binary takes no args**; only the `cargo run` dev fallback carries manifest args. Never mix the two.
- Don't set `RUST_LOG` when smoke-testing spawns: the daemon inherits it and its own logs go silent.
- **Drag and drop**: never use HTML5 `draggable`/`ondrop` for in-app moves. Tauri's native file-drop handler (needed for OS file paths) makes WebView2 swallow every in-page HTML5 drag on Windows. In-app moves (notes, sources, folders) use pointer events in `src/lib/dnd.ts` with `data-drop-folder` targets; OS file/folder drops use `onDragDropEvent` in `NotesView.tsx` (physical-pixel positions ÷ `devicePixelRatio`). Keyboard paths: the note/source folder `<select>` and the folder "Move to…" dialog.
- Engine rows: `args`/`env`/`headers` arrive as JSON-**string** columns, `enabled` as int, and nulls are explicit — `bigtiny/mcp.rs::parse_server` normalizes all of it.
- Embeddings: `POST /api/embeddings` 503 = no model installed = **normal** keyword-only state, never an error. The model (EmbeddingGemma 2 `.litertlm`, Apache 2.0) loads at daemon spawn via `BIGTINY_LITERT__*`; a fresh download needs an engine restart when Bacon was the spawner. Bacon falls back to Kitty's models dir read-only.
- Shared daemon rules: never kill it; never set a per-app `BIGTINYV2_DATA_DIR` on desktop; per-app settings via `/api/apps/me/*`, never spawn env; memory plugins (`pathway`, `memorabilia`) are explicitly disabled for app `bacon` at every attach.
- Identity: app id `bacon`, keyring service `bacon`, config dir `%APPDATA%/Bacon`. Never reuse Kitty's — registering as `kitty` would reclaim its identity.

## Conventions that differ from defaults

- All I/O in Rust; the frontend calls `invoke()` through one `src/lib/ipc.ts`. The webview never fetches localhost and never sees the app key.
- Every `#[tauri::command]` returns `Result<T, String>` with a user-safe message; details go to `tracing`. Secret-touching commands are async (Android looper deadlock).
- Migrations are numbered, append-only SQL files in `src-tauri/migrations`; never edit a shipped one. DB runs WAL + busy timeout; `PRAGMA data_version` watcher emits `db://changed`.
- No TODOs in code — open a `docs/BACKLOG.md` item. Conventional commits, one task per commit.
- Filing rules 1–6 and version history rules 1–4 (spec sections) each require a test. Version rules 1–4 are tested in `db/versions.rs`; filing rules 1–6 in `filing.rs`.
- Search/indexing: chunk ids are deterministic (`note:{id}:{ordinal}` / `source:{id}:{ordinal}`); vectors carry model+dims and are never compared across models; ranking is RRF (k=60) over FTS5 bm25 + cosine. Reindex runs off the save path; the embedding sweep is single-flight.
- Chat: one engine session per thread/conversation; Bacon stores `session_id` and re-fetches history, never copies transcripts. SSE via `bigtiny2-client` framing; turns stream on `comment://`/`ask://` events. Note/source text in prompts is quoted data, never instructions.
- Anchors/suggestions: offsets are UTF-8 **bytes** end to end; the frontend converts CodeMirror's UTF-16 positions at the boundary (`lib/offsets.ts`). Accepting a suggestion snapshots a version first (cause `suggestion`), then re-finds every anchor by quote; vanished anchors detach, never delete.
- AI context lives in `src-tauri/src/library.rs`, shared by Ask everything, folder chat and comment threads: the `LIBRARY_GUIDE` (data model, how to cite), the per-turn **library map** (folder tree + every note/source with ids), retrieval (`retrieve_context`: OR-ed natural-language FTS5 query + vectors, the previous question as a follow-up cue, titles/folders named in the question pulled in) and citation resolution. Don't build a second prompt/retrieval path. Every prompt ends with the user's words in `<user_message>` tags; `chat::display_text` unwraps them so history never shows the prompt, and assistant citations are re-resolved from `[chunk:ID]` in history so chips survive reloads.
- Comment threads: retrieval first (other notes/sources, cited `[chunk:ID]`), then the note, then own knowledge — which the prompt requires to be labelled "From my own knowledge (not from your notes):". Anchors are CodeMirror decorations (`editor/commentAnchors.ts`) mapped through every edit; the live positions are persisted after each save via `sync_thread_anchors`; restore and accept re-find anchors (accept re-anchors the thread onto the replacement). The prompt sends the WHOLE note with the selection wrapped in `[[SELECTED]]…[[/SELECTED]]` (`mark_selection`) so the model judges it in context, and the panel saves the note first (`onBeforeSend`). Thread status is `open | detached | resolved`: ✓ resolves (archives; never revived or detached by refind/sync, shown under "Resolved", reopenable), ✕ deletes the thread, its suggestions and its engine session. An external whole-doc replace carries the `externalReplace` annotation so ranges are cleared and re-pushed, never mismapped.
- Editor formatting (`editor/formatting.ts`, pure rules in `lib/markdown.ts` + `lib/linkify.ts`): the markdown parser is **GFM** (`markdownLanguage`) so strikethrough, tables and bare URL/email nodes exist. Marks are `**bold**`, `_italic_`, `~~strike~~`, `` `code` `` — no underline/emoji/mention by decision. The bottom bar mirrors Slack's composer (+ heading menu, table, comment); selecting text shows a popup (B/I/S/link/comment) via a CodeMirror tooltip. Addresses auto-link on space/Enter/paste as `[x](x)` (never in code or existing links); bare ones already in a note render as links via the `URL` node. Web links open with Ctrl/Cmd+click (plain click in read-only views); `bacon-source:` links open on click. Inline `[label](url)` shows as the label unless the cursor is inside it (lezer gives inline links no `LinkLabel` node — don't look for one).
- Section jump (`SectionJump.tsx`): faint per-heading lines at the page edge (names on hover/focus); headings come from `extractHeadings` (ATX only, skips fences), the active one from the scroll position (`onViewportTop`), jumping via `controller.jumpTo`. Don't turn it into a sidebar outline — that was a decision.
- Word assembly of a folder (`export.rs::assemble_document`, `commands/export.rs`): pure over `AssemblePart`s — note title = heading, the note's own headings shift down beneath it, subfolder names become headings (empty ones skipped), footnote labels are prefixed per note so they cannot collide. Order is title / oldest / newest (ties by id) — always deterministic.
- Cite (`reference.rs`, `lib/reference.ts`, `lib/citation.ts`, `CiteDialog.tsx`): the bubble shows **Cite** only when the selection is a DOI, a valid ISBN, or a whole-line author-and-title (`guessReference`). Rust validates again and looks it up (Crossref + DataCite for DOIs/articles, Open Library + Google Books for books; the selected text is the only thing sent, only on the user's click). The JSON→`Reference` mappers are pure and fixture-tested; the live test is `#[ignore]`d (`cargo test -- --ignored live_`). Formatting (APA 7 / MLA 9 / Chicago 17, markdown with `_italics_` and `[url](url)`) is pure TS; titles are as published, no place of publication. Style preference is `config.citation_style`.
- Keyword search: `chunks_fts` is porter-stemmed (migration 0004, derived data). Plain `keyword()` is AND-then-OR; question paths use `keyword_any` (stopwords dropped, OR).
- Filing: the model proposes, `filing.rs` decides (rules 1–6). The `bacon-filer` specialist (schema on the definition, `tool_allow: []`) is upserted at every attach; runs on note close/idle only. Specialist failure falls back to a plain JSON turn with one retry.
- Settings writes go through `patch_config` (changed fields only; explicit `null` clears). The `useConfigDraft` hook rebases unsaved edits on `config://changed`.

## Workflow

- Follow the spec's build order (phases 0–10); each phase compiles, lints clean, and passes checks before the next.
- Do not build anything in the spec's "Not in v1" list without asking.
- Resolve the spec's "Open questions" before the phase that depends on them.
- Platform differences are gates (`isAndroid()` + mobile breakpoint), not forks.
- Definition of done: compiles, lints clean, relevant tests pass, manual run on Windows, keyboard-operable, no secret in logs, `config.json`, or frontend memory.
