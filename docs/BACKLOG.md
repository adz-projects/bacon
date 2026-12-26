# Backlog

Deferred items, per the spec's "no TODOs in code" rule. Each names the phase
that owns it. Phases 0–8 and 10 are built; phase 9 (Android) is skipped.

## Leftovers from phases 0–8

- Bare addresses typed or imported before auto-linking exist as plain text in the
  note; they render as links but are exported as plain text, not Word hyperlinks.
- Download polish: wire `RetryBudget` (stall recovery) from `models/download.rs`
  into the embedding download; partial-download management UI (list/delete).
- Web import keeps `<article>`/`<main>` (else the body without nav/header/footer/aside)
  and converts it with htmd; a full Readability port (e.g. dom_smoothie) would
  improve messy pages. Pages rendered by JavaScript import nearly empty.
- PDF import reads line positions and type sizes but not font weight (pdf-extract's
  `OutputDev` does not pass the font): a bold run-in subheading at body size stays
  in its paragraph. Tables flatten to lines (cells on one baseline join with a
  space); footnotes stay where they are drawn; a drop cap beside a byline can
  join the byline; a paragraph broken by a page or column end whose next part
  starts with a capital is split there. An optional local Docling server (docling-serve),
  enabled in Settings with its address and falling back to the built-in path,
  would add layout-model reading order, tables and OCR. Desktop only; a stack
  decision (ML models in the import path), not yet taken.
- Legacy `.doc`/`.ppt`/`.rtf`/`.epub` are not imported (a clear error names the
  format to save as). Images inside Word/ODT files show as placeholders, not pictures.
- Source citations open the viewer but do not scroll to the page marker yet;
  note citations do scroll (revealText).
- Filing triggers on close/idle of the note itself and on external writes
  (tool-created notes); no manual "File all" backfill action yet.
- Bundle size: main chunk ~850 kB (CodeMirror + React). Code-split if it matters.
- NSIS uninstall hook purging `%APPDATA%/Bacon` (Kitty has `nsis-hooks.nsh`).
- Spellcheck: Bacon's own checker (spellbook, en-US/en-GB + personal dictionary)
  now runs on desktop and skips code/URLs per-range. Remaining: table cells still
  use the webview checker (their own `spellcheck` attribute); Android keeps the
  keyboard's checker — wiring spellbook into the long-press menu is deferred.
- Interactive approval UI (v1 auto-denies per spec policy; denials surface as
  toasts). `state::PendingApproval` + the pending map are the seam.

## Leftovers from phase 8 (vision + writer)

- Vision reading transcribes image-only pages only (by design); text pages
  keep their extracted text. A "re-read everything with vision" mode is not
  implemented.
- Alt-text drafting resolves image targets against the kept originals in the
  data dir; note-relative image paths outside that dir may not resolve.
- Word writer templates: Default (Montserrat + Open Sans grayscale) and Serif
  (Georgia) ship; more considered templates can be added as `styles_*.xml` assets.
- PDF rendering uses hayro (pure Rust). Very complex PDFs may render
  imperfectly; a failed page is reported, never aborts the process.

## Leftovers from phase 10 (bacon-mcp)

- `bacon-mcp` vector search reads Bacon's app key from the OS secret store
  (Windows keyring); other platforms degrade to keyword-only.
- The Kitty Bacon card auto-resolves the sibling Bacon build path; a packaged
  install needs the path set explicitly.
- bacon-mcp opens bacon.db directly; schema changes must keep its raw SQL in
  step (it does not run the app's migrations).

## Leftovers from ranked providers and the vault

- Failover covers chat turns only. The filing specialist run (`/api/specialists/…/run`) is placed by the
  engine's own scoring, not Bacon's ranking; its plain-turn fallback does follow the ranking.
- The vault is not searchable (in-app search is the model index). A title/body search of an unlocked vault
  would need its own non-model index.
- Moving a note into the vault offers to delete the other chats that were sent its text
  (`commands/quoting.rs`), whole; it cannot take one note out of a chat that is kept, and a note moved
  before 2026-12-25 was never checked. Encrypting scrubs the database file best-effort (`VACUUM`), not free disk space.
- Notes locked by auto-lock drop any keystrokes still inside the 600 ms save delay.
- Vault notes that contain images keep the image files unencrypted on disk.
- Accepting a suggestion and restoring a version are serialized per note (`db::note_lock`) and claim
  atomically, but are still several transactions: a crash mid-way can leave the note rewritten without
  its re-anchoring. A single transaction needs tx-aware `notes::update`/`snapshot_if_changed`.
- Reasoning effort for comments is sent as chosen (default `low`) and dropped for a card whose model
  rejects it (`effort_rejected`). Kitty's per-model ladder detection (`bigtiny/effort`, ~1.9k lines with
  its OpenRouter catalog client) is not ported, so the setting cannot list only the levels a model offers.
- Model downloads still write each streamed chunk with blocking `write_all` on the async runtime
  (`models/download.rs::append_stream`); the final hash now runs on a blocking thread.

## Leftovers from partner critique

- Since critique runs on the engine's `critique` cartridge, its findings are not marked in the note as
  comments and no passage is protected: the cartridge returns the memo alone. It needs a findings block
  in the cartridge's output (BigTiny); `critique::mark` is still here to read one.

- The critique always runs solo (`Delegation::Solo`, guides inlined, ~30 KB on the brief turn when the
  genre is open). Kitty arms a panel of hosts so each lens is a fresh `critic` delegate and the
  argument lens runs on two models; Bacon has no specialists. A panel could use the partner model plus
  its fallback.
- A finding whose quote the model bent beyond whitespace and quote marks (dropped markup, an ellipsis)
  is not marked; the memo still lists it and the toast counts it.

## Leftovers from library search, task plans and deep research

- Deleting a folder leaves its chats without one, so they turn up in Ask's History and answer from the
  whole library from then on.
- `sources` originals are open to Ask, comments and the partner as a whole; only folder chat is held to
  some of them.
- A research report's sources are links in its text. They are not saved as Bacon sources, so a later
  chat can cite the report but not the pages behind it.
- `note_context` works out what the engine still sends from a copy of its token budget
  (`agent/compaction.rs`, `live_tail_budget`). An engine route that said which rows went into the last
  prompt would replace the copy.
- Library search needs `bacon-mcp.exe`, so Android has none until the server can run in-process.

## Leftovers from the editor polish

- Pictures no note uses any more stay in `%APPDATA%/Bacon/images` (undo and version history may still
  want them). A sweep should drop those in no note body and no kept version.
- Moving a note with pictures into an encrypted vault encrypts its text, not the picture files. (New
  pictures are refused there.)
- Word export writes every numbered list with one `numId`, so a second list carries on from the first.
  Needs a change in kitty-doc's writer (Kitty repo).
- A picture's description (alt text) can be set only by editing the note outside Bacon.
- Undoing "code block" on formatted text is the only way back to its formatting: the block takes the
  text as it reads.

## Phase 9 — Android (skipped)

- `gen/android` scaffold (com.bacon.app, minSdk 26, SecretStore.kt, BaconPlugin,
  share intents), gradle LiteRT AAR extraction, mobile layout pass.
- **Install the NDK** — the Android clippy/check lane has never run on this
  machine; all Android-gated code is unverified beyond compilation on desktop.
- Verify the filer specialist run route on the in-process engine (research
  says it works; Kitty's off-switch is client policy). Fallback already
  implemented: plain JSON turn with one retry.
- CI mirroring Kitty's (desktop + AAB + lint + version checks).
- Ask everything's library changes keep their Undo in memory only: after a
  restart an earlier batch can no longer be undone (note titles are not in
  version history). Persist batches if this turns out to matter.
