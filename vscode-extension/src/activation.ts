import * as vscode from 'vscode';
import { registerActiveDiagramTracking } from './activeDiagram.js';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { registerDiagramCommands } from './commands.js';
import { COMMAND_ID, DEFAULT_EDITOR_CONFIG, DIAGNOSTIC_COLLECTION_NAME, GLOBAL_STATE_KEY, HOST_WASM_FILE, WEBVIEW_DIST_DIR, WORKBENCH_TEXT } from './constants.js';
import { maybeOpenFirstRunSample, openSampleDocument } from './sample.js';
import { createDbmlCore, type DbmlCore } from './dbmlCore.js';
import { DiagramEditorStore } from './diagramStore.js';
import { registerNativeFlows } from './nativeFlows.js';
import { registerPropertiesView } from './propertiesView.js';
import { SavedConnectionsService } from './savedConnections.js';
import { registerStatusAndDiagnostics } from './statusAndDiagnostics.js';
import { syncDefaultEditor } from './editorAssociation.js';
import { registerOpenTextAndDiagram } from './openTextAndDiagram.js';
import { registerTreeViews } from './treeViews.js';
import { findDbmlFiles, pickDbmlFile } from './workspaceFiles.js';
import type { CliHost } from './cliHost.js';
import { getTrustedCliPath } from './cliPath.js';
import { CollabManager } from './collab/manager.js';
import { registerAgent, type AgentLauncher } from './agentView.js';
import { registerReportIssue } from './reportIssue.js';

async function openInCanvas(uri: vscode.Uri, column?: vscode.ViewColumn): Promise<void> {
  await vscode.commands.executeCommand('vscode.openWith', uri, DbmlCustomEditorProvider.viewType, column);
}

/** Abre o Workbench: arquivo ativo → esquema do workspace (escolha se houver vários) → criar/exemplo. */
async function openWorkbench(context: vscode.ExtensionContext): Promise<void> {
  const active = vscode.window.activeTextEditor?.document.uri;
  if (active && active.path.toLowerCase().endsWith('.dbml')) {
    return openInCanvas(active);
  }
  const files = await findDbmlFiles();
  if (files.length > 0) {
    const picked = await pickDbmlFile(files);
    return picked ? openInCanvas(picked) : undefined;
  }
  if (!context.globalState.get<boolean>(GLOBAL_STATE_KEY.SAMPLE_SHOWN, false)) {
    await openSampleDocument(context, openInCanvas);
    return;
  }
  const choice = await vscode.window.showQuickPick([WORKBENCH_TEXT.CREATE_NEW, WORKBENCH_TEXT.OPEN_SAMPLE], {
    placeHolder: WORKBENCH_TEXT.NO_FILE_PLACEHOLDER,
  });
  if (choice === WORKBENCH_TEXT.CREATE_NEW) return newFile();
  if (choice !== WORKBENCH_TEXT.OPEN_SAMPLE) return;
  await openSampleDocument(context, openInCanvas);
}

async function newFile(): Promise<void> {
  const content = 'Table example {\n  id int [pk]\n  name varchar(255)\n}\n';
  const folder = vscode.workspace.workspaceFolders?.[0]?.uri;
  if (!folder) {
    const doc = await vscode.workspace.openTextDocument({ language: 'dbml', content });
    return openInCanvas(doc.uri);
  }
  let n = 0;
  let target: vscode.Uri;
  for (;;) {
    target = vscode.Uri.joinPath(folder, n === 0 ? 'new-schema.dbml' : `new-schema-${n}.dbml`);
    try {
      await vscode.workspace.fs.stat(target);
      n++;
    } catch {
      break;
    }
  }
  await vscode.workspace.fs.writeFile(target, new TextEncoder().encode(content));
  await openInCanvas(target);
}

/** Ativação comum aos hosts Node e web; só o `CliHost` e o lançador do agente mudam. */
export function activateExtension(
  context: vscode.ExtensionContext,
  cli: CliHost,
  agent?: AgentLauncher
): void {
  const diagnostics = vscode.languages.createDiagnosticCollection(DIAGNOSTIC_COLLECTION_NAME);
  context.subscriptions.push(diagnostics);
  // Estado por editor (outline/seleção/status) que as views nativas e a status bar vão consumir.
  const diagramStore = new DiagramEditorStore();
  let corePromise: Promise<DbmlCore> | undefined;
  const loadCore = (): Promise<DbmlCore> => {
    if (!corePromise) {
      corePromise = (async () => {
        const bytes = await vscode.workspace.fs.readFile(
          vscode.Uri.joinPath(context.extensionUri, WEBVIEW_DIST_DIR, HOST_WASM_FILE)
        );
        return createDbmlCore(bytes);
      })();
      corePromise.catch(() => {
        corePromise = undefined;
      });
    }
    return corePromise;
  };
  const savedConnections = new SavedConnectionsService(context.globalState, context.secrets, loadCore);
  const { provider, disposable } = DbmlCustomEditorProvider.registerWithProvider(context, diagnostics, cli, diagramStore);
  context.subscriptions.push(disposable);
  // O diagrama continua ativo quando o foco vai para o Properties; só outro editor ativo o limpa.
  registerActiveDiagramTracking(context, diagramStore);
  registerTreeViews(context, diagramStore, provider, savedConnections);

  // `dbmodeling.defaultEditor` → workbench.editorAssociations (o editor customizado tem priority "option")
  void syncDefaultEditor();
  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration(DEFAULT_EDITOR_CONFIG.FULL_KEY)) void syncDefaultEditor();
    })
  );
  // Modo "both": texto e diagrama em duas abas (o padrão "text" não muda nada)
  registerOpenTextAndDiagram(context);

  let userActionStarted = false;
  context.subscriptions.push(
    diagramStore.onDidChange(() => {
      if (diagramStore.active) userActionStarted = true;
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand(COMMAND_ID.OPEN_WORKBENCH, () => {
      userActionStarted = true;
      return openWorkbench(context);
    }),
    vscode.commands.registerCommand(COMMAND_ID.NEW_FILE, () => {
      userActionStarted = true;
      return newFile();
    }),
    vscode.commands.registerCommand(COMMAND_ID.OPEN_SAMPLE, async () => {
      userActionStarted = true;
      await openSampleDocument(context, openInCanvas);
    }),
    vscode.commands.registerCommand(COMMAND_ID.OPEN_CANVAS, async (uri?: vscode.Uri) => {
      userActionStarted = true;
      const target = uri || vscode.window.activeTextEditor?.document.uri;
      if (target && target.path.toLowerCase().endsWith('.dbml')) {
        await openInCanvas(target);
      } else {
        await openWorkbench(context);
      }
    })
  );

  registerReportIssue(context);

  // Primeira ativação da extensão: abre o `sample.dbml` automaticamente apenas se o workspace não tem `.dbml`.
  void maybeOpenFirstRunSample(context, {
    findDbmlFiles,
    openInCanvas,
    hasUserAction: () => userActionStarted,
    hasActiveDiagram: () => Boolean(diagramStore.active),
  });

  // Texto ao lado, Problems e status bar (atalho "DB Modeling" quando não há diagrama ativo)
  registerStatusAndDiagnostics(context, diagramStore, provider);

  // Importar SQL, conectar ao banco e exportar pela UI nativa (QuickPick, InputBox, diálogos de arquivo)
  registerNativeFlows(context, diagramStore, provider, { cli, loadCore, savedService: savedConnections });

  // Comandos de ação do diagrama, "Ir para tabela…" e atalhos (ticket 08)
  registerDiagramCommands(context, diagramStore, provider);

  // View Properties (WebviewViewProvider, ticket 13)
  registerPropertiesView(context, diagramStore);

  // Agente ACP pelo `dbml acp-bridge` (ADR 0015); sem lançador (host web) não há view nem comandos
  if (agent) registerAgent(context, diagramStore, () => provider.diagnostics, agent);

  // Sala colaborativa ao vivo (ADR 0013): comandos, status bar e view Participantes; presença no webview
  const launchRelay = cli.launchLocalRelay?.bind(cli);
  const launchEdge = cli.launchRtcEdge?.bind(cli);
  const collab = new CollabManager(diagramStore, provider, {
    launchRelay,
    launchEdge,
    resolveCliPath: launchRelay || launchEdge ? () => getTrustedCliPath(context) : undefined,
  });
  provider.setCollabHooks(collab);
  collab.register(context);
}
