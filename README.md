# Bacon

**A local-first markdown notebook with word-processing features aimed at drafting—for Windows.**

Following the principles underlying [Calibrated Reliance](https://github.com/hc-adz/callibrated-reliance), Bacon uses AI as an editor and writing partner, not a substitute for your judgement. It learns your style and editorial preferences to give better feedback—storing what it learns in an ordinary note you can read, edit, and control. And it uses ambient AI in the background to help keep your work organized in folders and tags.

Bacon is AI platform-agnostic and makes it as easy as possible to configure your own API key across most major providers (as well as local models). It is also the notebook companion to [Kitty](https://github.com/adz-projects/Kitty), sharing the same local **BigTiny V2** engine so both apps can reuse your configured model providers, API keys, and local embeddings without duplicating setup.

---

## Features

### A distraction-free markdown editor aimed at drafting

- **Live-preview editing** powered by CodeMirror 6—plain Markdown on disk, word-processor feel while typing (headings, lists, task items, quotes, smart typography, code blocks, auto-linked URLs, and footnotes).
- **Editable tables** rendered inline as interactive grids with column alignment and spreadsheet/HTML paste support.
- **Built-in spellcheck** (en-US / en-GB + personal dictionary), live word/character/reading-time count, section jump markers, and multi-window editing (`Ctrl+N`).
- **Version history & inline Diff mode** to compare your live note directly against earlier snapshots and restore any version.
- **Six themes** across Classic (EB Garamond), Modern (Open Sans), and CLI (monospace) styles in light and dark modes.

### AI as an editor and writing partner

- **Comment threads:** highlight any passage to start a grounded thread. The model checks your other notes and sources first, cites passages inline, and can propose targeted edits you accept or reject one by one.
- **Writing partner:** plan a piece in conversation beside your note, draft or apply scoped revisions (reviewed as pending suggestions or accepted together), save spin-off drafts as new notes, run a structured **Critique** that leaves the judgment calls to you, or send a question to **Deep research**, which searches the web for several minutes and saves a report with its sources as a new note.
- **Style Calibration:** tag examples of your own writing to build a personal style sheet—an editable note in your library—that incorporates recurring patterns from the edits you accept, revise, or reject.
- **Ask everything & Folder chat:** open a docked panel to query your entire library, or chat with a single folder that never looks outside it, jump directly to cited passages, compile sources into a new note, or ask Bacon to organize folders and notes (with one-click undo).
- **Platform-agnostic models:** bring your own API key for Anthropic, OpenAI, OpenRouter, Ollama, or self-hosted OpenAI-compatible endpoints, choose models and reasoning effort per task (Comments, Writing partner, Ask, Organizing), and set automatic fallbacks.

### Ambient organization, sources & hybrid search

- **Folders + tags:** a hierarchical folder tree (each note lives in one folder) paired with flat, many-per-note tags.
- **To Be Filed & ambient auto-filing:** new notes land in `To Be Filed` and are quietly tagged and filed in the background using your configured model (or optional local decision model), with a filing log and one-click undo.
- **Source import:** bring in PDFs, Word (`.docx`), ODT, PowerPoint (`.pptx`), Excel/CSV, web pages, HTML, plain text, subtitles, and images. Sources are converted to structured markdown, indexed alongside your notes, and can be annotated with margin notes or converted into editable notes.
- **Vision reading:** transcribe scanned PDF pages and image sources on demand with any vision-capable model.
- **Hybrid search:** instant SQLite FTS5 keyword search combined with optional local vector embeddings (EmbeddingGemma via LiteRT) ranked with Reciprocal Rank Fusion.
- **Reference lookup:** select a DOI, ISBN, or book citation to look up bibliographic metadata and format it in APA 7, MLA 9, or Chicago 17.

### Private by design: The Vault

- Move sensitive notes into the **Vault** to keep them structurally invisible to every AI feature, search index, auto-filer, and MCP tool. Bacon lists earlier chats that were sent the note's text, so you can delete them too.
- Optionally encrypt Vault notes at rest with a passphrase (**Argon2id + AES-256-GCM**) and configurable auto-lock.

### Export

- **Word (`.docx`):** deterministic, well-styled export for single notes or entire assembled folders (with pre-export checks and automatic heading hierarchy).
- **PDF:** print-styled PDF export in Letter or A4 with optional running titles and page numbers.
- **Markdown & CSV:** export notes, tables, source text, or folder inventories.

### Use your notebook from other apps (`bacon-mcp`)

Bacon ships with **`bacon-mcp`**, a local stdio [Model Context Protocol](https://modelcontextprotocol.io) server that lets external desktop AI apps search and read your notes and sources—or create and append notes (never overwriting, moving, or deleting, and never exposing the Vault).

In **Settings → MCP servers → Install Bacon MCP**, you can:

- **Install with one click** for [Kitty](https://github.com/adz-projects/Kitty/releases) and **Claude Desktop**.
- Copy ready-to-paste setup commands and configs for **Claude Code**, **Cursor**, **LM Studio**, **ChatGPT / Codex**, and any other local stdio MCP client.

---

## Download

Grab the latest signed Windows installer from the [Releases](https://github.com/adz-projects/bacon/releases) page.

---

## Building from source (Windows)

### Prerequisites

- [Rust](https://rustup.rs/) (1.80+)
- [Node.js](https://nodejs.org/) + [pnpm](https://pnpm.io/) (v11)
- A sibling checkout of [`adz-projects/Kitty`](https://github.com/adz-projects/Kitty) at `../Kitty` (Bacon path-depends on `BigTinyV2`, `kitty-doc`, and `kitty-critique`, and copies the shared engine/plugin binaries from it).

### Setup & development

```powershell
# 1. Install frontend dependencies
pnpm install

# 2. Copy BigTiny V2 + plugin binaries from ../Kitty and build bacon-mcp
.\scripts\fetch-binaries.ps1

# 3. Start the desktop dev loop (Vite + Tauri)
pnpm tauri dev
```

### Tests, lint & release build

```powershell
# Frontend
pnpm test
pnpm lint
pnpm build

# Rust (stop any running BigTiny/Bacon instance first so sidecars aren't locked)
cd src-tauri
cargo test
cargo clippy --all-targets

# Signed Windows NSIS installer (requires local signing config)
pnpm build:signed
```

---

## Tech stack

- **Shell:** Tauri v2 (Windows NSIS)
- **Frontend:** React 18, strict TypeScript, Vite, Zustand, CodeMirror 6, plain CSS custom properties
- **Backend:** Rust (`tokio`, `reqwest`, `sqlx` / SQLite in WAL mode, `spellbook`, `keyring`)
- **Engine & Document Libraries:** `bigtiny2-client` / `bigtiny2-protocol`, `kitty-doc`, and `kitty-critique` from [`adz-projects/Kitty`](https://github.com/adz-projects/Kitty)

---

## License

BSD 3-Clause — see [LICENSE](LICENSE).
