<div align="center">

<img src="favicon.svg" alt="DB Modeling logo" width="72" height="72" />

# DB Modeling

**Visual relational database modeling in a fast, native desktop app, interactive web CLI, and VS Code extension. Built in Rust with GPUI and WebAssembly — no Electron, 100% local-first, and pure DBML as the single source of truth.**

**[Website](https://dbml.vercel.app)** · **[Demo](https://dbml-sandbox.onrender.com/)** · **[Download](https://github.com/dbmodeling/dbml/releases/latest)** · **[Documentation](https://dbml.vercel.app/docs)**

[Highlights](#highlights) · [Installation](#installation--usage) · [Running & Building](#running--building) · [Contributing](#contributing)

**[Try the public demo](https://dbml-sandbox.onrender.com/)** — the demo is public, and nothing you write in it is saved on the server, so export your DBML to keep it.

[![License: Apache 2.0](https://img.shields.io/badge/License-Apache%202.0-blue.svg)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-orange.svg)](https://www.rust-lang.org/)

</div>

<p align="center">
  <img src="docs/img/canvas-escuro.png" alt="Web CLI workbench in dark theme" width="49%" />
  <img src="docs/img/canvas-claro.png" alt="Web CLI workbench in light theme" width="49%" />
</p>
<p align="center">
  <img src="docs/img/editor-dbml.png" alt="Web CLI workbench with the DBML editor and diagram side by side" width="99%" />
</p>

---

The screenshots show the Web CLI workbench. The VS Code extension shares this interface. The desktop app renders its workbench in GPUI.

[Architecture](docs/03-arquitetura.md) · [Workbench guide](docs/05-ux.md) · [SQL migrations and drift](docs/migracao-e-drift.en.md) · [Sidecar v1 contract](docs/contrato-sidecar-v1.md) · [CLI v1 contract](docs/contrato-cli-v1.md) · [Changelog](CHANGELOG.md) · [Visual identity](docs/identidade-visual.md)

## Why DB Modeling

Most visual database modeling tools either lock your schemas inside a cloud web app or run inside a heavy Electron wrapper. **DB Modeling** renders its desktop UI natively on the GPU with **GPUI** and compiles the exact same Rust core to **WebAssembly** for the browser CLI and VS Code — keeping `.dbml` files 100% pure, local, and Git-friendly.

| Capability | DB Modeling | Cloud ERD Tools | Electron-based Tools |
| :--- | :--- | :--- | :--- |
| **Native desktop rendering** | Yes (GPUI, GPU-accelerated) | No (browser tab) | No (embedded Chromium) |
| **Runs offline / local-first** | Yes | Limited / requires account | Yes |
| **Pure `.dbml` source of truth** | Yes (`dbdiagram.io` compatible) | Often proprietary | Varies |
| **Git-friendly layout metadata** | Deterministic `.layout.json` | Cloud-only | Mixed into schema |
| **Desktop + Web CLI + VS Code** | Yes (shared Rust + Wasm core) | Web only | Desktop only |
| **Telemetry or external servers** | None | Yes | Varies |

---

## Highlights

- **Strict DBML as the single source of truth** — `.dbml` files stay 100% pure and compatible with `dbdiagram.io`, including DBML 2025–2026 (`TablePartial`, custom properties, `Records`, and `dep` data lineage). Positions, colors, and card detail configuration (`detail: { default?, tables? }`) are saved in a deterministic `<file>.dbml.layout.json` sidecar with sorted keys for clean Git diffs (see [Sidecar v1 contract](docs/contrato-sidecar-v1.md)).
- **Shared modeling workflow across Desktop, Browser, and VS Code** — Shared Rust core (`schema`, `dbml-syntax`, `dbml-analysis`, `dbml-edit`, `layout`) compiled to native GPUI and WebAssembly (`dbml-wasm` + `canvas-web`), with Command Palette (`Ctrl+K`), Shortcuts (`Ctrl+/`), and native VS Code views (`Schema`, `Relationships`, `Problems`, `Connections`, and `Properties`).
- **Bidirectional real-time canvas editing** — Edit in the DBML editor or visually on the canvas: tables, columns (including reordering), `PK`/`NOT NULL`/`UNIQUE`, groups, drag-to-connect `Ref:` foreign keys, copy/cut/paste/duplicate/select-all (pure DBML with cascading placement), right-click context menu, arrow-key movement (`Alt+Arrow` in VS Code), 8 align/distribute actions, smart alignment guides (`6px`, `Alt` to bypass) with optional `16px` grid snap, and 3 card detail levels (`full`, `keys_only`, `collapsed` via `C`, statusbar, or Inspector). Visual edits generate minimal textual patches (`dbml-edit`) preserving comments and formatting.
- **SQL migrations (up/down) and live database drift** — Compare your model against `git HEAD` or a live database (read-only), pull differences into DBML, or generate SQL up/down migration scripts for PostgreSQL, MySQL, SQLite, SQL Server, and Oracle with destructive-change warnings (`dbml diff --format sql --against`).
- **End-to-end encrypted Live Rooms (Relay & P2P WebRTC)** — Collaborate in real time across Desktop, Browser, and VS Code with Editor/Viewer links, Follow mode, `dbml relay`, and direct serverless P2P rooms with automatic reconnect.
- **AI Agents (ACP) & High-resolution Export** — Built-in ACP agent panel (Desktop and Web), plus **PNG (2x)**, **SVG**, Mermaid, and SQL DDL export with light/dark themes.

---

## Installation & Usage

- **Windows:** Download `db-modeling-windows-setup.exe` from [GitHub Releases](https://github.com/dbmodeling/dbml/releases) and run the installer. Each release page starts with a table saying which file to download.
  Or install **DB Modeling** from the [Microsoft Store](https://apps.microsoft.com/detail/9p65qrpt34f2): that copy is updated by the Store (not by the app's own updater) and does not include the `dbml` CLI; for the CLI, use the `.exe` installer or the standalone CLI download below.
- **macOS (Apple Silicon only):** Download `db-modeling-macos-arm64.dmg` (or the `.pkg` installer) from [GitHub Releases](https://github.com/dbmodeling/dbml/releases), or install it with Homebrew: `brew install --cask dbmodeling/tap/db-modeling` (see below). The app is Apple Silicon only; there is no Intel Mac build.
- **Homebrew (macOS and Linux):** from the `dbmodeling/tap` tap (updated on every stable release):
  ```bash
  brew install --cask dbmodeling/tap/db-modeling   # the app, Apple Silicon only
  brew install dbmodeling/tap/dbml                 # the standalone `dbml` CLI (macOS and Linux)
  ```
  The app is not signed or notarized, so macOS may call it "damaged" or block it. Remove the quarantine mark and open it again:
  ```bash
  xattr -dr com.apple.quarantine "/Applications/DB Modeling.app"
  ```
- **Linux (Ubuntu / Debian / Fedora):** Needs glibc 2.35 or newer (Ubuntu 22.04+, Debian 12+, current Fedora). Download `db-modeling-linux-amd64.deb` or `db-modeling-linux-x86_64.rpm` from [GitHub Releases](https://github.com/dbmodeling/dbml/releases), or run:
  ```bash
  curl -fsSL https://github.com/dbmodeling/dbml/releases/latest/download/db-modeling-install.sh | bash
  ```
- **VS Code extension (VS Code 1.106+):** Install **DB Modeling** (`dbmodeling.dbmodeling-vscode`) from the [VS Code Marketplace](https://marketplace.visualstudio.com/items?itemName=dbmodeling.dbmodeling-vscode), or:
  ```bash
  code --install-extension dbmodeling.dbmodeling-vscode
  ```
- **Interactive Web CLI (`dbml`):** Bundled with the Desktop installers (and updated with them), or as a standalone download without the app (for the Microsoft Store copy, the VS Code extension and CI): `dbml-<version>-<target>.tar.gz` (`.zip` on Windows) plus a `.sha256` file on [GitHub Releases](https://github.com/dbmodeling/dbml/releases), for Linux x64 and arm64 (static musl binary, any distro), macOS Apple Silicon and Intel, and Windows x64. Check it with `sha256sum -c <file>.sha256`; it is unsigned and does not update itself. Start a local HTTP + WebSocket server with live reload and two-way persistence:
  ```bash
  dbml run path/to/schema.dbml     # or `dbml run` to open the current folder
  # Options: --port 3000 --no-open --no-watch
  # Diff / SQL migration: dbml diff schema.dbml --against postgres://... --format sql --dialect postgres
  # Self-hosted collab relay: dbml relay
  ```
- **Docker (Self-Hosted Web Server):** Run the `dbml` web server in a container without installing Rust or Node.js:
  ```bash
  # Build the image (compiles Wasm, canvas-web, and the dbml CLI binary)
  docker build -t dbml-web .

  # Run and mount your local .dbml directory into /workspace
  docker run -p 3000:3000 -v "$(pwd):/workspace" dbml-web

  # Or use Docker Compose (mounts ./schemas -> /workspace by default)
  docker compose up --build
  ```
  The startup logs print the session URL (`http://127.0.0.1:3000/?token=...`). All edits to `.dbml` files and `.dbml.layout.json` sidecars are persisted directly to the mounted host directory. Health status is exposed at `GET /health`.

  **Public demo behind a domain (e.g. Render).** By default the server only answers to `localhost`/`127.0.0.1`/`[::1]` and requires a random per-start session token. Behind an HTTPS reverse proxy the `Host` arrives without port, so declare it explicitly:
  ```bash
  # --allowed-host / DBML_ALLOWED_HOSTS: extra Host values (with or without port, comma-separated)
  # --token / DBML_TOKEN: fixed session token (>= 16 chars, A-Z a-z 0-9 - _ . ~); open as /?token=<TOKEN>
  docker run -p 3000:3000 -e DBML_ALLOWED_HOSTS=meu-app.onrender.com \
    -e DBML_TOKEN=troque-por-um-segredo-longo -v "$(pwd)/demo:/workspace" dbml-web
  ```
  Other hosts stay refused (DNS-rebinding protection is kept) and `Origin` must still match `Host`. Raise the WebSocket limit (default 256, one per open tab) with `--max-connections N` / `DBML_MAX_CONNECTIONS`. For a link anyone can open, add `--public-demo` / `DBML_PUBLIC_DEMO=1`, which **disables the token**: whoever reaches the server can read and write everything in `/workspace` and use the database-connection feature. Use a folder with no real data, never run it on a network with reachable databases, and prefer a fixed token for anything that is not a throwaway demo.
- **VS Code Extension:** Open any `.dbml` file using the **DB Modeling** custom editor (`vscode-extension/`).

---

## Running & Building

Sync and build all targets (Rust core, Wasm, Web CLI, VS Code extension, and Desktop app):

```bash
git clone https://github.com/dbmodeling/dbml.git
cd dbml
./scripts/sync-build.sh --release
```

Run individual targets directly:

```bash
# Native Desktop App (crates/app)
cargo run -p app --release -- path/to/schema.dbml

# Interactive Web CLI (crates/cli)
cargo run -p dbml-cli -- path/to/schema.dbml
# Options: --port 3000 --no-open --no-watch

# Import SQL DDL (postgres, mysql, sqlite, sqlserver, oracle) into DBML:
cargo run -p dbml-cli -- import schema.sql --dialect postgres -o schema.dbml

# Export DBML to SQL DDL (postgres, mysql, sqlite, sqlserver, oracle):
cargo run -p dbml-cli -- export schema.dbml --format sql --dialect postgres -o schema.sql

# Structural diff between two DBML files (exit 0 = same, 1 = differences, 2 = error):
cargo run -p dbml-cli -- diff old.dbml new.dbml [--format json]
```

- **Ubuntu / Debian dependencies:** `build-essential pkg-config cmake libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig1-dev libssl-dev`
- **VS Code Extension:** `cd vscode-extension && npm run compile` (or `npx @vscode/vsce package` for `.vsix`)
- **Native Installers (`scripts/`):** `./scripts/build-deb.sh`, `./scripts/build-fedora.sh`, `./scripts/build-macos.sh`, `./scripts/build-windows.sh`

---

## Getting Help

- **Questions:** ask in [Discussions](https://github.com/dbmodeling/dbml/discussions/categories/q-a).
- **Bugs:** open a [problem report](https://github.com/dbmodeling/dbml/issues/new?template=relatar-problema.yml), or run **Report a problem** from the command palette (Desktop, Web or VS Code), which fills in the version, system and modality. It never sends your schema.
- **Ideas:** [suggest an improvement](https://github.com/dbmodeling/dbml/issues/new?template=sugerir-melhoria.yml) or post in [Ideas](https://github.com/dbmodeling/dbml/discussions/categories/ideas).
- **Security vulnerabilities:** report them privately, as described in [SECURITY.md](SECURITY.md).

## Contributing

Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for the workspace layout, architecture rules, and CI checks (`cargo fmt`, `cargo clippy`, `cargo test`, and `./scripts/sync-build.sh`).

---

## Security & License

DB Modeling runs locally with zero telemetry — see [SECURITY.md](SECURITY.md) for details.

Licensed under the **[Apache License 2.0](LICENSE)**: free to use, modify and distribute, including commercially, provided the license text and copyright notice are kept. Copyright (c) 2026 Samuel Viana da Silva.
