# DB Modeling for VS Code

Official **DB Modeling** extension for Visual Studio Code. Provides visual, bidirectional relational database modeling powered by **DBML (Database Markup Language)** with native VS Code UI integration.

## Features

- **Native VS Code UI & Theme:** Uses native Tree Views (**Schema**, **Relationships**, **Problems**, **Connections**), Status Bar items (validity, table/ref counts, zoom QuickPick), Problems diagnostics, native commands/menus, and follows your active VS Code theme (`--vscode-*`, including Light, Dark, and High Contrast).
- **SVG Diagram Webview:** Crisp pan/zoom, viewport culling, drag positioning, focus mode, and compact canvas toolbar.
- **Real-Time Bidirectional Sync:** Edit DBML side by side in VS Code's native text editor (`Open DBML Beside`) with shared Undo/Redo (`Ctrl+Z` / `Ctrl+Y`). Every visual edit generates a minimal textual patch via `dbml-wasm`.
- **Native Import, Introspection & Export:** Import SQL DDL, connect to databases (with credentials stored in VS Code `SecretStorage`), and export to DBML, SQL (PostgreSQL, MySQL, SQLite, SQL Server, Oracle), Mermaid, PNG, JPEG, or SVG.
- **Deterministic Layout Sidecar:** Preserves visual positions and colors in `<schema>.dbml.layout.json`.

> **Note:** The ACP AI agent panel and Git `HEAD` visual diff mode are planned for a future release of the VS Code extension.

## How to Use

1. Open any `.dbml` file in VS Code.
2. Click the canvas icon in the editor title bar or run `DB Modeling: Open in Visual Canvas` from the Command Palette (`Ctrl+Shift+P`).
3. Use `DB Modeling: Open DBML Beside` to edit text and diagram side by side, or `DB Modeling: Go to Table...` (`Ctrl+Shift+O` / `Cmd+Shift+O`) to jump directly to any table.

## Settings

- `dbmodeling.defaultEditor` (`text` | `canvas` | `both`, default `text`): which editor opens `.dbml` files. With `both`, opening a `.dbml` shows two tabs, the text and the diagram. The canvas is always one click away from the editor title bar. Source Control diffs and merge conflicts stay in the text editor.
- `dbmodeling.cliPath`: path to the `dbml` CLI used by **Connect to Database**. It is only read from your user settings (a workspace cannot set it), a path other than `dbml` asks for confirmation before first use, and the CLI must be version 0.1.4 or newer.

## Trust and virtual workspaces

In untrusted workspaces the database connection (it runs the `dbml` CLI) is disabled; the canvas and the DBML editor keep working. In virtual workspaces and VS Code for the Web (vscode.dev) the canvas and editing work too, but **Connect to Database** is unavailable.

## Development

```sh
cd vscode-extension
npm install
npm test          # vitest, with a lightweight mock of the `vscode` module
npm run compile   # type-check
npm run build     # esbuild bundles (extension host + webview)
```
