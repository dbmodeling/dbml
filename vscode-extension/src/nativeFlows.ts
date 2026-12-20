import * as vscode from 'vscode';
import { EXPORT_ENCODING, isExportImageFormat, type ExportImageFormat } from '../shared/protocol.js';
import type { ConnectionCandidate, GroupId, SavedConnection } from '../shared/saved-types.js';
import { base64ToBytes } from './base64.js';
import type { CliHost } from './cliHost.js';
import { getTrustedCliPath } from './cliPath.js';
import { parseConnectionString, redactSecrets, sqliteRequest } from './connectionString.js';
import {
  APPEND_SEPARATOR,
  CHANGE_ICON,
  CLI_DOWNLOAD_URL,
  cliMissingText,
  COMMAND_ID,
  COMPARE_CHOICE,
  CONNECTION_STRING_EXAMPLE,
  CONSTRAINT_NAMES_FLAG,
  DB_DIALECTS,
  DBML_FILE_FILTER,
  DIAGRAM_EDITOR_VIEW_TYPE,
  EXPORT_DEFAULT_BASENAME,
  EXPORT_FORMAT,
  EXPORT_FORMAT_INFO,
  type ExportFormat,
  type ExportFormatInfo,
  HOST_WASM_FILE,
  IMPORT_SOURCE,
  IMPORT_SQL_FILE_FILTER,
  type ImportSource,
  NATIVE_FLOW_BUILTIN,
  NATIVE_FLOW_COMMAND,
  NATIVE_FLOW_MESSAGE,
  NATIVE_FLOW_TEXT,
  OUTPUT_CHANNEL_NAME,
  POSSIBLE_RENAME_CODE,
  RESULT_TARGET,
  type ResultTarget,
  SAVEABLE_DIALECTS,
  SAVED_CONNECTION_COMMAND,
  SAVED_PICK_CHOICE,
  savedConnectionsText,
  SQL_CONTENT,
  SQL_CONTENT_LABEL,
  SQL_DIALECT,
  SQL_DIALECT_LABEL,
  SQL_DIALECTS,
  SQLITE_FILE_FILTER,
  type SqlContent,
  type SqlDialect,
  TEMP_FILE_INFIX,
  TLS_MODE,
  WEBVIEW_DIST_DIR,
} from './constants.js';
import { createDbmlCore, type DbmlCore, type MigrationRequest } from './dbmlCore.js';
import type { DiagramEditorStore } from './diagramStore.js';
import { driftItems, mergeChanges, type DriftItem } from './driftItems.js';
import type { ExportDataReply } from './exportRequests.js';
import { CliNotFoundError } from './cliNotFound.js';
import type { IntrospectRequest, IntrospectResult } from './introspect.js';
import {
  maskedConnectionString,
  newSavedId,
  readBoundPassword,
  requestToSavedConnection,
  SavedConnectionsService,
  savedConnectionToRequest,
} from './savedConnections.js';
import { formatConnectionHostDb, formatConnectionSummary, type TreeNode } from './treeModel.js';
import { needsWeakTlsWarning } from './weakTls.js';
import { displayPath } from './workspaceFiles.js';

/** O que os fluxos pedem ao editor de diagrama (satisfeito por `DbmlCustomEditorProvider`). */
export interface NativeFlowsProvider {
  requestExport(editorId: string, format: ExportImageFormat): Promise<ExportDataReply>;
}

export interface NativeFlowsDeps {
  /** Execução da CLI `dbml`; sem ela, "Conectar ao banco" explica que não está disponível. */
  cli?: CliHost;
  /** Núcleo DBML do host; padrão: o Wasm copiado para `dist/`. */
  loadCore?: () => Promise<DbmlCore>;
  /** Caminho já verificado da CLI; padrão: `getTrustedCliPath` + `checkCli`. */
  resolveCliPath?: () => Promise<string>;
  /** Serviço compartilhado de conexões salvas (entre `treeViews` e `nativeFlows`). */
  savedService?: SavedConnectionsService;
}

interface IdItem<T extends string> extends vscode.QuickPickItem {
  id: T;
}

/** Pedido de introspecção com metadados de origem (salva ou digitada agora). */
interface ConnectionChoice {
  request: IntrospectRequest;
  /** String bruta digitada agora (para mascaramento de erro). */
  connectionString?: string;
  /** Conexão salva escolhida, se veio da lista/Conectar a…. */
  savedConnection?: SavedConnection;
  /** Digitada agora (e não salva ainda): vale oferecer "Salvar conexão?" depois de conectar. */
  fresh: boolean;
}

const baseName = (path: string): string => path.slice(path.lastIndexOf('/') + 1);
const stripExtension = (name: string): string => name.replace(/\.[^./]+$/, '');
const errorText = (error: unknown): string => (error instanceof Error ? error.message : String(error));

const sqlSection = (title: string, sql: string): string => `-- ===== ${title} =====\n\n${sql.trimEnd()}\n`;
const commentOut = (sql: string): string => sql.trimEnd().replace(/^/gm, '-- ');

/** Trecho de linhas inteiras que muda de `before` para `after`. */
function changedLines(before: string, after: string): { start: number; end: number; text: string } {
  const limit = Math.min(before.length, after.length);
  let start = 0;
  while (start < limit && before[start] === after[start]) start++;
  start = before.lastIndexOf('\n', start - 1) + 1;
  let tail = 0;
  while (tail < limit - start && before[before.length - 1 - tail] === after[after.length - 1 - tail]) tail++;
  const lineBreak = before.indexOf('\n', before.length - tail);
  tail = lineBreak < 0 ? 0 : before.length - lineBreak - 1;
  return { start, end: before.length - tail, text: after.slice(start, after.length - tail) };
}

/** Grava em arquivo temporário e renomeia por cima: nunca deixa o destino pela metade. */
async function writeAtomic(target: vscode.Uri, bytes: Uint8Array): Promise<void> {
  const temp = target.with({ path: `${target.path}${TEMP_FILE_INFIX}${Date.now()}-${Math.random().toString(36).slice(2)}` });
  try {
    await vscode.workspace.fs.writeFile(temp, bytes);
    await vscode.workspace.fs.rename(temp, target, { overwrite: true });
  } catch (error) {
    try {
      await vscode.workspace.fs.delete(temp);
    } catch {
      // o arquivo temporário pode nem ter sido criado
    }
    throw error;
  }
}

function requestToCandidate(req: IntrospectRequest): ConnectionCandidate {
  return {
    dialect: req.dialect,
    host: req.host,
    port: req.port,
    database: req.database,
    user: req.user,
    path: req.path,
    tls: req.tls ?? TLS_MODE.AUTO,
    trust_server_certificate: req.trust_server_certificate,
  };
}

class NativeFlows {
  private log: vscode.OutputChannel | undefined;
  private core: Promise<DbmlCore> | undefined;
  private readonly verifiedClis = new Set<string>();
  private readonly savedService: SavedConnectionsService;

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly store: DiagramEditorStore,
    private readonly provider: NativeFlowsProvider,
    private readonly deps: NativeFlowsDeps
  ) {
    this.savedService =
      deps.savedService ??
      new SavedConnectionsService(context.globalState, context.secrets, () => this.loadCore());
  }

  // --- Importar SQL ---------------------------------------------------------------------------

  async importSql(): Promise<void> {
    const source = await this.pick<ImportSource>(
      [
        { id: IMPORT_SOURCE.FILE, label: NATIVE_FLOW_TEXT.IMPORT_SOURCE_FILE, detail: NATIVE_FLOW_TEXT.IMPORT_SOURCE_FILE_DETAIL },
        { id: IMPORT_SOURCE.CLIPBOARD, label: NATIVE_FLOW_TEXT.IMPORT_SOURCE_CLIPBOARD, detail: NATIVE_FLOW_TEXT.IMPORT_SOURCE_CLIPBOARD_DETAIL },
      ],
      NATIVE_FLOW_TEXT.IMPORT_SOURCE_PLACEHOLDER
    );
    if (!source) return;
    const sql = await this.readSql(source);
    if (sql === undefined) return;
    if (!sql.trim()) {
      void vscode.window.showInformationMessage(NATIVE_FLOW_TEXT.IMPORT_EMPTY);
      return;
    }
    const dialect = await this.pickSqlDialect(NATIVE_FLOW_TEXT.IMPORT_DIALECT_PLACEHOLDER);
    if (!dialect) return;

    // O destino vem antes da conversão: só o Insert enxerga as tabelas do documento ativo (#263).
    const target = await this.pickResultTarget();
    if (!target) return;
    const existing = target === RESULT_TARGET.INSERT_ACTIVE ? await this.activeDocumentText() : undefined;

    const result = (await this.loadCore()).importSql(sql, dialect, existing);
    if (result.warnings.length > 0) {
      for (const w of result.warnings) this.logLine(`SQL ${w.line}:${w.column}: ${w.message}`);
      void vscode.window.showWarningMessage(NATIVE_FLOW_TEXT.importWarnings(result.warnings.length));
    }
    if (!result.dbml.trim()) {
      void vscode.window.showInformationMessage(NATIVE_FLOW_TEXT.IMPORT_NO_TABLES);
      return;
    }
    await this.deliverTo(target, result.dbml);
  }

  private async activeDocumentText(): Promise<string | undefined> {
    const active = this.store.active;
    if (!active) return undefined;
    return (await vscode.workspace.openTextDocument(vscode.Uri.parse(active.documentId))).getText();
  }

  private async readSql(source: ImportSource): Promise<string | undefined> {
    if (source === IMPORT_SOURCE.CLIPBOARD) return vscode.env.clipboard.readText();
    const picked = await vscode.window.showOpenDialog({
      canSelectMany: false,
      openLabel: NATIVE_FLOW_TEXT.IMPORT_OPEN_LABEL,
      filters: { [IMPORT_SQL_FILE_FILTER.NAME]: [...IMPORT_SQL_FILE_FILTER.EXTENSIONS] },
    });
    const uri = picked?.[0];
    if (!uri) return undefined;
    return new TextDecoder().decode(await vscode.workspace.fs.readFile(uri));
  }

  // --- Conectar ao banco e conexões salvas ----------------------------------------------------

  async connectDatabase(target?: IntrospectRequest['dialect'] | SavedConnection): Promise<void> {
    const read = await this.readDatabase(target, false);
    if (!read) return;
    const deliveredDocId = await this.deliver(read.result.dbml);
    if (deliveredDocId) {
      if (read.savedConnection) {
        this.savedService.origins.set(deliveredDocId, {
          connectionId: read.savedConnection.id,
          rev: read.savedConnection.rev,
        });
        this.savedService.fireDidChange();
      } else if (read.fresh) {
        const candidate = requestToCandidate(read.request);
        const suggestedName = await this.savedService.suggestName(candidate);
        this.savedService.origins.setUnsaved(deliveredDocId, { candidate, suggestedName });
      }
    }
    if (read.fresh) {
      await this.offerSaveAfterConnect(read.request, deliveredDocId);
    }
  }

  /** QuickPick "Conectar a…" (label = nome, description = grupo, detail = host/db). */
  async connectToSaved(): Promise<void> {
    const text = savedConnectionsText(vscode.env.language);
    const view = await this.savedService.getSortedView();
    const groupNames = new Map(view.groups.map((g) => [g.group.id, g.group.name]));
    const all = [...view.groups.flatMap((g) => g.connections), ...view.ungrouped];
    if (all.length === 0) {
      const action = await vscode.window.showInformationMessage(text.panelEmpty, text.panelNew);
      if (action === text.panelNew) await this.newConnection();
      return;
    }

    const picked = await vscode.window.showQuickPick(
      all.map((conn) => ({
        label: conn.name,
        description: conn.group ? groupNames.get(conn.group) ?? text.groupNone : text.groupNone,
        detail: formatConnectionHostDb(conn),
        connection: conn,
      })),
      { placeHolder: text.actConnectTo, matchOnDescription: true, matchOnDetail: true }
    );
    if (!picked) return;
    await this.connectDatabase(picked.connection);
  }

  /** Fluxo "Nova conexão" (menu / welcome / palette). */
  async newConnection(): Promise<void> {
    const dialect = await this.pick<IntrospectRequest['dialect']>(
      DB_DIALECTS.map((id) => ({ id, label: SQL_DIALECT_LABEL[id] })),
      NATIVE_FLOW_TEXT.CONNECT_DIALECT_PLACEHOLDER
    );
    if (!dialect) return;
    const entered = await this.promptConnectionInput(dialect);
    if (!entered) return;
    await this.saveConnectionWizard({ request: entered.request });
  }

  /** Fluxo "Editar conexão" (menu da árvore ou palette). */
  async editConnection(arg?: unknown): Promise<void> {
    const conn = await this.resolveSavedConnectionArg(arg);
    if (!conn) return;

    let nextRequest = savedConnectionToRequest(conn, '');
    let passwordEdited = false;

    if (conn.dialect === SQL_DIALECT.SQLITE) {
      const picked = await vscode.window.showOpenDialog({
        canSelectMany: false,
        openLabel: NATIVE_FLOW_TEXT.CONNECT_SQLITE_OPEN_LABEL,
        filters: { [SQLITE_FILE_FILTER.NAME]: [...SQLITE_FILE_FILTER.EXTENSIONS] },
      });
      if (picked?.[0]) nextRequest = sqliteRequest(picked[0].fsPath);
    } else {
      const text = savedConnectionsText(vscode.env.language);
      const masked = maskedConnectionString(conn);
      const typed = await vscode.window.showInputBox({
        prompt: text.dlgEditTitle(conn.name),
        value: masked,
        placeHolder: NATIVE_FLOW_TEXT.connectPlaceholder(CONNECTION_STRING_EXAMPLE[conn.dialect]),
        password: false,
        ignoreFocusOut: true,
        validateInput: (value) => {
          try {
            parseConnectionString(conn.dialect, value);
            return undefined;
          } catch {
            return NATIVE_FLOW_TEXT.CONNECT_INVALID;
          }
        },
      });
      if (typed === undefined) return;
      const parsed = parseConnectionString(conn.dialect, typed);
      passwordEdited = parsed.password !== '' && parsed.password !== '***';
      nextRequest = { ...parsed, password: passwordEdited ? parsed.password : '', schemas: [...conn.schemas] };
    }

    await this.saveConnectionWizard({
      existing: conn,
      request: nextRequest,
      passwordProvided: passwordEdited,
    });
  }

  /** Comando "Salvar conexão atual" quando o documento ativo veio de conexão não salva. */
  async saveCurrentConnection(): Promise<void> {
    const text = savedConnectionsText(vscode.env.language);
    const active = this.store.active;
    if (!active) {
      void vscode.window.showInformationMessage(text.noActiveDiagram);
      return;
    }
    const unsaved = this.savedService.origins.getUnsaved(active.documentId);
    if (!unsaved) {
      void vscode.window.showInformationMessage(text.noCurrentOrigin);
      return;
    }
    const req: IntrospectRequest = {
      dialect: unsaved.candidate.dialect,
      host: unsaved.candidate.host ?? '',
      port: unsaved.candidate.port ?? null,
      database: unsaved.candidate.database ?? '',
      user: unsaved.candidate.user ?? '',
      password: '',
      path: unsaved.candidate.path ?? '',
      trust_server_certificate: unsaved.candidate.trust_server_certificate ?? false,
      tls: unsaved.candidate.tls ?? TLS_MODE.AUTO,
      schemas: [],
    };
    await this.saveConnectionWizard({
      request: req,
      initialName: unsaved.suggestedName,
      documentIdToBind: active.documentId,
      allowPromptingPassword: req.dialect !== SQL_DIALECT.SQLITE,
    });
  }

  /** "Reimportar do banco" usando diretamente a origem salva do documento ativo (D8). */
  async reimportFromOrigin(): Promise<void> {
    const text = savedConnectionsText(vscode.env.language);
    const active = this.store.active;
    if (!active) {
      void vscode.window.showInformationMessage(text.noActiveDiagram);
      return;
    }
    const conn = await this.resolveOriginConnection(active.documentId);
    if (!conn) return;
    const read = await this.readSavedConnection(conn, false);
    if (!read) return;

    const uri = vscode.Uri.parse(active.documentId);
    const document = await vscode.workspace.openTextDocument(uri);
    const before = document.getText();
    if (read.result.dbml !== before) {
      const { start, end, text: replacement } = changedLines(before, read.result.dbml);
      const edit = new vscode.WorkspaceEdit();
      edit.replace(uri, new vscode.Range(document.positionAt(start), document.positionAt(end)), replacement);
      if (!(await vscode.workspace.applyEdit(edit))) {
        void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.INSERT_REJECTED);
        return;
      }
    }
    const latestConn = read.savedConnection ?? conn;
    this.savedService.origins.set(active.documentId, { connectionId: latestConn.id, rev: latestConn.rev });
    this.savedService.fireDidChange();
  }

  private async resolveSavedConnectionArg(arg: unknown): Promise<SavedConnection | undefined> {
    const fromNode = (arg as TreeNode | undefined)?.savedConnection;
    if (fromNode) return (await this.savedService.getConnection(fromNode.id)) ?? fromNode;
    const text = savedConnectionsText(vscode.env.language);
    const view = await this.savedService.getSortedView();
    const groupNames = new Map(view.groups.map((g) => [g.group.id, g.group.name]));
    const all = [...view.groups.flatMap((g) => g.connections), ...view.ungrouped];
    if (all.length === 0) {
      void vscode.window.showInformationMessage(text.panelEmpty);
      return undefined;
    }
    const picked = await vscode.window.showQuickPick(
      all.map((conn) => ({
        label: conn.name,
        description: conn.group ? groupNames.get(conn.group) ?? text.groupNone : text.groupNone,
        detail: formatConnectionHostDb(conn),
        connection: conn,
      })),
      { placeHolder: text.pickConnectionPlaceholder, matchOnDescription: true, matchOnDetail: true }
    );
    return picked?.connection;
  }

  private async resolveOriginConnection(documentId: string): Promise<SavedConnection | undefined> {
    const text = savedConnectionsText(vscode.env.language);
    const origin = this.savedService.origins.get(documentId);
    if (!origin) {
      void vscode.window.showInformationMessage(text.noCurrentOrigin);
      return undefined;
    }
    const conn = await this.savedService.getConnection(origin.connectionId);
    if (!conn) {
      void vscode.window.showWarningMessage(text.originMissing);
      return undefined;
    }
    if (conn.rev !== origin.rev) {
      const answer = await vscode.window.showWarningMessage(text.originChanged(conn.name), text.originContinue);
      if (answer !== text.originContinue) return undefined;
    }
    return conn;
  }

  private async offerSaveAfterConnect(request: IntrospectRequest, documentId?: string): Promise<void> {
    const text = savedConnectionsText(vscode.env.language);
    const suggested = await this.savedService.suggestName(requestToCandidate(request));
    const choice = await vscode.window.showInformationMessage(text.toastSaveAfter(suggested), text.toastSaveAction);
    if (choice !== text.toastSaveAction) return;
    await this.saveConnectionWizard({
      request,
      initialName: suggested,
      documentIdToBind: documentId,
      passwordProvided: request.dialect !== SQL_DIALECT.SQLITE && request.password.length > 0,
    });
  }

  private async saveConnectionWizard(opts: {
    existing?: SavedConnection;
    request: IntrospectRequest;
    initialName?: string;
    documentIdToBind?: string;
    passwordProvided?: boolean;
    allowPromptingPassword?: boolean;
  }): Promise<SavedConnection | undefined> {
    const text = savedConnectionsText(vscode.env.language);
    const candidate = requestToCandidate(opts.request);
    candidate.exclude_id = opts.existing?.id ?? null;

    // 1. Aviso de duplicata não bloqueante (com opção "Abrir").
    const duplicate = await this.savedService.findDuplicate(candidate);
    if (duplicate) {
      const dupAction = await vscode.window.showWarningMessage(
        text.warnDup(duplicate.name),
        text.warnDupOpen,
        text.warnDupContinue
      );
      if (dupAction === undefined) return undefined;
      if (dupAction === text.warnDupOpen) {
        await this.editConnection({ savedConnection: duplicate });
        return undefined;
      }
    }

    // 2. Aviso de TLS fraco em host remoto ao salvar (ticket 14).
    if (needsWeakTlsWarning({
      dialect: opts.request.dialect,
      host: opts.request.host,
      tls: opts.request.tls ?? TLS_MODE.AUTO,
      trust_server_certificate: opts.request.trust_server_certificate,
    })) {
      void vscode.window.showWarningMessage(text.warnWeakTlsSave);
    }

    // 3. Nome (placeholder com sugestão).
    const suggested = await this.savedService.suggestName(candidate);
    const typedName = await vscode.window.showInputBox({
      prompt: text.dlgName,
      value: opts.existing?.name ?? opts.initialName ?? '',
      placeHolder: text.dlgNamePlaceholder(suggested),
      ignoreFocusOut: true,
    });
    if (typedName === undefined) return undefined;
    const finalName = typedName.trim() || suggested;

    // 4. Grupo ("Sem grupo", existentes ou "Novo grupo…").
    const groups = await this.savedService.listGroups();
    const groupItems: Array<{ id: string; label: string; groupId: GroupId | null }> = [
      { id: SAVED_PICK_CHOICE.UNGROUPED, label: text.groupNone, groupId: null },
      ...groups.map((g) => ({ id: g.id, label: g.name, groupId: g.id })),
      { id: SAVED_PICK_CHOICE.NEW_GROUP, label: text.groupNew, groupId: null },
    ];
    const pickedGroup = await vscode.window.showQuickPick(groupItems, { placeHolder: text.dlgGroup });
    if (!pickedGroup) return undefined;

    let groupId: GroupId | null = pickedGroup.groupId;
    let groupLabel = groupId ? (groups.find((g) => g.id === groupId)?.name ?? text.groupNone) : text.groupNone;
    if (pickedGroup.id === SAVED_PICK_CHOICE.NEW_GROUP) {
      const newGroupName = await vscode.window.showInputBox({ prompt: text.promptNewGroup, ignoreFocusOut: true });
      if (!newGroupName?.trim()) return undefined;
      const newGroupId = newSavedId();
      const createdGroup = await this.savedService.addGroup(newGroupName.trim(), newGroupId);
      if (createdGroup.applied.status === 'applied') {
        groupId = newGroupId;
        groupLabel = newGroupName.trim();
      }
    }

    // Aviso não bloqueante de nome repetido no mesmo grupo.
    if (await this.savedService.hasNameClash(finalName, groupId, opts.existing?.id ?? null)) {
      void vscode.window.showWarningMessage(text.warnNameRepeat(finalName));
    }

    // 5. Salvar senha no cofre?
    let passwordToStore: string | undefined;
    let clearPassword = false;
    const hasNonEmptyPw = opts.request.dialect !== SQL_DIALECT.SQLITE && Boolean(opts.request.password);
    if (opts.request.dialect !== SQL_DIALECT.SQLITE && (hasNonEmptyPw || opts.allowPromptingPassword || opts.existing)) {
      const pwChoice = await this.pick(
        [
          { id: SAVED_PICK_CHOICE.SAVE_PASSWORD_YES, label: text.dlgSavePwYes },
          { id: SAVED_PICK_CHOICE.SAVE_PASSWORD_NO, label: text.dlgSavePwNo },
        ],
        text.dlgSavePw
      );
      if (!pwChoice) return undefined;
      if (pwChoice === SAVED_PICK_CHOICE.SAVE_PASSWORD_YES) {
        if (hasNonEmptyPw) {
          passwordToStore = opts.request.password;
        } else if (!opts.existing || !opts.existing.password_saved || opts.allowPromptingPassword) {
          const enteredPw = await vscode.window.showInputBox({
            prompt: text.promptPasswordFor(finalName),
            password: true,
            ignoreFocusOut: true,
          });
          if (enteredPw === undefined) return undefined;
          if (enteredPw) passwordToStore = enteredPw;
        }
      } else {
        clearPassword = true;
      }
    }

    // 6. Salvar vs Salvar como nova (quando em modo edição).
    let saveAsNew = !opts.existing;
    if (opts.existing) {
      const mode = await this.pick(
        [
          { id: SAVED_PICK_CHOICE.SAVE, label: text.dlgSave },
          { id: SAVED_PICK_CHOICE.SAVE_AS_NEW, label: text.dlgSaveAsNew },
        ],
        text.dlgSaveModePlaceholder
      );
      if (!mode) return undefined;
      saveAsNew = mode === SAVED_PICK_CHOICE.SAVE_AS_NEW;
    }

    let saved: SavedConnection | undefined;
    if (saveAsNew) {
      const newId = newSavedId();
      const draft = requestToSavedConnection(opts.request, newId, finalName, groupId, Boolean(passwordToStore), 0);
      const res = await this.savedService.addConnection(draft, passwordToStore);
      saved = res.state.connections.find((c) => c.id === newId);
    } else if (opts.existing) {
      const draft = requestToSavedConnection(
        opts.request,
        opts.existing.id,
        finalName,
        groupId,
        opts.existing.password_saved,
        opts.existing.rev
      );
      const res = await this.savedService.updateConnection(opts.existing, draft, {
        newPassword: passwordToStore,
        clearPassword,
      });
      saved = res.state.connections.find((c) => c.id === opts.existing!.id);
    }

    if (saved) {
      void vscode.window.showInformationMessage(text.dlgSaved(groupLabel));
      if (opts.documentIdToBind) {
        this.savedService.origins.set(opts.documentIdToBind, { connectionId: saved.id, rev: saved.rev });
        this.savedService.fireDidChange();
      }
    }
    return saved;
  }

  /**
   * Escolhe a conexão e lê o catálogo; `undefined` se o usuário desistiu ou a leitura falhou (já avisada).
   */
  private async readDatabase(
    target: IntrospectRequest['dialect'] | SavedConnection | undefined,
    constraintNames: boolean
  ): Promise<{
    request: IntrospectRequest;
    result: IntrospectResult;
    savedConnection?: SavedConnection;
    fresh: boolean;
  } | undefined> {
    if (!this.ensureCliAndTrust()) return undefined;

    if (target && typeof target === 'object') {
      const latest = (await this.savedService.getConnection(target.id)) ?? target;
      return this.readSavedConnection(latest, constraintNames);
    }

    const dialect =
      target ??
      (await this.pick<IntrospectRequest['dialect']>(
        DB_DIALECTS.map((id) => ({ id, label: SQL_DIALECT_LABEL[id] })),
        NATIVE_FLOW_TEXT.CONNECT_DIALECT_PLACEHOLDER
      ));
    if (!dialect) return undefined;

    const choice = await this.chooseConnection(dialect, target !== undefined);
    if (!choice) return undefined;

    if (choice.savedConnection) {
      return this.readSavedConnection(choice.savedConnection, constraintNames);
    }

    const secrets = [choice.connectionString ?? '', choice.request.password];
    const request = constraintNames ? { ...choice.request, constraint_names: true } : choice.request;
    const result = await this.runIntrospectWithProgress(request, constraintNames, secrets);
    if (!result) return undefined;

    return { request, result, fresh: choice.fresh };
  }

  private async readSavedConnection(
    conn: SavedConnection,
    constraintNames: boolean
  ): Promise<{
    request: IntrospectRequest;
    result: IntrospectResult;
    savedConnection: SavedConnection;
    fresh: boolean;
  } | undefined> {
    if (!this.ensureCliAndTrust()) return undefined;
    const text = savedConnectionsText(vscode.env.language);

    // Ticket 14: confirmação inline (não modal) na primeira conexão remota com TLS fraco nesta rev.
    if (this.savedService.weakTlsAck.needsConfirmation(conn)) {
      const answer = await vscode.window.showWarningMessage(
        text.warnWeakTlsConnect(conn.name, conn.host),
        text.warnWeakTlsConfirmAction
      );
      if (answer !== text.warnWeakTlsConfirmAction) return undefined;
      this.savedService.weakTlsAck.acknowledge(conn.id, conn.rev);
    }

    let currentConn = conn;
    let password = '';
    let saveUpdatedPasswordOnSuccess = false;

    if (currentConn.dialect !== SQL_DIALECT.SQLITE) {
      if (currentConn.password_saved) {
        const lookup = await readBoundPassword(this.context.secrets, currentConn);
        if (lookup.status === 'ok') {
          password = lookup.password;
        } else {
          const updated = await this.savedService.clearPasswordSavedFlag(currentConn);
          currentConn = updated.state.connections.find((c) => c.id === currentConn.id) ?? {
            ...currentConn,
            password_saved: false,
          };
          const reason = lookup.status === 'target_changed' ? text.errTargetChanged : text.errPwMissing;
          void vscode.window.showWarningMessage(reason);
          const recovered = await this.promptPasswordAndSaveChoice(currentConn);
          if (!recovered) return undefined;
          password = recovered.password;
          saveUpdatedPasswordOnSuccess = recovered.savePassword;
        }
      } else {
        const entered = await vscode.window.showInputBox({
          prompt: text.promptPasswordFor(currentConn.name),
          password: true,
          ignoreFocusOut: true,
        });
        if (entered === undefined) return undefined;
        password = entered;
      }
    }

    const secrets = [password];
    const request = savedConnectionToRequest(currentConn, password, constraintNames);
    const cli = this.deps.cli!;
    let result: IntrospectResult;
    try {
      const cliPath = await this.cliPath();
      result = await vscode.window.withProgress(
        { location: vscode.ProgressLocation.Notification, title: NATIVE_FLOW_TEXT.CONNECT_PROGRESS, cancellable: false },
        () => cli.introspect(cliPath, request)
      );
    } catch (error) {
      const oldCli = constraintNames && errorText(error).includes(CONSTRAINT_NAMES_FLAG);
      if (oldCli) {
        await this.reportFailure(new Error(NATIVE_FLOW_TEXT.COMPARE_OLD_CLI), secrets);
        return undefined;
      }

      // D9: recuperação de senha recusada sem perder os outros dados; só grava após sucesso.
      if (currentConn.dialect !== SQL_DIALECT.SQLITE) {
        const message = redactSecrets(errorText(error), secrets);
        this.logLine(message);
        const action = await vscode.window.showErrorMessage(
          NATIVE_FLOW_TEXT.FAILED_PREFIX + message,
          text.authFailedEnterPassword,
          NATIVE_FLOW_TEXT.SHOW_LOG
        );
        if (action === NATIVE_FLOW_TEXT.SHOW_LOG) {
          this.log?.show();
          return undefined;
        }
        if (action !== text.authFailedEnterPassword) return undefined;

        const retried = await this.promptPasswordAndSaveChoice(currentConn, true);
        if (!retried) return undefined;
        const retryReq = savedConnectionToRequest(currentConn, retried.password, constraintNames);
        const retryResult = await this.runIntrospectWithProgress(retryReq, constraintNames, [retried.password]);
        if (!retryResult) return undefined;

        if (retried.savePassword && retried.password) {
          const updated = await this.savedService.updateConnection(currentConn, currentConn, {
            newPassword: retried.password,
            recordUndo: false,
          });
          currentConn = updated.state.connections.find((c) => c.id === currentConn.id) ?? currentConn;
        }
        this.emitResultWarnings(retryResult, [retried.password]);
        return { request: retryReq, result: retryResult, savedConnection: currentConn, fresh: false };
      }

      await this.reportFailure(error, secrets);
      return undefined;
    }

    if (saveUpdatedPasswordOnSuccess && password) {
      const updated = await this.savedService.updateConnection(currentConn, currentConn, {
        newPassword: password,
        recordUndo: false,
      });
      currentConn = updated.state.connections.find((c) => c.id === currentConn.id) ?? currentConn;
    }
    this.emitResultWarnings(result, secrets);
    return { request, result, savedConnection: currentConn, fresh: false };
  }

  private async promptPasswordAndSaveChoice(
    conn: SavedConnection,
    isNewPassword = false
  ): Promise<{ password: string; savePassword: boolean } | undefined> {
    const text = savedConnectionsText(vscode.env.language);
    const password = await vscode.window.showInputBox({
      prompt: isNewPassword ? text.promptNewPasswordFor(conn.name) : text.promptPasswordFor(conn.name),
      password: true,
      ignoreFocusOut: true,
    });
    if (password === undefined) return undefined;
    const choice = await this.pick(
      [
        { id: SAVED_PICK_CHOICE.SAVE_PASSWORD_YES, label: text.updateSavedPasswordYes },
        { id: SAVED_PICK_CHOICE.SAVE_PASSWORD_NO, label: text.updateSavedPasswordNo },
      ],
      text.errPwUpdate
    );
    if (!choice) return undefined;
    return { password, savePassword: choice === SAVED_PICK_CHOICE.SAVE_PASSWORD_YES };
  }

  private ensureCliAndTrust(): boolean {
    const cli = this.deps.cli;
    if (!cli || cli.unavailableReason) {
      void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.UNAVAILABLE_PREFIX + (cli?.unavailableReason ?? ''));
      return false;
    }
    if (!vscode.workspace.isTrusted) {
      void vscode.window.showWarningMessage(NATIVE_FLOW_TEXT.UNTRUSTED, NATIVE_FLOW_TEXT.MANAGE_TRUST).then((answer) => {
        if (answer === NATIVE_FLOW_TEXT.MANAGE_TRUST) {
          return vscode.commands.executeCommand(NATIVE_FLOW_BUILTIN.MANAGE_TRUST);
        }
        return undefined;
      });
      return false;
    }
    return true;
  }

  private async runIntrospectWithProgress(
    request: IntrospectRequest,
    constraintNames: boolean,
    secrets: readonly string[]
  ): Promise<IntrospectResult | undefined> {
    const cli = this.deps.cli!;
    try {
      const cliPath = await this.cliPath();
      const result = await vscode.window.withProgress(
        { location: vscode.ProgressLocation.Notification, title: NATIVE_FLOW_TEXT.CONNECT_PROGRESS, cancellable: false },
        () => cli.introspect(cliPath, request)
      );
      this.emitResultWarnings(result, secrets);
      return result;
    } catch (error) {
      const oldCli = constraintNames && errorText(error).includes(CONSTRAINT_NAMES_FLAG);
      await this.reportFailure(oldCli ? new Error(NATIVE_FLOW_TEXT.COMPARE_OLD_CLI) : error, secrets);
      return undefined;
    }
  }

  private emitResultWarnings(result: IntrospectResult, secrets: readonly string[]): void {
    if (result.warnings.length > 0) {
      for (const warning of result.warnings) this.logLine(redactSecrets(warning, secrets));
      void vscode.window.showWarningMessage(NATIVE_FLOW_TEXT.connectWarnings(result.warnings.length));
    }
  }

  // --- Comparar com o banco e migrar ------------------------------------------------------------

  async compareDatabase(preset?: IntrospectRequest['dialect'] | SavedConnection): Promise<void> {
    const uri = this.activeUri(NATIVE_FLOW_TEXT.COMPARE_NO_ACTIVE);
    if (!uri) return;

    let target = preset;
    if (!target) {
      const activeOrigin = this.savedService.origins.get(uri.toString());
      if (activeOrigin) {
        const originConn = await this.resolveOriginConnection(uri.toString());
        if (!originConn) return;
        target = originConn;
      }
    }

    const read = await this.readDatabase(target, true);
    if (!read) return;
    const { request, result } = read;
    const core = await this.loadCore();
    const model = (await vscode.workspace.openTextDocument(uri)).getText();
    const items = driftItems(core.drift(model, result.dbml, request.dialect, request.schemas));
    if (items.length === 0) {
      void vscode.window.showInformationMessage(NATIVE_FLOW_TEXT.COMPARE_IN_SYNC);
      return;
    }
    const next = await this.pick(
      [
        { id: COMPARE_CHOICE.BRING, label: NATIVE_FLOW_TEXT.COMPARE_BRING, detail: NATIVE_FLOW_TEXT.COMPARE_BRING_DETAIL },
        { id: COMPARE_CHOICE.MIGRATE, label: NATIVE_FLOW_TEXT.COMPARE_MIGRATE, detail: NATIVE_FLOW_TEXT.COMPARE_MIGRATE_DETAIL },
      ],
      NATIVE_FLOW_TEXT.comparePlaceholder(items.length)
    );
    if (next === COMPARE_CHOICE.BRING) await this.bringToModel(uri, items);
    if (next === COMPARE_CHOICE.MIGRATE) {
      await this.showMigration({
        base: result.dbml,
        head: model,
        dialect: request.dialect,
        renames: [],
        database: true,
        schemas: request.schemas,
      });
    }
  }

  /** Leva as diferenças marcadas para o DBML, numa edição só (um undo). */
  private async bringToModel(uri: vscode.Uri, items: readonly DriftItem[]): Promise<void> {
    const picked = await vscode.window.showQuickPick(
      items.map((item) => ({
        label: `${CHANGE_ICON[item.kind]} ${item.label}`,
        description: `${NATIVE_FLOW_TEXT.CHANGE_LABEL[item.kind]} · ${item.detail}`,
        item,
      })),
      { placeHolder: NATIVE_FLOW_TEXT.COMPARE_ITEMS_PLACEHOLDER, canPickMany: true, matchOnDescription: true }
    );
    if (!picked || picked.length === 0) return;
    const document = await vscode.workspace.openTextDocument(uri);
    const before = document.getText();
    const after = (await this.loadCore()).bringToModel(before, mergeChanges(picked.map((p) => p.item)));
    if (after === before) {
      void vscode.window.showWarningMessage(NATIVE_FLOW_TEXT.COMPARE_NOTHING_APPLIED);
      return;
    }
    const { start, end, text } = changedLines(before, after);
    const edit = new vscode.WorkspaceEdit();
    edit.replace(uri, new vscode.Range(document.positionAt(start), document.positionAt(end)), text);
    if (!(await vscode.workspace.applyEdit(edit))) void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.INSERT_REJECTED);
  }

  /** Migração de outro arquivo DBML (a versão anterior) para o diagrama ativo. */
  async generateMigration(): Promise<void> {
    const uri = this.activeUri(NATIVE_FLOW_TEXT.MIGRATION_NO_ACTIVE);
    if (!uri) return;
    const picked = await vscode.window.showOpenDialog({
      canSelectMany: false,
      title: NATIVE_FLOW_TEXT.MIGRATION_OPEN_TITLE,
      openLabel: NATIVE_FLOW_TEXT.MIGRATION_OPEN_LABEL,
      filters: { [DBML_FILE_FILTER.NAME]: [...DBML_FILE_FILTER.EXTENSIONS] },
    });
    const baseUri = picked?.[0];
    if (!baseUri) return;
    const dialect = await this.pickSqlDialect(NATIVE_FLOW_TEXT.MIGRATION_DIALECT_PLACEHOLDER);
    if (!dialect) return;
    const base = new TextDecoder().decode(await vscode.workspace.fs.readFile(baseUri));
    const head = (await vscode.workspace.openTextDocument(uri)).getText();
    await this.showMigration({ base, head, dialect, renames: [], database: false, schemas: [] });
  }

  /** Pergunta o que foi renomeado, gera o script e o abre num documento SQL sem título. */
  private async showMigration(request: MigrationRequest): Promise<void> {
    const core = await this.loadCore();
    let result = core.migration(request);
    const hints = result.warnings.filter((w) => w.code === POSSIBLE_RENAME_CODE).map((w) => w.target);
    if (hints.length > 0) {
      const renamed = await vscode.window.showQuickPick(
        hints.map((hint) => ({ label: hint.replace('=', ' → '), hint })),
        { placeHolder: NATIVE_FLOW_TEXT.MIGRATION_RENAME_PLACEHOLDER, canPickMany: true }
      );
      if (!renamed) return;
      if (renamed.length > 0) result = core.migration({ ...request, renames: renamed.map((r) => r.hint) });
    }
    if (!result.up && !result.down) {
      void vscode.window.showInformationMessage(NATIVE_FLOW_TEXT.MIGRATION_EMPTY);
      return;
    }
    const content = [
      sqlSection(NATIVE_FLOW_TEXT.MIGRATION_UP_TITLE, result.up),
      sqlSection(NATIVE_FLOW_TEXT.MIGRATION_DOWN_TITLE, commentOut(result.down)),
    ].join('\n');
    const document = await vscode.workspace.openTextDocument({ language: NATIVE_FLOW_BUILTIN.SQL_LANGUAGE_ID, content });
    await vscode.window.showTextDocument(document);
    const destructive = result.warnings.filter((w) => w.destructive).length;
    if (destructive > 0) void vscode.window.showWarningMessage(NATIVE_FLOW_TEXT.migrationDestructive(destructive));
  }

  private activeUri(missing: string): vscode.Uri | undefined {
    if (this.store.active) return vscode.Uri.parse(this.store.active.documentId);
    void vscode.window.showInformationMessage(missing);
    return undefined;
  }

  /** Guardada(s) do dialeto, nova digitada ou, no SQLite, um arquivo. */
  private async chooseConnection(
    dialect: IntrospectRequest['dialect'],
    preferSaved = false
  ): Promise<ConnectionChoice | undefined> {
    const savedOfDialect = (await this.savedService.listConnections()).filter((c) => c.dialect === dialect);
    if (savedOfDialect.length > 0) {
      if (preferSaved && savedOfDialect.length === 1) {
        return { request: savedConnectionToRequest(savedOfDialect[0]), savedConnection: savedOfDialect[0], fresh: false };
      }
      const picked = await vscode.window.showQuickPick(
        [
          ...savedOfDialect.map((conn) => ({
            id: conn.id,
            label: conn.name,
            detail: formatConnectionSummary(conn),
            connection: conn,
          })),
          { id: SAVED_PICK_CHOICE.ENTER_NEW_CONNECTION, label: NATIVE_FLOW_TEXT.CONNECT_NEW, detail: undefined, connection: undefined },
        ],
        { placeHolder: NATIVE_FLOW_TEXT.CONNECT_SAVED_PLACEHOLDER, matchOnDetail: true }
      );
      if (!picked) return undefined;
      if (picked.connection) {
        return { request: savedConnectionToRequest(picked.connection), savedConnection: picked.connection, fresh: false };
      }
    }

    return this.promptConnectionInput(dialect);
  }

  private async promptConnectionInput(dialect: IntrospectRequest['dialect']): Promise<ConnectionChoice | undefined> {
    if (dialect === SQL_DIALECT.SQLITE) {
      const picked = await vscode.window.showOpenDialog({
        canSelectMany: false,
        openLabel: NATIVE_FLOW_TEXT.CONNECT_SQLITE_OPEN_LABEL,
        filters: { [SQLITE_FILE_FILTER.NAME]: [...SQLITE_FILE_FILTER.EXTENSIONS] },
      });
      const file = picked?.[0];
      return file ? { request: sqliteRequest(file.fsPath), fresh: true } : undefined;
    }

    const label = SQL_DIALECT_LABEL[dialect];
    const typed = await vscode.window.showInputBox({
      prompt: NATIVE_FLOW_TEXT.connectPrompt(label),
      placeHolder: NATIVE_FLOW_TEXT.connectPlaceholder(CONNECTION_STRING_EXAMPLE[dialect]),
      password: true,
      ignoreFocusOut: true,
      validateInput: (value) => {
        try {
          parseConnectionString(dialect, value);
          return undefined;
        } catch {
          return NATIVE_FLOW_TEXT.CONNECT_INVALID;
        }
      },
    });
    if (typed === undefined) return undefined;
    return { request: parseConnectionString(dialect, typed), connectionString: typed.trim(), fresh: true };
  }

  /** Caminho da CLI já verificado (presença e versão), conferido uma vez por caminho. */
  private async cliPath(): Promise<string> {
    if (this.deps.resolveCliPath) return this.deps.resolveCliPath();
    const path = await getTrustedCliPath(this.context);
    if (!this.verifiedClis.has(path)) {
      await this.deps.cli?.checkCli(path);
      this.verifiedClis.add(path);
    }
    return path;
  }

  // --- Destino do DBML gerado -----------------------------------------------------------------

  /** Pergunta o que fazer com o DBML (novo esquema, arquivo ou inserir no ativo) e executa. */
  private async deliver(dbml: string): Promise<string | undefined> {
    const target = await this.pickResultTarget();
    return target ? this.deliverTo(target, dbml) : undefined;
  }

  private async pickResultTarget(): Promise<ResultTarget | undefined> {
    const items: Array<IdItem<ResultTarget>> = [
      { id: RESULT_TARGET.NEW_DOCUMENT, label: NATIVE_FLOW_TEXT.RESULT_NEW, detail: NATIVE_FLOW_TEXT.RESULT_NEW_DETAIL },
      { id: RESULT_TARGET.SAVE_FILE, label: NATIVE_FLOW_TEXT.RESULT_SAVE, detail: NATIVE_FLOW_TEXT.RESULT_SAVE_DETAIL },
    ];
    if (this.store.active) {
      items.push({ id: RESULT_TARGET.INSERT_ACTIVE, label: NATIVE_FLOW_TEXT.RESULT_INSERT, detail: NATIVE_FLOW_TEXT.RESULT_INSERT_DETAIL });
    }
    return this.pick(items, NATIVE_FLOW_TEXT.RESULT_PLACEHOLDER);
  }

  private async deliverTo(target: ResultTarget, dbml: string): Promise<string | undefined> {
    if (target === RESULT_TARGET.NEW_DOCUMENT) {
      const doc = await vscode.workspace.openTextDocument({ language: NATIVE_FLOW_BUILTIN.DBML_LANGUAGE_ID, content: dbml });
      await this.openInDiagram(doc.uri);
      return doc.uri.toString();
    }
    if (target === RESULT_TARGET.SAVE_FILE) {
      const uri = await vscode.window.showSaveDialog({
        saveLabel: NATIVE_FLOW_TEXT.SAVE_LABEL,
        defaultUri: this.siblingUri(`${EXPORT_DEFAULT_BASENAME}.${DBML_FILE_FILTER.EXTENSIONS[0]}`),
        filters: { [DBML_FILE_FILTER.NAME]: [...DBML_FILE_FILTER.EXTENSIONS] },
      });
      if (!uri) return undefined;
      await writeAtomic(uri, new TextEncoder().encode(dbml));
      await this.openInDiagram(uri);
      return uri.toString();
    }
    const inserted = await this.insertIntoActive(dbml);
    return inserted ? this.store.active?.documentId : undefined;
  }

  private async insertIntoActive(dbml: string): Promise<boolean> {
    const active = this.store.active;
    if (!active) {
      void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.INSERT_NO_ACTIVE);
      return false;
    }
    const uri = vscode.Uri.parse(active.documentId);
    const document = await vscode.workspace.openTextDocument(uri);
    const existing = document.getText();
    const conflicts = (await this.loadCore()).importConflicts(existing, dbml);
    if (conflicts.length > 0) {
      void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.insertConflicts(conflicts.join(', ')));
      return false;
    }
    const lead = existing.length === 0 || existing.endsWith(APPEND_SEPARATOR) ? '' : APPEND_SEPARATOR;
    const separator = existing.length === 0 ? '' : APPEND_SEPARATOR;
    const edit = new vscode.WorkspaceEdit();
    edit.insert(uri, document.lineAt(Math.max(0, document.lineCount - 1)).range.end, `${lead}${separator}${dbml}`);
    if (!(await vscode.workspace.applyEdit(edit))) {
      void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.INSERT_REJECTED);
      return false;
    }
    return true;
  }

  private async openInDiagram(uri: vscode.Uri): Promise<void> {
    await vscode.commands.executeCommand(COMMAND_ID.OPEN_WITH, uri, DIAGRAM_EDITOR_VIEW_TYPE);
  }

  // --- Exportar -------------------------------------------------------------------------------

  async exportSchema(formats?: readonly ExportFormat[]): Promise<void> {
    const active = this.store.active;
    if (!active) {
      void vscode.window.showInformationMessage(NATIVE_FLOW_TEXT.EXPORT_NO_ACTIVE);
      return;
    }
    const info = await this.pickExportFormat(formats);
    if (!info) return;
    const dialect = info.id === EXPORT_FORMAT.SQL ? await this.pickSqlDialect(NATIVE_FLOW_TEXT.EXPORT_DIALECT_PLACEHOLDER) : undefined;
    if (info.id === EXPORT_FORMAT.SQL && !dialect) return;

    const documentUri = vscode.Uri.parse(active.documentId);
    const content = dialect ? await this.pickSqlContent(documentUri) : SQL_CONTENT.STRUCTURE;
    if (!content) return;
    const name = stripExtension(baseName(documentUri.path)) || EXPORT_DEFAULT_BASENAME;
    const suffix = dialect ? `.${dialect}` : '';
    const target = await vscode.window.showSaveDialog({
      saveLabel: NATIVE_FLOW_TEXT.EXPORT_SAVE_LABEL,
      defaultUri: this.siblingUri(`${name}${suffix}.${info.extension}`, documentUri),
      filters: { [info.filterName]: [info.extension] },
    });
    if (!target) return;

    const bytes = await this.exportBytes(info.id, active.editorId, documentUri, dialect, content === SQL_CONTENT.WITH_RECORDS);
    await writeAtomic(target, bytes);
    void vscode.window.showInformationMessage(NATIVE_FLOW_TEXT.exportDone(displayPath(target)));
  }

  private async exportBytes(
    format: ExportFormat,
    editorId: string,
    documentUri: vscode.Uri,
    dialect: SqlDialect | undefined,
    withRecords: boolean
  ): Promise<Uint8Array> {
    const encode = (text: string) => new TextEncoder().encode(text);
    if (isExportImageFormat(format)) {
      const reply = await this.provider.requestExport(editorId, format);
      if (!reply.data) throw new Error(NATIVE_FLOW_MESSAGE.EXPORT_EMPTY);
      return reply.encoding === EXPORT_ENCODING.BASE64 ? base64ToBytes(reply.data) : encode(reply.data);
    }
    const source = (await vscode.workspace.openTextDocument(documentUri)).getText();
    if (format === EXPORT_FORMAT.DBML) return encode(source);
    const core = await this.loadCore();
    return encode(format === EXPORT_FORMAT.SQL ? core.exportSql(source, dialect ?? SQL_DIALECT.POSTGRES, withRecords) : core.exportMermaid(source));
  }

  /** Só pergunta pelos dados de exemplo quando o esquema tem `Records`. */
  private async pickSqlContent(documentUri: vscode.Uri): Promise<SqlContent | undefined> {
    const source = (await vscode.workspace.openTextDocument(documentUri)).getText();
    if (!(await this.loadCore()).hasRecords(source)) return SQL_CONTENT.STRUCTURE;
    return this.pick<SqlContent>(
      Object.values(SQL_CONTENT).map((id) => ({ id, label: SQL_CONTENT_LABEL[id] })),
      NATIVE_FLOW_TEXT.EXPORT_RECORDS_PLACEHOLDER
    );
  }

  private async pickExportFormat(formats?: readonly ExportFormat[]): Promise<ExportFormatInfo | undefined> {
    const allowed = formats
      ? EXPORT_FORMAT_INFO.filter((info) => formats.includes(info.id))
      : EXPORT_FORMAT_INFO;
    if (allowed.length === 1) return allowed[0];
    const picked = await vscode.window.showQuickPick(
      allowed.map((info) => ({ label: info.label, description: info.description, info })),
      { placeHolder: NATIVE_FLOW_TEXT.EXPORT_FORMAT_PLACEHOLDER }
    );
    return picked?.info;
  }

  // --- Apoio ----------------------------------------------------------------------------------

  private async pick<T extends string>(items: Array<IdItem<T>>, placeHolder: string): Promise<T | undefined> {
    const picked = await vscode.window.showQuickPick(items, { placeHolder });
    return picked?.id;
  }

  private pickSqlDialect(placeHolder: string): Promise<SqlDialect | undefined> {
    return this.pick<SqlDialect>(
      SQL_DIALECTS.map((id) => ({ id, label: SQL_DIALECT_LABEL[id] })),
      placeHolder
    );
  }

  /** Pasta do documento (ou do ativo) como destino sugerido; sem pasta, só o nome. */
  private siblingUri(fileName: string, documentUri?: vscode.Uri): vscode.Uri | undefined {
    const doc = documentUri ?? (this.store.active ? vscode.Uri.parse(this.store.active.documentId) : undefined);
    if (!doc || doc.scheme === 'untitled') return undefined;
    return vscode.Uri.joinPath(doc, '..', fileName);
  }

  private loadCore(): Promise<DbmlCore> {
    this.core ??= (this.deps.loadCore ?? (() => this.loadBundledCore()))();
    this.core.catch(() => (this.core = undefined));
    return this.core;
  }

  private async loadBundledCore(): Promise<DbmlCore> {
    const wasm = vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, HOST_WASM_FILE);
    return createDbmlCore(await vscode.workspace.fs.readFile(wasm));
  }

  private logLine(line: string): void {
    this.log ??= vscode.window.createOutputChannel(OUTPUT_CHANNEL_NAME);
    this.log.appendLine(line);
  }

  /** Erro de conexão ou de núcleo: sem segredos na tela nem no log, com atalho para o log. */
  async reportFailure(error: unknown, secrets: readonly string[] = []): Promise<void> {
    const message = redactSecrets(errorText(error), secrets);
    this.logLine(message);
    if (error instanceof CliNotFoundError) {
      const text = cliMissingText(vscode.env.language);
      const choice = await vscode.window.showErrorMessage(text.MESSAGE, text.DOWNLOAD, NATIVE_FLOW_TEXT.SHOW_LOG);
      if (choice === text.DOWNLOAD) void vscode.env.openExternal(vscode.Uri.parse(CLI_DOWNLOAD_URL));
      else if (choice === NATIVE_FLOW_TEXT.SHOW_LOG) this.log?.show();
      return;
    }
    const answer = await vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.FAILED_PREFIX + message, NATIVE_FLOW_TEXT.SHOW_LOG);
    if (answer === NATIVE_FLOW_TEXT.SHOW_LOG) this.log?.show();
  }

  /** Executa um fluxo; qualquer falha inesperada vira mensagem com "Mostrar log". */
  async run(flow: () => Promise<void>): Promise<void> {
    try {
      await flow();
    } catch (error) {
      await this.reportFailure(error);
    }
  }
}

/** Banco guardável ou conexão salva vinda do argumento do comando. */
function connectionTargetFrom(arg: unknown): IntrospectRequest['dialect'] | SavedConnection | undefined {
  const saved = (arg as { savedConnection?: SavedConnection } | undefined)?.savedConnection;
  if (saved && typeof saved.id === 'string') return saved;
  const candidate = typeof arg === 'string' ? arg : (arg as { connection?: { dialect?: unknown } } | undefined)?.connection?.dialect;
  return SAVEABLE_DIALECTS.find((dialect) => dialect === candidate);
}

const EXPORT_IMAGE_FORMATS: readonly ExportFormat[] = [EXPORT_FORMAT.PNG, EXPORT_FORMAT.JPEG, EXPORT_FORMAT.SVG];
const EXPORT_DBML_FORMATS: readonly ExportFormat[] = [EXPORT_FORMAT.DBML];
const EXPORT_CODE_FORMATS: readonly ExportFormat[] = [EXPORT_FORMAT.SQL, EXPORT_FORMAT.MERMAID];

/**
 * Importar SQL, conectar ao banco, conexões salvas e exportar pela UI nativa: QuickPick, InputBox,
 * `showOpenDialog` e `showSaveDialog`, sem diálogos dentro do webview. Senhas só no `SecretStorage`.
 */
export function registerNativeFlows(
  context: vscode.ExtensionContext,
  store: DiagramEditorStore,
  provider: NativeFlowsProvider,
  deps: NativeFlowsDeps = {}
): void {
  const flows = new NativeFlows(context, store, provider, deps);
  context.subscriptions.push(
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.IMPORT_SQL, () => flows.run(() => flows.importSql())),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.CONNECT_DATABASE, (arg?: unknown) =>
      flows.run(() => flows.connectDatabase(connectionTargetFrom(arg)))
    ),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.COMPARE_DATABASE, (arg?: unknown) =>
      flows.run(() => flows.compareDatabase(connectionTargetFrom(arg)))
    ),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.CONNECT_TO_SAVED, () =>
      flows.run(() => flows.connectToSaved())
    ),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.NEW_CONNECTION, () =>
      flows.run(() => flows.newConnection())
    ),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.EDIT_CONNECTION, (arg?: unknown) =>
      flows.run(() => flows.editConnection(arg))
    ),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.SAVE_CURRENT_CONNECTION, () =>
      flows.run(() => flows.saveCurrentConnection())
    ),
    vscode.commands.registerCommand(SAVED_CONNECTION_COMMAND.REIMPORT_FROM_ORIGIN, () =>
      flows.run(() => flows.reimportFromOrigin())
    ),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.GENERATE_MIGRATION, () => flows.run(() => flows.generateMigration())),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.EXPORT, () => flows.run(() => flows.exportSchema())),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.EXPORT_IMAGE, () => flows.run(() => flows.exportSchema(EXPORT_IMAGE_FORMATS))),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.EXPORT_DBML, () => flows.run(() => flows.exportSchema(EXPORT_DBML_FORMATS))),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.EXPORT_CODE, () => flows.run(() => flows.exportSchema(EXPORT_CODE_FORMATS)))
  );
}
