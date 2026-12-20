#!/usr/bin/env bash
# Hook de pre-push (prek/pre-commit): só os testes web do job "Web" de .github/workflows/ci.yml.
# O Wasm é gerado antes porque os testes do canvas-web importam a cola dele (src/wasm, fora do git).
# Bundle da extensão e check-web-assets ficam só no CI.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

(cd packages/collab-protocol && npm test)
./scripts/build-web-assets.sh
(cd packages/canvas-web && npm test)
