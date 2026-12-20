#!/usr/bin/env bash
# Hook de pre-push (prek/pre-commit): mesmos passos do job "Web" de .github/workflows/ci.yml.
# O bundle é gerado antes dos testes para o vitest carregar o Wasm deste commit.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

(cd packages/collab-protocol && npx tsc --noEmit && npm test)
./scripts/build-web-assets.sh
(cd packages/canvas-web && npm test)
(cd vscode-extension && npm run compile && npm run build)
./scripts/check-web-assets.sh
