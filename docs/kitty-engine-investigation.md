# Brief: why does BigTinyV2's database keep breaking on this machine?

You are working in the **Kitty repo** (`D:\Coding Projects\Kitty\Kitty`), on the BigTinyV2 engine
(`BigTinyV2/daemon`) and its in-process memory plugins (`plugins/adaptive-pathway_rust`,
`plugins/memorabilia_rust`). Two apps share one engine and one data folder: **Kitty** (app id
`kitty`) and **Bacon** (app id `bacon`, a sibling repo at `D:\Coding Projects\Kitty\Bacon`; it only
talks to the engine over its HTTP API and never opens the engine's databases).

Find the cause of the repeated database damage and runaway memory described below, fix what is
in the engine, and make the next occurrence diagnosable. Read before you change anything.

## Ground rules

- **Never delete or overwrite anything under `%APPDATA%\BigTinyV2`.** Work on copies (copy the
  `.db` together with its `-wal` and `-shm`). Every damaged file mentioned below is evidence.
- Don't kill a running `bigtiny2-daemon` without asking the user: both apps may be using it.
- Changes to the engine and plugins follow the Kitty repo's own rules (see its AGENTS.md /
  CLAUDE.md); keep existing test and conformance suites green.
- Report findings as facts vs. hypotheses. If you cannot prove a cause, say so and say what
  evidence would prove it.

## The setup on this machine

- Data folder: `%APPDATA%\BigTinyV2\` — `bigtiny.db` (+ `-wal`, `-shm`), `daemon.json`
  (discovery handshake), `daemon.log` (+ `.1`, `.2`), `encryption.key` + `encryption.key.dpapi`,
  `spawn.lock`, and per-app plugin DBs in `apps\<app>\pathway.db` and `apps\<app>\memorabilia.db`.
- **Three engine binaries can start against that one folder:**
  - Kitty's installed engine: `%LOCALAPPDATA%\Kitty\bigtiny2-daemon.exe` — **daemon 2.5.0**.
  - Bacon's installed engine: `%LOCALAPPDATA%\Bacon\bigtiny2-daemon.exe` — **2.5.1** (Kitty
    release v1.0.10, commit `8219764`).
  - Bacon's dev builds: `D:\Coding Projects\Kitty\Bacon\src-tauri\binaries\bigtiny2-daemon-x86_64-pc-windows-msvc.exe`
    — **2.5.1**.
    Whichever app starts first spawns its own; the other attaches.
- This is a development machine: dev builds are rebuilt and closed often, engines outlive the
  windows that spawned them, and engines have been ended from Task Manager several times.
- **The user's other computer runs both apps with no such problems.** Find out (ask) which
  Kitty/Bacon versions it runs and whether it ever runs dev builds — a difference there is a lead.

## What has happened (local time is UTC−5)

1. **Oct 3.** A first breakage, repaired at the time. Kept in `%APPDATA%\BigTinyV2-backup-20261003`
   and `%APPDATA%\BigTinyV2-broken-bigtiny-20261003`: `bigtiny.db` dated **Sep 12**, beside a
   **4 MB `-wal` dated Oct 3** — three weeks of writes never checkpointed into the database.
   On Nov 15 a **41 KB `bigtiny.db-wal` dated Oct 3 15:28** was still sitting beside a
   `bigtiny.db` being written that day.
2. **Nov 15 → Nov 17.** `bigtiny.db` went from **89 MB** (Nov 15 20:21) to **30 MB** (by Nov 17
   18:50) — nothing in either codebase runs VACUUM, so the file was replaced or rolled back.
   `PRAGMA quick_check`: `Freelist: size is 1 but should be 6501`, and many
   `btreeInitPage() returns error code 11` (header and pages from different moments). The engine
   failed at start with `database disk image is malformed`; retention prunes and MCP
   registration failed with it. Salvaged row by row: 27 of 86 sessions, 2,363 messages.
   Evidence: `%APPDATA%\BigTinyV2\repair-20261117-195559\original\` (the damaged set, with its
   WAL), `...\replaced\` (the files swapped out), and `...\recovered.db` (the salvage).
3. **Nov 17 19:24.** `apps\kitty\pathway.db` auto-healed at engine start
   (`pathway.db.corrupt-20261118-002401.bak`).
4. **Nov 18 18:13.** Kitty started its engine (2.5.0, PID 19276). `apps\kitty\memorabilia.db`
   auto-healed at start (`memorabilia.db.corrupt-20261118-231305.bak`). Within **26 minutes**
   that engine had **49 GB committed** (4.7 GB resident), averaged about **3 cores of CPU**, and
   pushed Windows to its commit limit — with **no chat activity at all** (no sessions or
   messages touched, nothing queued or running), and it wrote **no log anywhere**
   (`daemon.log` was untouched since Nov 17). `/api/health` said ok, no local model loaded.
   After it was ended, a Bacon-spawned 2.5.1 engine started at 18:45 and sat at a steady
   0.5 GB — but `memorabilia.db` was healed again at that start
   (`memorabilia.db.corrupt-20261118-234532.bak`).
5. **Nov 19 06:27.** An engine started on a **fresh, nearly empty `bigtiny.db`**: it seeded the
   built-in specialists, Bacon registered from scratch, and it shut down after 30 idle minutes
   (`daemon.log`). But the 22.8 MB repaired database had been put in place on Nov 17 20:05, and
   the Bacon-spawned engine from Nov 18 18:45 (PID 10996) **appears to have still been running**
   — which would make two daemons on one data folder. Something replaced or deleted the repaired
   file before 06:27. By 17:32 that new **286 KB** `bigtiny.db` was unreadable:
   `malformed database schema (pathway)` — SQLite cannot even read its schema, and an object
   named `pathway` has no business in the main database. Kept in
   `%APPDATA%\BigTinyV2\broken-20261119-173522\bigtiny.db` (there was no `-wal`/`-shm` with it).
6. **Every start** logs: `encryption.key holds a different key from encryption.key.dpapi; using
the sealed one`. Probably unrelated to page damage, but explain it.

## Where to look in the code

- `BigTinyV2/daemon/src/storage/mod.rs` — `connect` (WAL, `synchronous = NORMAL`, busy timeout,
  pool size), `retention_sweep` (prunes, then `PRAGMA wal_checkpoint(TRUNCATE)`), migrations.
- `BigTinyV2/daemon/src/discovery.rs` + the client's discovery — the spawn lock (`spawn.lock`;
  `reclaiming stale spawn lock` has been logged), `daemon.json`, and how a second daemon is
  prevented from starting against a folder that already has a live one.
- `BigTinyV2/daemon/src/plugins/db_recover.rs` (`heal_before_open`) and `plugins/host.rs` — the
  plugin-DB heal-and-swap at first open, and the per-app pathway background loop (it is handed
  the engine's own pool).
- `plugins/adaptive-pathway_rust` (`learn/host.rs`, `background.rs`, `store/`) and
  `plugins/memorabilia_rust` — anything that opens, ATTACHes or writes `bigtiny.db`, or that
  creates schema objects named `pathway`; and what a freshly healed (emptied vector index)
  memorabilia does at start — re-embedding everything is a candidate for the runaway.
- `BigTinyV2/daemon/src/bin/bigtiny_daemon.rs` — start-up, the `import` subcommand (it writes
  `data_dir/bigtiny.db`), log setup and rotation.
- Kitty's spawn of the engine (`src-tauri`) — why a Kitty-spawned engine writes no log.

## Questions to answer

1. Can two daemons end up running against the same data folder? Walk the spawn-lock and
   discovery logic for races (stale-lock reclaim while the holder is alive; a dev build and an
   installed app starting together; two different versions). If yes, what does each do to the
   other's files?
2. What can create a new `bigtiny.db`, or replace or rename an existing one, while a daemon may
   have it open? Look for a missing-file → create-fresh path, an import, or a heal routine that
   could touch the main database.
3. Where can a schema object named `pathway` come from in `bigtiny.db`?
4. Is anything different between 2.5.0 and 2.5.1 in migrations or start-up that makes it unsafe
   to alternate the two on one database?
5. What made a Kitty-spawned engine reach 49 GB and three cores with no work, and why do the
   memory plugin DBs need healing at nearly every start?
6. Why did a WAL go three weeks without a checkpoint (Sep 12 → Oct 3), and is that fixed?

## What to deliver

- A short findings report: cause(s) proven, cause(s) suspected with the evidence that would
  settle them, and anything ruled out.
- Fixes in the engine for what you prove — with tests that fail before the fix.
- Diagnosability, whatever the cause: keep enough log history that a breakage can be traced
  (rotation currently keeps three files and rotates at every start, so evidence is gone within
  hours); make a Kitty-spawned engine log to the same place; log every time the main database is
  created, healed, replaced or found damaged, and every stale-lock reclaim, with the PID and
  version of the daemon doing it.
- A guard against two daemons on one data folder, if your reading shows it is possible.
- A note for the user on whether mixing engine 2.5.0 (Kitty) and 2.5.1 (Bacon) is safe, and
  whether updating Kitty to 1.0.10 is enough on its own.
