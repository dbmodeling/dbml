## Qual arquivo baixar

| Seu sistema | Baixe | Observação |
|---|---|---|
| Windows 10/11 | `db-modeling-windows-setup.exe` | Instalador com assistente; o app se atualiza sozinho. Também está na [Microsoft Store](https://apps.microsoft.com/detail/9p65qrpt34f2), que atualiza o app pela loja, mas não traz a CLI `dbml` (para a CLI, use o `.exe` ou a CLI avulsa abaixo). O `db-modeling-windows-x86_64.msix` é o pacote enviado à loja. |
| Ubuntu / Debian | `db-modeling-linux-amd64.deb` | Exige glibc {{MIN_GLIBC}} ou mais nova (Ubuntu 22.04+, Debian 12+). Ou rode o `db-modeling-install.sh` (instala sem `sudo` em `~/.local`). |
| Fedora / RHEL | `db-modeling-linux-x86_64.rpm` | Exige glibc {{MIN_GLIBC}} ou mais nova. |
| Outra distro Linux x86_64 | `db-modeling-linux-x86_64.tar.gz` | Instalado pelo `db-modeling-install.sh`; também é o que o app atualiza sozinho. |
| Mac com Apple Silicon (M1 ou mais novo) | `db-modeling-macos-arm64.dmg` | Arraste para Applications. O `db-modeling-macos-arm64.pkg` é o mesmo app, em instalador. Ou pelo Homebrew: `brew install --cask dbmodeling/tap/db-modeling`. |
| Mac com processador Intel | Não há versão | O DB Modeling é só para Mac com Apple Silicon. Não existe build para Intel. |
| CLI `dbml` sem o app (CI, Homebrew, só a extensão do VS Code) | `dbml-{{VERSION}}-<alvo>.tar.gz` (`.zip` no Windows) e o `.sha256` do mesmo nome | `<alvo>` é `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `aarch64-apple-darwin`, `x86_64-apple-darwin` ou `x86_64-pc-windows-msvc`. No Linux é um binário estático que roda em qualquer distro. Confira com `sha256sum -c <arquivo>.sha256`. Não é assinada e não se atualiza sozinha: baixe a nova versão. |
| VS Code | [Marketplace](https://marketplace.visualstudio.com/items?itemName=dbmodeling.dbmodeling-vscode) (`dbmodeling.dbmodeling-vscode`) | Na view de Extensões, busque por **DB Modeling**, ou rode `code --install-extension dbmodeling.dbmodeling-vscode`. A extensão só é distribuída pelo Marketplace. |

A CLI `dbml` (servidor web local) já vem dentro dos instaladores do app; quem não instala o app (Microsoft Store, só a extensão do VS Code, CI) usa a CLI avulsa da tabela. Para conferir o download, use o `SHA256SUMS.txt`. Os arquivos `latest.json` e `latest.json.sig` são do auto-update; não precisa baixá-los. Dois anexos a mais, um instalador de Windows e um de macOS, existem só para manter funcionando links de versões passadas; têm o mesmo conteúdo dos arquivos da tabela.

## O que mudou em {{TAG}}

{{CHANGES}}

