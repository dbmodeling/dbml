---
name: check
description: Roda localmente as mesmas verificações do CI (fmt, clippy, testes Rust e testes do canvas-web) e resume as falhas. Use antes de commit/PR ou quando o usuário pedir "/check".
---
# check

Rode na raiz do repositório, nesta ordem, e **não pare na primeira falha**: rode todos e só então resuma.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
./scripts/check-cross-targets.sh
cargo test --workspace
(cd packages/canvas-web && npm test)
```

Responda em pt-BR com uma linha por passo (✅/❌). Para cada ❌, mostre o erro relevante (arquivo:linha + mensagem), não o log inteiro.

Não corrija nada sem o usuário pedir. Exceção: se só o `fmt` falhar, ofereça rodar `cargo fmt --all`.

## No Windows: o que o check local não pega (e quebra o CI)

Antes de commitar, confira também:

1. **Bundle web (`crates/cli/web/`):** não é versionado (`index.html` e `assets/` estão no `.gitignore`; só os favicons entram no git). O CI e a release geram o seu; o `./scripts/sync-build.sh` local serve só para a CLI local. Nunca commite o bundle, nem o tire do `.gitignore`.
2. **Bit de execução:** `.sh` novo criado no Windows vai como `100644` e o CI falha com "Permission denied" (exit 126). Rode `git ls-files -s 'scripts/*.sh' 'scripts/**/*.sh' | grep -v ^100755` e corrija com `git update-index --chmod=+x <arquivo>`.
3. **Código `cfg(unix)`/macOS e testes de canvas do Desktop (`cfg(target_os = "linux")`):** não compilam aqui; só o CI valida.
