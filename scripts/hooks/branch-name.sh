#!/usr/bin/env bash
# Hook (prek/pre-commit): recusa commit/push em branch com nome que o CI rejeita.
# Mesmo padrão do passo "Validate source branch name" de .github/workflows/ci.yml
# (união das origens aceitas em PR para develop e para main). Manter os dois em sincronia.
set -euo pipefail

branch="$(git symbolic-ref --quiet --short HEAD || true)"
# HEAD destacado (rebase, bisect): não há branch para validar.
[ -z "$branch" ] && exit 0

pattern='^((feat|fix|bug|improve|chore|ci)/[a-z0-9][a-z0-9._-]*|release/v?[0-9]+\.[0-9]+(\.[0-9]+)?(-[a-z0-9.]+)?|hotfix/[a-z0-9][a-z0-9._-]*|dependabot/.+)$'
if [[ ! "$branch" =~ $pattern ]]; then
  echo "Branch '$branch' não é aceita pelo CI. Padrão: $pattern"
  echo "Ex.: feat/pdf-export, fix/popover-focus. main e develop só mudam por PR."
  exit 1
fi
