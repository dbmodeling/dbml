# DB Modeling for VS Code

Design relational databases visually with **DBML (Database Markup Language)**, right inside VS Code. Edit the diagram or the text: both stay in sync, and every visual change becomes a small, readable edit in your `.dbml` file.

> Requires **VS Code 1.106 or newer**. This extension is in preview.

## Highlights

- **Text and diagram side by side.** Opening a `.dbml` file shows two tabs: the DBML text and the diagram. Edits in either one update the other instantly, with shared Undo/Redo (`Ctrl+Z` / `Ctrl+Y`).
- **Properties panel in the Secondary Side Bar.** Select a table, column, enum or relationship to edit it: name, TableGroup, header color, note, column type (searchable list of SQL types and your enums), PK / FK / NOT NULL / UNIQUE, default, check, indexes, relationship cardinality and `ON DELETE` / `ON UPDATE`. Column presets add UUID or BigInt primary keys, timestamps and soft delete in one click.
- **Full canvas editing.** Copy, cut, paste (pure DBML with cascading offset), duplicate, select all, native right-click context menus, column reordering in **Properties**, `Alt+Arrow` / `Alt+Shift+Arrow` table movement with undo/redo, 8 Align/Distribute actions, smart alignment guides during drag (`Alt` to bypass), and 3 canonical card detail levels (`full`, `keys_only`, `collapsed` via `C`, synced in Live Rooms and saved in the sidecar).
- **Draw relationships by dragging.** Drag from the handle on the right of a column to another table to create a relationship. Select several tables with a selection rectangle, rename a table with `F2` or a double-click, and add columns from the `+` on each card.
- **Compare, SQL migrations, and Live Rooms.** Compare your model with `git HEAD` or a live database (read-only), pull differences into DBML, generate SQL up/down migrations (PostgreSQL, MySQL, SQLite, SQL Server, Oracle), and collaborate in end-to-end encrypted Live Rooms (Relay or P2P WebRTC) with Desktop and browser users.
- **Native VS Code look and feel.** The diagram follows your theme (Light, Dark and High Contrast). The **DB Modeling** Activity Bar shows **Schema** (tables grouped by TableGroup), **Relationships**, **Problems** and **Connections**, and the Status Bar shows validity, table and relationship counts, and zoom.
- **Import, connect and export.** Import SQL DDL from a file or the clipboard, introspect a live database (credentials are kept in VS Code's `SecretStorage`), and export to DBML, SQL (PostgreSQL, MySQL, SQLite, SQL Server, Oracle), Mermaid, PNG, JPEG or SVG.
- **Your DBML stays yours.** Positions and colors are saved in a `<schema>.dbml.layout.json` sidecar, so the `.dbml` file stays valid, plain DBML that works with any other DBML tool.

## Getting started

1. Open a `.dbml` file. The text and the diagram open as two tabs.
2. Click a table in the diagram to edit it in **Properties**. If you closed it, use the Properties button in the editor title bar or run **DB Modeling: Open Properties**.
3. Use **DB Modeling: Go to Table…** (`Ctrl+Alt+G` / `Cmd+Alt+G`) to jump to any table, and the `…` menu in the editor title bar to export, auto-layout, import SQL or connect to a database.

New to DBML? Run **Help: Get Started** and pick **Get Started with DB Modeling**.

## Settings

- `dbmodeling.defaultEditor` (`both` | `text` | `canvas`, default `both`): how `.dbml` files open. `both` shows the text and the diagram as two tabs; `text` opens only the text (the diagram is one click away in the editor title bar); `canvas` opens only the diagram. Source Control diffs and merge conflicts always stay in the text editor.
- `dbmodeling.cliPath`: path to the `dbml` CLI used by **Connect to Database** and **Compare with Database**. It is only read from your user settings (a workspace cannot set it), a path other than `dbml` asks for confirmation before first use, and the CLI must be version 0.7.0 or newer (0.8.0+ for **Compare with Database**). The CLI ships inside the DB Modeling desktop app package (and is updated together with it) or as a standalone download, `dbml-<version>-<target>`, on the [latest release page](https://github.com/dbmodeling/dbml/releases/latest); the standalone CLI does not update itself. The agent view (`dbml acp-bridge`) needs it too: without `dbml` on your `PATH`, the extension shows a message with a link to download it.

## Trust and virtual workspaces

In untrusted workspaces, **Connect to Database** (which runs the `dbml` CLI) is disabled; the diagram and the DBML editor keep working. In virtual workspaces and VS Code for the Web (vscode.dev), the diagram and editing work too, but **Connect to Database** is unavailable.

## Saved connections and Linux keyring

Connection metadata (names, groups, host, port, database, user, TLS mode) is stored per entry in `globalState` without Settings Sync (`setKeysForSync` is never used). Passwords are stored exclusively in VS Code `SecretStorage`, bound to the target hash (`{ pw, bind }`).

On Linux, VS Code's `SecretStorage` delegates to the OS Secret Service keyring (`gnome-keyring` / `kwallet`). If no keyring is available or unlocked, VS Code may fall back to `basic` plain-text storage. To ensure encrypted storage, configure `"password-store"` (for example `"gnome-libsecret"` or `"kwallet6"`) in VS Code's `argv.json` (`Preferences: Configure Runtime Arguments`).

## Also available

DB Modeling is also a desktop app for Windows, macOS and Linux, and a local web server (`dbml run`). See the [project page](https://github.com/dbmodeling/dbml) for downloads.

## Feedback

Run **DB Modeling: Report a problem** from the Command Palette to open a bug report with the extension version, system and modality filled in (your schema is never sent). Suggest improvements with the [improvement form](https://github.com/dbmodeling/dbml/issues/new?template=sugerir-melhoria.yml) and ask questions in [Discussions](https://github.com/dbmodeling/dbml/discussions/categories/q-a).
