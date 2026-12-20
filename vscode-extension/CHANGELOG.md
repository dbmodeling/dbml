# Changelog

## Unreleased

## 0.9.6 — 2026-12-20

### Added
- **Missing `dbml` CLI**: the agent view and **Connect to Database** now explain that the CLI is missing and link to the latest release page, where the standalone CLI (Linux, macOS, Windows) can be downloaded. The message is in English and Portuguese.

## 0.9.5 — 2026-12-19

### Added
- **ACP agent in VS Code (ADR 0015)**: native **Agent** view in the side bar with plan, `/` commands, diff summary, sign-in and permission prompts, plus the palette commands `Agent: connect agent`, `Agent: cancel the agent reply`, `Agent: disconnect agent` and `Agent: authenticate agent`. It uses the same Rust core as Desktop and the Web CLI through `dbml acp-bridge`.
- **Agent writes can be undone**: they are applied to the open buffer through a `WorkspaceEdit`, so `Ctrl+Z` undoes them.
- **`dbml` for the agent**: the extension runs the `dbml` on the `PATH`, installed with Desktop. The Marketplace still gets a single `.vsix` for every platform.

### Fixed
- **Shortcut for Go to Table**: it is now `Ctrl+Alt+G` / `Cmd+Alt+G` (was `Ctrl+Shift+O`, which collided with VS Code's **Go to Symbol in Editor**).
- **Edits from the Properties panel**: they now follow the same rules as edits from the diagram. A stale edit (the text changed meanwhile) is rejected and the panel is refreshed, and a rejected edit (for example, a read-only file) shows a warning instead of failing silently.

### Removed
- **Settings `dbmodeling.acpCommand` and `dbmodeling.acpArgs`** and the TypeScript ACP client (`@agentclientprotocol/sdk` dependency). The command of each agent now comes from the list discovered by the core; you can delete the old settings from `settings.json`.
- **Agent disabled** in untrusted workspaces and web hosts (`vscode.dev`).

## 0.9.4 — 2026-12-18

### Added
- **Open VSX**: the extension is published to Open VSX too, for Cursor, Windsurf and VSCodium.

## 0.9.3 — 2026-12-17

### Fixed
- **SQL import into the active schema (`#263`)**: foreign keys pointing to tables already in the active document are kept as `Ref`s; the destination is now picked before conversion.
- **Shared web bundle**: live-room fixes from `dbml run` (`#259`, `#260`, `#261`) and the public demo draft recovery (`#262`).

## 0.9.2 — 2026-12-17

### Added
- **FK target picker (`#239`)**: marking a column as `FK` in Properties infers the target table when unambiguous or opens a filterable target picker when multiple tables match.
- **CST DBML formatter (`#246`)**: formatting preserves comments, string literals, optional `Ref` operators and original line endings.

### Fixed
- **English i18n (`#238`)**, **SQL import/export round-trip (`#242`, `#243`, `#244`)**, **lint type families & `varbinary(max)` (`#245`)**, and **new table free-spot placement (`#251`)**.

## 0.9.1 — 2026-12-16

### Added
- **Collapsible table groups (`#196`)**: collapse a `TableGroup` into one block with merged relation lines and a counter; commands `Group: Collapse/Expand` (`Shift+K` in the canvas), `Groups: Collapse All` and `Groups: Expand All`, context menus, undo, live-room sync and image export as shown.
- **Canonical card detail levels (`#15`)**: diagram default + per-table overrides (`full`, `keys_only`, `collapsed`) with legacy sidecar compatibility, mixed-selection reset, Viewer read-only enforcement, and live room CRDT sync.
- **Smart alignment guides (`#16`)**: temporary alignment guide lines (`6px` edge/center snap) during active card drag, with `Alt` to temporarily bypass.

## 0.9.0 — 2026-12-15

### Added
- **Saved connections with groups**: name, group, search, drag-and-drop and reuse database connections in the `Connections` tree view and via `DB Modeling: Connect to…` (`QuickPick`), with deterministic migration of legacy per-dialect entries.
- **Target-bound SecretStorage & multi-window safety**: metadata is stored per entry in `globalState` (never synced via Settings Sync), passwords are bound to the connection target in `SecretStorage`, and remote weak-TLS connections prompt for confirmation before sending saved credentials.
- **Origin reimport & drift**: reimport or compare drift directly from the active document's origin connection without re-entering credentials.

## 0.8.0 — 2026-12-13

### Added
- **Basic canvas editing**: Copy, Cut, Paste (pure DBML with cascading offset), Duplicate, Select All, native right-click context menu (tables and canvas), column reordering in Properties (`↑`/`↓`, respecting `TablePartial` boundaries), `Alt+Arrow` / `Alt+Shift+Arrow` table movement with undo/redo, 8 Align/Distribute commands, and 3 card detail levels (`C` shortcut, persisted in the layout sidecar `"detail"`).
- **Compare with Database** (`DB Modeling: Compare with Database...`): lists where the database and the active diagram differ. Pick the differences to bring to the model in a single undoable edit, or generate the migration that updates the database. Read-only on the database. Needs `dbml` CLI 0.8.0+.
- **Generate SQL Migration** (`DB Modeling: Generate SQL Migration...`): up and down scripts from another `.dbml` file to the active diagram, for PostgreSQL, MySQL, SQLite, SQL Server and Oracle, with warnings for changes that lose data. Nothing is executed.
- **DBML 2025–2026**: `TablePartial` (`~partial`), custom properties, `Records` sample data and data lineage (`dep`).

### Changed
- Constraint and index names in exported SQL are now stable and different from previous versions. If a database was created with SQL from an earlier version, generate its migration from the database, not from two files.

## 0.7.1 — 2026-12-09

### Added
- **Direct P2P room: automatic reconnect.** If the direct link fails to open or drops, it retries up to 3 times (2 s, 5 s, 10 s) reusing the invite and answer already exchanged, with no new codes to paste. The status shows *Retrying (2/3)…*; after the last attempt: *Could not connect. Create a new invite.* Other pending invites stay valid.

### Fixed
- Direct P2P room no longer fails right away (`DTLS timeout: connect`) when the answer is pasted more than ~40 s after the invite, as happens when exchanging codes between two computers.
- Browser guests no longer give up after ~30–40 s while waiting for the host to paste the answer; the invite validity governs the wait.

### Changed
- The minimum `dbml` CLI version is now 0.7.0 (the first with `dbml rtc-edge`). The CLI ships inside the DB Modeling desktop app package and is updated together with it.

## 0.7.0 — 2026-12-09

### Added
- **P2P Live Rooms (WebRTC)**: a new hosting option next to relay and local network.
  - **P2P room with signaling relay** (`Collaboration: Host P2P Room`): guests join through the relay and, after the first sync, upgrade to a direct WebRTC DataChannel with the host. If the direct link cannot be opened or drops, the room keeps running over the relay without losing edits. Status per participant: *Via relay*, *Connecting direct…*, *Direct (P2P)*.
  - **Direct P2P room without a server** (`Collaboration: Invite Without Server` / `Collaboration: Accept Guest Answer`): host and guest exchange a signed, single-use, time-limited invite and an answer code over any channel.
  - `Collaboration: Toggle Direct Connection (P2P)` and `Collaboration: Force Relay`.
  - In VS Code the WebRTC transport runs in the `dbml rtc-edge` helper of the CLI; vscode.dev guests stay on the relay and share the room with direct guests.
  - Payloads stay end-to-end encrypted (AES-256-GCM) over the DataChannel too.
- New settings: `dbmodeling.collab.p2p.allowAsGuest` and `dbmodeling.collab.p2p.stunServers` (at most 2 public STUN servers by default; an empty list disables STUN).

## 0.6.0 — 2026-12-08

### Added
- **Live Rooms**: real-time collaborative modeling with Desktop, the web workbench (`dbml run`) and other VS Code users in the same room.
  - Host via a relay (`dbmodeling.collabRelayUrl`) or on the local network (starts `dbml relay`), or join by pasting an Editor/Viewer invite link.
  - Live text sync with the `.dbml` document, plus table positions, colors and group state through the layout sidecar (only the host writes to disk).
  - Peer cursors, selection halos and **Follow** mode in the diagram; **Participants** view, status bar item and `DB Modeling: …Live Room` commands.
  - Viewer links are read-only: local edits are reverted and drags are refused.
  - End-to-end encryption (AES-256-GCM): the key travels only in the invite link `#hash`; relays never see plaintext.
- New settings: `dbmodeling.collabDisplayName` and `dbmodeling.collabRelayUrl`.

## 0.5.0 — 2026-12-08

### Added
- Native VS Code UI layout for the DB Modeling extension (ADR 0012):
  - Dedicated SVG diagram webview (`dist/diagram.js`) following `--vscode-*` theme tokens across Light, Dark, and High Contrast themes.
  - Native Activity Bar Tree Views (**Schema**, **Relationships**, **Problems**, **Connections**) with bidirectional selection sync. The old **Files** view was replaced by the **Open DB Modeling** action (it lists the workspace schemas when there is more than one).
  - `dbmodeling.defaultEditor` accepts `both`: opening a `.dbml` shows the text and the diagram as two tabs.
  - Native `editor/title` toolbar actions, Command Palette commands, non-colliding keybindings, and **Go to Table…** QuickPick.
  - Side-by-side native DBML text editor (**Open DBML Beside**), **Problems** diagnostics integration, and native Status Bar items (validity, counts, zoom QuickPick).
  - Native QuickPick/InputBox flows for **Import SQL DDL**, **Connect to Database** (using `SecretStorage`), and **Export** (DBML, SQL, Mermaid, PNG, JPEG, SVG).
  - Properties inspector generating minimal CST-preserving DBML patches via `dbml-wasm`.
  - Native Getting Started walkthrough (`contributes.walkthroughs`).

### Changed
- The **Properties** view moved to the Secondary Sidebar (`viewsContainers.secondarySidebar`); minimum VS Code is now 1.106.
- Properties form follows the prototype: table header, Group, Header color swatches, Note, Columns list with count/PK icon and a primary **Add column** button; empty state with **New table** and **Import SQL DDL**. English and Portuguese (pt-BR) texts.

### Fixed
- Selecting a table, enum or relationship in the diagram now shows its properties even after the focus moves to the Properties view; the view is revealed on selection without taking focus.

### Removed
- Removed the embedded `canvas-web` workbench (`dist/canvas-web.js`, `mountWorkbench`, `DbModelingCanvasLib`, `VsCodeTransport`) and legacy webview-only handlers (`save_session`, `save_guide_state`, `check_cli`, `git_base`, `acp_command`, `open_file`, `new_file`).
- ACP agent and Git `HEAD` visual diff are deferred to a future extension release.
