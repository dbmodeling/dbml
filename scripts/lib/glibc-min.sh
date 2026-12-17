#!/usr/bin/env bash
# ==============================================================================
# Fonte única da glibc mínima do binário Linux (#247).
#
# O build Linux da release roda em `ubuntu-22.04` (glibc 2.35), então o binário só pede símbolos
# até GLIBC_2.35 e abre em Ubuntu 22.04/24.04, Debian 12 e Fedora atual. Quem usa:
#   - scripts/build-deb.sh e scripts/build-fedora.sh: `libc6 (>= X)` / `glibc >= X` no pacote;
#   - scripts/check-glibc-compat.sh: falha o CI se o binário pedir mais que isso;
#   - scripts/install.sh: tem uma cópia própria (é baixado e rodado sozinho, via `curl | bash`);
#     scripts/tests/install_test.sh confere que as duas cópias são iguais.
#
# Ao subir o runner do build Linux para uma glibc maior, suba este valor junto.
# ==============================================================================
readonly LINUX_MIN_GLIBC="2.35"

# Imagens em que o CI abre os binários depois do build (a LTS mais antiga suportada primeiro).
readonly LINUX_COMPAT_IMAGES=("ubuntu:22.04" "ubuntu:24.04" "debian:12")
