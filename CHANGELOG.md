# Changelog

All notable changes to **DB Modeling** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.9.6] — 2026-12-20

### Added
- **Standalone `dbml` CLI (#310, #280):** every stable release now attaches `dbml-<version>-<target>.tar.gz` (`.zip` on Windows) with a `.sha256` file, for Linux x64 and arm64 (static musl binary), macOS Apple Silicon and Intel, and Windows x64. It is for people who use the Microsoft Store copy, only the VS Code extension, or CI. It is unsigned, does not update itself, and is not part of the auto-update manifest.
- **VS Code:** when the `dbml` CLI is missing (agent view or database connection), the extension explains it and offers a button to the latest release page, in English and Portuguese.
- **Homebrew (#313):** `brew install --cask dbmodeling/tap/db-modeling` installs the Desktop app (Apple Silicon) and `brew install dbmodeling/tap/dbml` installs the standalone CLI (macOS and Linux), from the new `dbmodeling/homebrew-tap` tap. Every stable release rewrites the cask and the formula with the new version and SHA-256 (`scripts/render-homebrew-tap.sh`, job `publish-homebrew`); pre-releases do not touch the tap. The app is still unsigned and not notarized, so macOS may need `xattr -dr com.apple.quarantine`.
- **Getting help (#311):** issue forms for problem reports and improvement ideas, GitHub Discussions for questions, and a **Report a problem** action in the command palette (Desktop, Web and VS Code) that opens the problem form with the version, system and modality filled in. The link never carries the schema, the sidecar or file names.

### Changed
- **Static musl build:** on `target_env = "musl"` the password vault builds `libdbus` from source (`dbus` feature `vendored`), so the Linux musl binary has no system library to install. The glibc packages still link the system `libdbus-1`.

### Removed
- **BREAKING — VS Code extension distribution (#308):** the extension is now distributed only through the VS Code Marketplace. Releases no longer attach `dbmodeling-vscode-<version>.vsix` (nor list it in `SHA256SUMS.txt`), and the Open VSX publishing added in 0.9.4 (#272, `publish-openvsx` job, `OVSX_PAT`) is gone. Installs made from a `.vsix` now update through the Marketplace: install **DB Modeling** (`dbmodeling.dbmodeling-vscode`) from it. The `.vsix` is still packaged in CI as an internal artifact for the Marketplace job, and you can build one locally with `npx @vscode/vsce package`. The extension stays in Preview.

## [0.9.5] — 2026-12-19

### Fixed
- **ACP agents (Desktop, Web CLI and VS Code):** installing, starting, authenticating and resuming sessions of ACP agents, permission prompts, streaming and agent writes to the schema were fixed (change `corrigir-agentes-acp`). Agent files are guarded against writes outside the workspace and to layout sidecars.
- **VS Code Go to Table shortcut:** now `Ctrl+Alt+G` / `Cmd+Alt+G`, because `Ctrl+Shift+O` collided with VS Code's Go to Symbol in Editor. Edits from the Properties panel now warn when the editor rejects them and refresh the panel when they were based on stale text.

### Changed
- **VS Code agent (ADR 0015):** the extension no longer ships its own TypeScript ACP client. It starts `dbml acp-bridge`, the same Rust core used by Desktop and the Web CLI; agent writes go through a `WorkspaceEdit`, so `Ctrl+Z` undoes them. It runs the `dbml` on the `PATH` (installed with Desktop); the Marketplace still gets a single `.vsix`.

### Removed
- **VS Code settings `dbmodeling.acpCommand` and `dbmodeling.acpArgs`:** the agent command now comes from the list discovered by the core.

## [0.9.4] — 2026-12-18

### Added
- **Open VSX (#272):** stable tags publish the same `.vsix` to Open VSX (`publish-openvsx` job, skipped with a warning when `OVSX_PAT` is missing), for Cursor, Windsurf and VSCodium.

### Changed
- **First-run tour:** rewritten for the current interface in 9 steps (welcome, Diagram/Split, canvas tools, canvas, side bar, Inspector, Ctrl+K search, export and zoom) on Desktop and Web. Steps point at whole areas, so new buttons don't need tour changes.
- **README and release notes (#269):** mention the Microsoft Store and Open VSX.

### Fixed
- **Microsoft Store name (#270):** the package shows "DB Modeling" instead of "Db modeling".
- **What's New actions:** the "Try it" button only shows when the action exists in that app; on Desktop it opens the tour and checks for updates again.
- **Tour guide file:** an invalid `product-guide.json` or an unknown tour target no longer empties the tour silently; tests check it on Desktop and Web.

## [0.9.3] — 2026-12-17

### Added
- **`dbml run --relay-secret` (#259):** the Host passes the relay secret (also read from `DBML_RELAY_SECRET`) when registering a room; the web room panel has an optional relay secret field, kept in memory only.
- **`dbml import --into <base.dbml>` (#263):** resolves foreign keys against the tables of an existing document.

### Fixed
- **Live room with an external relay on Web (#259):** the CLI server now registers the room on the relay (`POST /api/relay/rooms`) before showing the invite, so guests can join; if registration fails, the Host panel shows the error instead of "Waiting for participants…".
- **Direct P2P room on Web (#260):** edits made during the room are written to the `.dbml` file, Save works after ending the room without a false "changed outside this editor" conflict, and guests see "The live room was closed by the Host".
- **`dbml run --share` (#261):** edits made in the owner's tab reach guests, and the owner's tab shows the Live indicator and the room panel. Only the room opened from the terminal is adopted automatically.
- **SQL import in Insert mode (#263):** foreign keys pointing to tables that already exist in the document are kept as `Ref`s on Desktop, Web and VS Code; Replace previews its own warnings and counts.
- **Desktop: naming a new table right after `T` (#264):** the name field gets keyboard focus, so typing renames the table without a click; Esc cancels the inline edit and returns focus to the canvas.
- **Leftovers from #249, #250 and #253 (#262):** the public demo keeps the local draft on reload and offers to restore it; "DB Modeling" in the Desktop window title, start screen and `install.sh`; "add note…" on Desktop; `--trust-proxy` help in English; release notes explain the two legacy download aliases.
- **CI:** release containers install `libdbus-1-3` before running `dbml --version`.

## [0.9.2] — 2026-12-17

### Added
- **Microsoft Store:** each stable release tag now submits the Windows MSIX to Partner Center (`publish-msstore` job). The `.exe` installer stays available.
- **Desktop (Windows):** the Store copy (MSIX package identity) turns off the built-in updater and says updates arrive through the Store; `.exe` installs keep updating themselves.
- **CST DBML formatter (#246):** `format_source` now walks the lossless syntax tree directly, preserving comments, string literals, optional `Ref` operators, blank lines and CRLF/LF line endings without re-emitting from the AST.
- **FK target picker (#239):** marking a column as `FK` in the Inspector now infers the target table when unambiguous or opens a target picker when multiple tables match, across Desktop, CLI Web and VS Code.
- **Local draft recovery on Web (#250):** edits made offline or in the public demo are buffered in `localStorage` (`dbml-draft:<documentId>`) with Restore/Discard actions in both the banner and the Command Palette.

### Changed
- **Documentation & copy (#248, #253):** updated `README.md` and UI copy to reflect current installation options, release downloads and workflows.
- **Canvas defaults & narrow/touch layout (#251, #252):** the Minimap opens automatically starting at 12 tables, the Legend starts closed, "Open sample" fits to screen, new tables are placed in a free visible spot without overlapping overlays, and narrow/mobile web viewports adapt panels, tour and touch gestures.

### Fixed
- **English i18n coverage (#238):** completed missing English translations across Desktop, CLI Web, diagnostics and VS Code.
- **Live rooms (#240, #241):** fixed Host role/edit reconciliation before initial `welcome`/`SyncStep2`, connection timeout handling and room lifecycle stability.
- **SQL import & lint (#242, #243, #245):** fixed SQL import edge cases, added `varbinary(max)` and `uniqueidentifier` support, and relaxed relation type mismatch warnings to compare type families (`int` vs `bigint` no longer warns).
- **WebSocket over HTTPS (#250):** switched fixed `ws://` URLs to `wss://` when served behind HTTPS.
- **Linux app opens on Ubuntu 22.04/24.04 and Debian 12 again (#247):** the release build now runs on `ubuntu-22.04` (glibc 2.35) instead of `ubuntu-latest`, so the binary no longer asks for `GLIBC_2.43`. The `.deb` declares `libc6 (>= 2.35)` and the `.rpm` `glibc >= 2.35`, `install.sh` stops before downloading when the machine's glibc is older, and the release workflow opens the binaries in Ubuntu 22.04, Ubuntu 24.04 and Debian 12 containers and fails on `version GLIBC_... not found`.
- **Release page (#249):** the copies with the version in the name were removed, so each download has one name; the release workflow fails if two assets share a SHA-256, except the two legacy aliases kept for old links (`db-modeling-macos-setup.pkg` and `db-modeling-windows-x86_64.exe`). The notes now start with a "which file to download" table and the changelog of the version, before the generated PR list. macOS is Apple Silicon only, with no Intel build. `install.sh` on macOS now downloads `db-modeling-macos-arm64.pkg`.
- **SQL export and import (#244):** a DBML exported to SQL and imported back keeps the enum name outside Postgres (the `CHECK` constraint is now named `enum_<enum>__<table>_<column>`, and MySQL also gets that named check next to its `ENUM(...)`), no longer repeats the enum values as a `check:`, and keeps table and column notes on SQL Server (`sp_addextendedproperty`) and SQLite (`--` comments inside `CREATE TABLE`). Notes on enum values have no SQL equivalent: the export now says so in a `-- Warning` comment. Databases created by an earlier version carry the old `chk_<table>_<column>` name, so a migration that drops an enum check by its new name needs that constraint renamed first.

## [0.9.1] — 2026-12-16

### Added
- **Public `1.x` stability contracts:**
  - Canonical `.dbml.layout.json` sidecar specification ([docs/contrato-sidecar-v1.md](docs/contrato-sidecar-v1.md)) with deterministic key sorting, unknown-key preservation, and backwards-compatible legacy `detail` parsing.
  - Canonical `dbml` CLI interface and exit-code specification ([docs/contrato-cli-v1.md](docs/contrato-cli-v1.md)) protected by contract tests.
- **Canonical card detail levels (`#15`):** diagram-wide default + per-table overrides (`full`, `keys_only`, `collapsed`) with composite PK/unique index and `Ref` endpoint detection, CRDT live-room sync, Viewer read-only enforcement, and direct statusbar/Inspector controls.
- **Collapsible table groups (`#196`):** collapse a `TableGroup` into a single block (name, color, table count) on Desktop, CLI Web and VS Code; relations leaving the group are merged into one line with a counter, internal ones are hidden, and dragging the block moves the hidden tables together. Palette actions (`Shift+K`, collapse/expand all), context menus, undo, live-room sync, Compare mode always expanded, and PNG/JPEG/SVG export as shown on screen. Stored only in the sidecar (`groups.<name>.collapsed`); DBML is untouched.
- **Smart alignment guides & optional grid snap (`#16`):** `6px` edge/center alignment snapping with temporary guide lines during active card drags, `Alt` bypass across Desktop, CLI Web, and VS Code, plus optional `16px` grid snap toggle on Desktop and CLI Web.

### Changed
- First-run sample (`example.dbml`) is now opened only on first launch and replaced with a richer multi-domain sample (`#227`, `#228`).
- Sidecars that already contain `groups.<name>.collapsed: true` (written by hand or by a live room) now open with that group collapsed; `collapsed: false` is no longer written.
- Aligned license references across documentation (`docs/riscos.md`, `Cargo.toml`, `README.md`, `LICENSE`) to **Apache-2.0**.
- Updated `README.md` and `docs/06-roadmap.md` to reflect the current v1.0 readiness state.

### Fixed
- **DBML syntax, FK editing, SQL import/export and types (`#217`–`#226`):** parser, editor, and SQL round-trip fixes.
- **Web workbench polish (`#229`–`#232`):** i18n/pluralization fixes, new table placement, Files panel, and Compare read-only status.
- **Auto-update on Windows & macOS:** kept downloaded Windows update folder alive before user restart, and added macOS `.pkg` authenticated update flow.

## [0.9.0]

### Added
- Saved database connections management, schema chip selector, and improved connection dialog flows.
- Auto-update support across Windows, macOS (`.pkg`/`.dmg`), and Linux.

## [0.8.0]

### Added
- Basic canvas editing across Desktop, CLI Web, and VS Code (copy/cut/paste/duplicate, select all, context menu, column reordering, arrow-key nudging, 8 align/distribute actions, and card detail levels).
- SQL migrations (up/down) and live database drift detection (`dbml diff --against`, PostgreSQL, MySQL, SQLite, SQL Server, Oracle).
- DBML 2025–2026 parity (`TablePartial`, custom properties, `Records`, `dep` data lineage).
- End-to-end encrypted Live Rooms (Relay, `dbml relay`, and serverless P2P WebRTC).
- Built-in ACP AI agent panel (Desktop and CLI Web).
- Native VS Code Extension layout (`Schema`, `Relationships`, `Problems`, `Connections`, `Properties`).
