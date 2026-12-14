import * as vscode from 'vscode';
import { EXPORT_ENCODING, isExportImageFormat, type ExportImageFormat } from '../shared/protocol.js';
import { base64ToBytes } from './base64.js';
import type { CliHost } from './cliHost.js';
import { getTrustedCliPath } from './cliPath.js';
import { parseConnectionString, redactSecrets, sqliteRequest } from './connectionString.js';
import {
  APPEND_SEPARATOR,
  CHANGE_ICON,
  COMPARE_CHOICE,
  CONNECT_CHOICE,
  CONNECTION_SECRET_KEY_PREFIX,
  CONNECTION_STRING_EXAMPLE,
  COMMAND_ID,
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
  REMEMBER_CHOICE,
  RESULT_TARGET,
  SAVEABLE_DIALECTS,
  type ResultTarget,
  SQL_CONTENT,
  SQL_CONTENT_LABEL,
  SQL_DIALECT,
  SQL_DIALECT_LABEL,
  SQL_DIALECTS,
  SQLITE_FILE_FILTER,
  type SqlContent,
  type SqlDialect,
  TEMP_FILE_INFIX,
  WEBVIEW_DIST_DIR,
} from './constants.js';
import { createDbmlCore, type DbmlCore, type MigrationRequest } from './dbmlCore.js';
import type { DiagramEditorStore } from './diagramStore.js';
import { driftItems, mergeChanges, type DriftItem } from './driftItems.js';
import type { ExportDataReply } from './exportRequests.js';
import type { IntrospectRequest, IntrospectResult } from './introspect.js';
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
}

interface IdItem<T extends string> extends vscode.QuickPickItem {
  id: T;
}

/** Pedido de introspecção com a string que o originou (para guardar e para mascarar nos erros). */
interface ConnectionChoice {
  request: IntrospectRequest;
  /** `undefined` para SQLite (arquivo, sem segredo). */
  connectionString?: string;
  /** Digitada agora (e não lida do armazenamento seguro): vale oferecer para guardar. */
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
  // O fim comum começa depois de uma quebra de linha.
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

class NativeFlows {
  private log: vscode.OutputChannel | undefined;
  private core: Promise<DbmlCore> | undefined;
  private readonly verifiedClis = new Set<string>();

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly store: DiagramEditorStore,
    private readonly provider: NativeFlowsProvider,
    private readonly deps: NativeFlowsDeps
  ) {}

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

    const result = (await this.loadCore()).importSql(sql, dialect);
    if (result.warnings.length > 0) {
      for (const w of result.warnings) this.logLine(`SQL ${w.line}:${w.column}: ${w.message}`);
      void vscode.window.showWarningMessage(NATIVE_FLOW_TEXT.importWarnings(result.warnings.length));
    }
    if (!result.dbml.trim()) {
      void vscode.window.showInformationMessage(NATIVE_FLOW_TEXT.IMPORT_NO_TABLES);
      return;
    }
    await this.deliver(result.dbml);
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

  // --- Conectar ao banco ----------------------------------------------------------------------

  /** `preset`: banco escolhido na view Connections; usa a conexão guardada dele sem perguntar de novo. */
  async connectDatabase(preset?: IntrospectRequest['dialect']): Promise<void> {
    const read = await this.readDatabase(preset, false);
    if (read) await this.deliver(read.result.dbml);
  }

  /** Escolhe a conexão e lê o catálogo; `undefined` se o usuário desistiu ou a leitura falhou (já avisada). */
  private async readDatabase(
    preset: IntrospectRequest['dialect'] | undefined,
    constraintNames: boolean
  ): Promise<{ request: IntrospectRequest; result: IntrospectResult } | undefined> {
    const cli = this.deps.cli;
    if (!cli || cli.unavailableReason) {
      void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.UNAVAILABLE_PREFIX + (cli?.unavailableReason ?? ''));
      return undefined;
    }
    if (!vscode.workspace.isTrusted) {
      const answer = await vscode.window.showWarningMessage(NATIVE_FLOW_TEXT.UNTRUSTED, NATIVE_FLOW_TEXT.MANAGE_TRUST);
      if (answer === NATIVE_FLOW_TEXT.MANAGE_TRUST) await vscode.commands.executeCommand(NATIVE_FLOW_BUILTIN.MANAGE_TRUST);
      return undefined;
    }
    const dialect =
      preset ??
      (await this.pick<IntrospectRequest['dialect']>(
        DB_DIALECTS.map((id) => ({ id, label: SQL_DIALECT_LABEL[id] })),
        NATIVE_FLOW_TEXT.CONNECT_DIALECT_PLACEHOLDER
      ));
    if (!dialect) return undefined;
    const choice = await this.chooseConnection(dialect, preset !== undefined);
    if (!choice) return undefined;

    const secrets = [choice.connectionString ?? '', choice.request.password];
    const request = constraintNames ? { ...choice.request, constraint_names: true } : choice.request;
    let result: IntrospectResult;
    try {
      const cliPath = await this.cliPath();
      result = await vscode.window.withProgress(
        { location: vscode.ProgressLocation.Notification, title: NATIVE_FLOW_TEXT.CONNECT_PROGRESS, cancellable: false },
        () => cli.introspect(cliPath, request)
      );
    } catch (error) {
      const oldCli = constraintNames && errorText(error).includes(CONSTRAINT_NAMES_FLAG);
      await this.reportFailure(oldCli ? new Error(NATIVE_FLOW_TEXT.COMPARE_OLD_CLI) : error, secrets);
      return undefined;
    }
    if (choice.fresh && choice.connectionString) await this.offerToRemember(dialect, choice.connectionString);
    if (result.warnings.length > 0) {
      for (const warning of result.warnings) this.logLine(redactSecrets(warning, secrets));
      void vscode.window.showWarningMessage(NATIVE_FLOW_TEXT.connectWarnings(result.warnings.length));
    }
    return { request, result };
  }

  // --- Comparar com o banco e migrar ------------------------------------------------------------

  async compareDatabase(preset?: IntrospectRequest['dialect']): Promise<void> {
    const uri = this.activeUri(NATIVE_FLOW_TEXT.COMPARE_NO_ACTIVE);
    if (!uri) return;
    const read = await this.readDatabase(preset, true);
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
    // Relido agora: o texto pode ter mudado enquanto a lista estava aberta.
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
      // Comentado: executar o documento inteiro não pode desfazer o que acabou de aplicar.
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

  /** Guardada (se o usuário quiser reaproveitar), nova digitada ou, no SQLite, um arquivo. */
  private async chooseConnection(dialect: IntrospectRequest['dialect'], preferSaved = false): Promise<ConnectionChoice | undefined> {
    if (dialect === SQL_DIALECT.SQLITE) {
      const picked = await vscode.window.showOpenDialog({
        canSelectMany: false,
        openLabel: NATIVE_FLOW_TEXT.CONNECT_SQLITE_OPEN_LABEL,
        filters: { [SQLITE_FILE_FILTER.NAME]: [...SQLITE_FILE_FILTER.EXTENSIONS] },
      });
      const file = picked?.[0];
      return file ? { request: sqliteRequest(file.fsPath), fresh: false } : undefined;
    }

    const saved = await this.context.secrets.get(CONNECTION_SECRET_KEY_PREFIX + dialect);
    if (saved) {
      const use = preferSaved ? CONNECT_CHOICE.SAVED : await this.askUseSaved();
      if (!use) return undefined;
      if (use === CONNECT_CHOICE.SAVED) {
        try {
          return { request: parseConnectionString(dialect, saved), connectionString: saved, fresh: false };
        } catch {
          // valor guardado inválido: segue para pedir um novo
        }
      }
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

  private askUseSaved(): Promise<(typeof CONNECT_CHOICE)[keyof typeof CONNECT_CHOICE] | undefined> {
    return this.pick(
      [
        { id: CONNECT_CHOICE.SAVED, label: NATIVE_FLOW_TEXT.CONNECT_USE_SAVED, detail: NATIVE_FLOW_TEXT.CONNECT_USE_SAVED_DETAIL },
        { id: CONNECT_CHOICE.NEW, label: NATIVE_FLOW_TEXT.CONNECT_NEW },
      ],
      NATIVE_FLOW_TEXT.CONNECT_SAVED_PLACEHOLDER
    );
  }

  private async offerToRemember(dialect: IntrospectRequest['dialect'], connectionString: string): Promise<void> {
    const remember = await this.pick(
      [
        { id: REMEMBER_CHOICE.YES, label: NATIVE_FLOW_TEXT.CONNECT_REMEMBER_YES },
        { id: REMEMBER_CHOICE.NO, label: NATIVE_FLOW_TEXT.CONNECT_REMEMBER_NO },
      ],
      NATIVE_FLOW_TEXT.CONNECT_REMEMBER_PLACEHOLDER
    );
    if (remember === REMEMBER_CHOICE.YES) await this.context.secrets.store(CONNECTION_SECRET_KEY_PREFIX + dialect, connectionString);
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
  private async deliver(dbml: string): Promise<void> {
    const items: Array<IdItem<ResultTarget>> = [
      { id: RESULT_TARGET.NEW_DOCUMENT, label: NATIVE_FLOW_TEXT.RESULT_NEW, detail: NATIVE_FLOW_TEXT.RESULT_NEW_DETAIL },
      { id: RESULT_TARGET.SAVE_FILE, label: NATIVE_FLOW_TEXT.RESULT_SAVE, detail: NATIVE_FLOW_TEXT.RESULT_SAVE_DETAIL },
    ];
    if (this.store.active) {
      items.push({ id: RESULT_TARGET.INSERT_ACTIVE, label: NATIVE_FLOW_TEXT.RESULT_INSERT, detail: NATIVE_FLOW_TEXT.RESULT_INSERT_DETAIL });
    }
    const target = await this.pick(items, NATIVE_FLOW_TEXT.RESULT_PLACEHOLDER);
    if (!target) return;
    if (target === RESULT_TARGET.NEW_DOCUMENT) {
      const doc = await vscode.workspace.openTextDocument({ language: NATIVE_FLOW_BUILTIN.DBML_LANGUAGE_ID, content: dbml });
      await this.openInDiagram(doc.uri);
    } else if (target === RESULT_TARGET.SAVE_FILE) {
      const uri = await vscode.window.showSaveDialog({
        saveLabel: NATIVE_FLOW_TEXT.SAVE_LABEL,
        defaultUri: this.siblingUri(`${EXPORT_DEFAULT_BASENAME}.${DBML_FILE_FILTER.EXTENSIONS[0]}`),
        filters: { [DBML_FILE_FILTER.NAME]: [...DBML_FILE_FILTER.EXTENSIONS] },
      });
      if (!uri) return;
      await writeAtomic(uri, new TextEncoder().encode(dbml));
      await this.openInDiagram(uri);
    } else {
      await this.insertIntoActive(dbml);
    }
  }

  private async insertIntoActive(dbml: string): Promise<void> {
    const active = this.store.active;
    if (!active) {
      void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.INSERT_NO_ACTIVE);
      return;
    }
    const uri = vscode.Uri.parse(active.documentId);
    const document = await vscode.workspace.openTextDocument(uri);
    const existing = document.getText();
    const conflicts = (await this.loadCore()).importConflicts(existing, dbml);
    if (conflicts.length > 0) {
      void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.insertConflicts(conflicts.join(', ')));
      return;
    }
    const lead = existing.length === 0 || existing.endsWith(APPEND_SEPARATOR) ? '' : APPEND_SEPARATOR;
    const separator = existing.length === 0 ? '' : APPEND_SEPARATOR;
    const edit = new vscode.WorkspaceEdit();
    edit.insert(uri, document.lineAt(Math.max(0, document.lineCount - 1)).range.end, `${lead}${separator}${dbml}`);
    if (!(await vscode.workspace.applyEdit(edit))) void vscode.window.showErrorMessage(NATIVE_FLOW_TEXT.INSERT_REJECTED);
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
    // Falha de carga não pode ficar gravada: a próxima tentativa recarrega.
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

/** Banco guardável vindo do argumento do comando: o próprio id (menu) ou o nó da view Connections (ação inline). */
function savedDialectFrom(arg: unknown): IntrospectRequest['dialect'] | undefined {
  const candidate = typeof arg === 'string' ? arg : (arg as { connection?: { dialect?: unknown } } | undefined)?.connection?.dialect;
  return SAVEABLE_DIALECTS.find((dialect) => dialect === candidate);
}

const EXPORT_IMAGE_FORMATS: readonly ExportFormat[] = [EXPORT_FORMAT.PNG, EXPORT_FORMAT.JPEG, EXPORT_FORMAT.SVG];
const EXPORT_DBML_FORMATS: readonly ExportFormat[] = [EXPORT_FORMAT.DBML];
const EXPORT_CODE_FORMATS: readonly ExportFormat[] = [EXPORT_FORMAT.SQL, EXPORT_FORMAT.MERMAID];

/**
 * Importar SQL, conectar ao banco e exportar pela UI nativa (ticket 11): QuickPick, InputBox,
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
      flows.run(() => flows.connectDatabase(savedDialectFrom(arg)))
    ),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.COMPARE_DATABASE, (arg?: unknown) =>
      flows.run(() => flows.compareDatabase(savedDialectFrom(arg)))
    ),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.GENERATE_MIGRATION, () => flows.run(() => flows.generateMigration())),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.EXPORT, () => flows.run(() => flows.exportSchema())),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.EXPORT_IMAGE, () => flows.run(() => flows.exportSchema(EXPORT_IMAGE_FORMATS))),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.EXPORT_DBML, () => flows.run(() => flows.exportSchema(EXPORT_DBML_FORMATS))),
    vscode.commands.registerCommand(NATIVE_FLOW_COMMAND.EXPORT_CODE, () => flows.run(() => flows.exportSchema(EXPORT_CODE_FORMATS)))
  );
}
