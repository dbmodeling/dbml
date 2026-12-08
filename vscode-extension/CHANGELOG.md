# Changelog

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
