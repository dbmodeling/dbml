# Changelog

All notable changes to **DB Modeling** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased] — Preparation for v1.0.0

### Added
- **Public `1.x` stability contracts:**
  - Canonical `.dbml.layout.json` sidecar specification ([docs/contrato-sidecar-v1.md](docs/contrato-sidecar-v1.md)) with deterministic key sorting, unknown-key preservation, and backwards-compatible legacy `detail` parsing.
  - Canonical `dbml` CLI interface and exit-code specification ([docs/contrato-cli-v1.md](docs/contrato-cli-v1.md)) protected by contract tests.
- **Canonical card detail levels (`#15`):** diagram-wide default + per-table overrides (`full`, `keys_only`, `collapsed`) with composite PK/unique index and `Ref` endpoint detection, CRDT live-room sync, Viewer read-only enforcement, and direct statusbar/Inspector controls.
- **Smart alignment guides & optional grid snap (`#16`):** `6px` edge/center alignment snapping with temporary guide lines during active card drags, `Alt` bypass across Desktop, CLI Web, and VS Code, plus optional `16px` grid snap toggle on Desktop and CLI Web.

### Changed
- Aligned license references across documentation (`docs/riscos.md`, `Cargo.toml`, `README.md`, `LICENSE`) to **Apache-2.0**.
- Updated `README.md` and `docs/06-roadmap.md` to reflect the current v1.0 readiness state.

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
