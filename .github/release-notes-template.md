## Qual arquivo baixar

| Seu sistema | Baixe | Observação |
|---|---|---|
| Windows 10/11 | `db-modeling-windows-setup.exe` | Instalador com assistente; o app se atualiza sozinho. O mesmo app também sai como `db-modeling-windows-x86_64.msix` (pacote da Microsoft Store; só use se souber o que é). |
| Ubuntu / Debian | `db-modeling-linux-amd64.deb` | Exige glibc {{MIN_GLIBC}} ou mais nova (Ubuntu 22.04+, Debian 12+). Ou rode o `db-modeling-install.sh` (instala sem `sudo` em `~/.local`). |
| Fedora / RHEL | `db-modeling-linux-x86_64.rpm` | Exige glibc {{MIN_GLIBC}} ou mais nova. |
| Outra distro Linux x86_64 | `db-modeling-linux-x86_64.tar.gz` | Instalado pelo `db-modeling-install.sh`; também é o que o app atualiza sozinho. |
| Mac com Apple Silicon (M1 ou mais novo) | `db-modeling-macos-arm64.dmg` | Arraste para Applications. O `db-modeling-macos-arm64.pkg` é o mesmo app, em instalador. |
| Mac com processador Intel | Não há versão | O DB Modeling é só para Mac com Apple Silicon. Não existe build para Intel. |
| VS Code | [Marketplace: `dbmodeling.dbmodeling-vscode`](https://marketplace.visualstudio.com/items?itemName=dbmodeling.dbmodeling-vscode) ou `dbmodeling-vscode-{{VERSION}}.vsix` | No `.vsix`: **Extensões → … → Instalar do VSIX…**. |

A CLI `dbml` (servidor web local) já vem dentro dos instaladores do app. Para conferir o download, use o `SHA256SUMS.txt`. Os arquivos `latest.json` e `latest.json.sig` são do auto-update; não precisa baixá-los. Dois anexos a mais, um instalador de Windows e um de macOS, existem só para manter funcionando links de versões passadas; têm o mesmo conteúdo dos arquivos da tabela.

## O que mudou em {{TAG}}

{{CHANGES}}

