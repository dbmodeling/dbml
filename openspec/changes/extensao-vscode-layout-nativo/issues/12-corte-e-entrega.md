# 12: Remover o componente antigo e entregar

Status: pronto-para-agente
Onda: 5 (depende de 04 a 11)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (requirement "Remoção do componente antigo" em `vscode/diagrama-webview`, D9, ADR 0012)

## Escopo

### Remoção na extensão (`vscode-extension/`)
- HTML antigo de `getHtmlForWebview` (o que chama `DbModelingCanvasLib.mountWorkbench`) e a constante de transição do ticket 01.
- `dist/canvas-web.js` e a etapa de cópia no `esbuild.js` (~l.9 e l.22). A constante do bundle em `constants.ts` (~l.17-18) também sai.
- Uso de `VsCodeTransport` e os tratadores de mensagens que só o workbench antigo usava: `save_session`, `save_guide_state`, `check_cli`, `git_base`, `acp_command`, `open_file`, `new_file` (`customEditor.ts` ~l.255-420), com as constantes correspondentes.
- Testes que cobriam o caminho antigo são removidos ou migrados para o protocolo novo.

### Remoção no `canvas-web`
- `packages/canvas-web/src/transport/vscode-transport.ts` e seu export em `src/index.ts`/`transport.ts`. O `WebSocketTransport` e a CLI Web não mudam.

### Build e entrega
- `scripts/sync-build.sh`: deixa de copiar o bundle do canvas-web para a extensão. O canvas-web continua indo para a CLI.
- Walkthrough nativo (`contributes.walkthroughs`) no lugar do tour antigo.
- README da extensão: capturas novas e nota de que o agente ACP e o diff com git ficam para depois. CHANGELOG atualizado com a remoção.
- Proposta de ajuste da regra de sincronia no `CLAUDE.md` (texto da ADR 0012), **aplicada só com OK do mantenedor**.
- Checklist manual (`issues/checklist-manual.md`): matriz de paridade do `design.md`, 4 temas, teclado, abrir ao lado, Problems, importar/conectar/exportar. Windows e macOS são testados depois pelo mantenedor.

## Aceite
- O `.vsix` gerado não contém `canvas-web.js` nem as strings `mountWorkbench`/`DbModelingCanvasLib`. Teste automatizado inspeciona o pacote.
- `rg VsCodeTransport vscode-extension/src packages/canvas-web/src` não encontra nada **fora dos testes de guarda** (`vscode-extension/src/diagramHtml.test.ts` e `legacyRemoval.test.ts`), que citam o nome de propósito para barrá-lo.
- Os testes do `canvas-web` passam sem alterar snapshots, e `dbml run` abre o mesmo workbench.
- Não existe setting, constante ou flag que reative o layout antigo.

## Verificação
```bash
./scripts/sync-build.sh --package
cd vscode-extension && npm test && npx vsce ls | grep -c canvas-web   # esperado: 0
cd ../packages/canvas-web && npm test
```
