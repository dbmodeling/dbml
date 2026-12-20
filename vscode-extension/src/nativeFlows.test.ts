import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { EXPORT_ENCODING, EXPORT_IMAGE_FORMAT } from '../shared/protocol.js';
import type { SavedConnection } from '../shared/saved-types.js';
import type { CliHost } from './cliHost.js';
import {
  COMMAND_ID,
  COMPARE_CHOICE,
  CONNECTION_SECRET_KEY_PREFIX,
  CLI_DOWNLOAD_URL,
  CLI_MISSING_TEXT_EN,
  CLI_MISSING_TEXT_PT,
  CONSTRAINT_NAMES_FLAG,
  DIAGRAM_EDITOR_VIEW_TYPE,
  EXPORT_FORMAT,
  IMPORT_SOURCE,
  NATIVE_FLOW_BUILTIN,
  NATIVE_FLOW_COMMAND,
  NATIVE_FLOW_TEXT,
  REDACTED,
  RESULT_TARGET,
  SAVED_CONNECTION_COMMAND,
  SAVED_CONN_TEXT_EN,
  SAVED_PICK_CHOICE,
  SQL_CONTENT,
  SQL_DIALECT,
} from './constants.js';
import { createDbmlCore, type DbmlCore } from './dbmlCore.js';
import { DiagramEditorStore } from './diagramStore.js';
import { CliNotFoundError } from './cliNotFound.js';
import { buildArgs, type IntrospectRequest, type IntrospectResult } from './introspect.js';
import { registerNativeFlows, type NativeFlowsProvider } from './nativeFlows.js';
import { SavedConnectionsService, targetBindHash } from './savedConnections.js';
import { fakeContext } from './test/harness.js';
import { env, mockState, resetMock, Position, ProgressLocation, Uri } from './test/vscode-mock.js';

const WASM_PATH = fileURLToPath(new URL('../../packages/canvas-web/src/wasm/dbml_wasm_bg.wasm', import.meta.url));
const HAS_WASM = existsSync(WASM_PATH);
const realCore = (): Promise<DbmlCore> => Promise.resolve(createDbmlCore(readFileSync(WASM_PATH)));

const PASSWORD = 's3cr3t-p4ss';
const POSTGRES_URL = `postgres://app:${PASSWORD}@db.example.com:5433/shop`;
const SCHEMA_URI = Uri.file('/ws/shop.dbml');
const SCHEMA_TEXT = 'Table users {\n  id int [pk]\n}\n';
const IMPORTED_DBML = 'Table orders {\n  id int [pk]\n}\n';

const decode = (bytes: Uint8Array | undefined): string => new TextDecoder().decode(bytes);
const written = (uri: Uri): Uint8Array | undefined => mockState.files.get(uri.toString());

/** Responde as QuickPicks em ordem: cada resposta é o `id` do item (ou `undefined` para cancelar). */
function answerPicks(...ids: Array<string | undefined>): void {
  const queue = [...ids];
  mockState.quickPickChoose = (items) => {
    const wanted = queue.shift();
    return wanted === undefined ? undefined : items.find((i) => i.id === wanted || i.info?.id === wanted);
  };
}

/** Comparação com o banco sem diferenças, para os testes dos outros fluxos. */
const NO_DRIFT: Pick<DbmlCore, 'migration' | 'drift' | 'bringToModel'> = {
  migration: () => ({ up: '', down: '', warnings: [], down_warnings: [] }),
  drift: () => ({ tables: [], enums: [], refs: [] }),
  bringToModel: (model) => model,
};

interface Setup {
  store: DiagramEditorStore;
  secrets: Map<string, string>;
  globalState: Map<string, unknown>;
  requestExport: ReturnType<typeof vi.fn>;
  introspect: ReturnType<typeof vi.fn>;
  core: DbmlCore;
  secretStores: Array<[string, string]>;
  savedService: SavedConnectionsService;
}

function setup(opts: { cli?: Partial<CliHost> | null; core?: DbmlCore | 'real' } = {}): Setup {
  const { context, globalState } = fakeContext();
  const secrets = new Map<string, string>();
  const secretStores: Array<[string, string]> = [];
  Object.assign(context, {
    secrets: {
      get: async (k: string) => secrets.get(k),
      store: async (k: string, v: string) => void (secretStores.push([k, v]), secrets.set(k, v)),
      delete: async (k: string) => void secrets.delete(k),
    },
  });
  const store = new DiagramEditorStore();
  const requestExport = vi.fn<NativeFlowsProvider['requestExport']>();
  const introspect = vi.fn(
    async (_path: string, _req: IntrospectRequest): Promise<IntrospectResult> => ({ dbml: IMPORTED_DBML, warnings: [], tables: 1 })
  );
  const stubSavedApi = {
    parse_saved_connections: (json: string) => JSON.parse(json),
    apply_saved_op: () => {
      throw new Error('use real core for saved op tests');
    },
    suggest_connection_name: () => 'conn',
    search_saved_connections: () => [],
    sorted_saved_connections_view: () => ({ groups: [], ungrouped: [] }),
    find_duplicate_connection: () => null,
    has_connection_name_clash: () => false,
    migrate_legacy_connection: () => {
      throw new Error('use real core for migration tests');
    },
  };
  const core: DbmlCore =
    opts.core && opts.core !== 'real'
      ? opts.core
      : {
          ...stubSavedApi,
          importSql: (sql, dialect, existing) => ({
            dbml: `// ${dialect}${existing === undefined ? '' : ' +doc'}\n${sql}`,
            warnings: [],
          }),
          exportSql: (source, dialect, withRecords) => `-- ${dialect}${withRecords ? ' + records' : ''}\n${source}`,
          hasRecords: (source) => source.includes('records '),
          exportMermaid: () => 'erDiagram\n',
          importConflicts: () => [],
          ...NO_DRIFT,
        };
  const loadCore = opts.core === 'real' ? realCore : async () => core;
  const savedService = new SavedConnectionsService(context.globalState, context.secrets, loadCore);
  registerNativeFlows(
    context,
    store,
    { requestExport },
    {
      cli: opts.cli === null ? undefined : ({ introspect, ...opts.cli } as CliHost),
      loadCore,
      resolveCliPath: async () => 'dbml',
      savedService,
    }
  );
  return { store, secrets, globalState, requestExport, introspect, core, secretStores, savedService };
}

const run = (command: string) => mockState.commandHandlers.get(command)!();

function openActive(s: Setup, text = SCHEMA_TEXT): string {
  const editorId = s.store.register(SCHEMA_URI.toString());
  s.store.setActive(editorId);
  mockState.textDocuments.set(SCHEMA_URI.toString(), {
    uri: SCHEMA_URI,
    getText: () => text,
    positionAt: (offset: number) => {
      const lines = text.slice(0, offset).split('\n');
      return new Position(lines.length - 1, lines.at(-1)!.length);
    },
    lineCount: text.split('\n').length,
    lineAt: (n: number) => ({ range: { end: { line: n, character: text.split('\n')[n]?.length ?? 0 } } }),
  });
  return editorId;
}

beforeEach(() => resetMock());

describe('registro', () => {
  it('registra os três comandos nativos', () => {
    setup();
    for (const id of Object.values(NATIVE_FLOW_COMMAND)) expect(mockState.commandHandlers.has(id), id).toBe(true);
  });
});

describe('dbmodeling.importSql', () => {
  it('área de transferência -> dialeto -> novo esquema: abre o DBML convertido no diagrama', async () => {
    setup();
    mockState.clipboardText = 'CREATE TABLE a (id int);';
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.MYSQL, RESULT_TARGET.NEW_DOCUMENT);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(mockState.openedDocuments).toHaveLength(1);
    expect(mockState.openedDocuments[0].language).toBe(NATIVE_FLOW_BUILTIN.DBML_LANGUAGE_ID);
    expect(mockState.openedDocuments[0].content).toContain('// mysql');
    expect(mockState.executed).toContainEqual({
      command: COMMAND_ID.OPEN_WITH,
      args: [mockState.openedDocuments[0].uri, DIAGRAM_EDITOR_VIEW_TYPE],
    });
  });

  it('arquivo .sql: lê pelo diálogo nativo e converte', async () => {
    setup();
    const sqlFile = Uri.file('/ws/dump.sql');
    mockState.files.set(sqlFile.toString(), new TextEncoder().encode('CREATE TABLE b (id int);'));
    mockState.openDialogResult = [sqlFile];
    answerPicks(IMPORT_SOURCE.FILE, SQL_DIALECT.POSTGRES, RESULT_TARGET.NEW_DOCUMENT);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(mockState.openDialogCalls).toHaveLength(1);
    expect(mockState.openedDocuments[0].content).toContain('CREATE TABLE b');
  });

  it('salvar em arquivo: grava o DBML no destino do showSaveDialog e abre no diagrama', async () => {
    setup();
    mockState.clipboardText = 'CREATE TABLE a (id int);';
    const target = Uri.file('/ws/out.dbml');
    mockState.saveDialogResult = target;
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.SQLITE, RESULT_TARGET.SAVE_FILE);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(decode(written(target))).toContain('// sqlite');
    expect([...mockState.files.keys()].some((k) => k.includes('.tmp-'))).toBe(false);
    expect(mockState.executed.at(-1)).toEqual({ command: COMMAND_ID.OPEN_WITH, args: [target, DIAGRAM_EDITOR_VIEW_TYPE] });
  });

  it('inserir no esquema ativo: anexa ao fim, por WorkspaceEdit, sem sobrepor', async () => {
    const s = setup();
    openActive(s);
    mockState.clipboardText = 'CREATE TABLE a (id int);';
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.POSTGRES, RESULT_TARGET.INSERT_ACTIVE);
    let inserted: { text: string; line: number } | undefined;
    mockState.afterApplyEdit = (edit) => void (inserted = { text: edit.insertions[0].text, line: edit.insertions[0].position.line });
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(inserted?.text.startsWith('\n')).toBe(true);
    expect(inserted?.text).toContain('// postgres');
    expect(inserted?.line).toBe(3);
  });

  it('inserir no esquema ativo: o documento ativo vai ao importador, para a FK virar Ref (#263)', async () => {
    const s = setup();
    openActive(s);
    mockState.clipboardText = 'CREATE TABLE a (id int);';
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.POSTGRES, RESULT_TARGET.INSERT_ACTIVE);
    let inserted = '';
    mockState.afterApplyEdit = (edit) => void (inserted = edit.insertions[0].text);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(inserted).toContain('// postgres +doc');
  });

  it('novo esquema e arquivo: o importador não recebe o documento ativo', async () => {
    const s = setup();
    openActive(s);
    mockState.clipboardText = 'CREATE TABLE a (id int);';
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.POSTGRES, RESULT_TARGET.NEW_DOCUMENT);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(mockState.openedDocuments[0].content).not.toContain('+doc');
  });

  it('só oferece "inserir" quando há diagrama ativo', async () => {
    setup();
    mockState.clipboardText = 'CREATE TABLE a (id int);';
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.POSTGRES, undefined);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);
    const resultItems = mockState.quickPickCalls[2].items.map((i: { id: string }) => i.id);
    expect(resultItems).toEqual([RESULT_TARGET.NEW_DOCUMENT, RESULT_TARGET.SAVE_FILE]);
  });

  it('conflito de nomes: nada é inserido e o motivo aparece', async () => {
    const s = setup({ core: { ...setup().core, importSql: () => ({ dbml: IMPORTED_DBML, warnings: [] }), importConflicts: () => ['users'] } });
    openActive(s);
    mockState.clipboardText = 'x';
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.POSTGRES, RESULT_TARGET.INSERT_ACTIVE);
    const apply = vi.fn();
    mockState.afterApplyEdit = apply;
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(apply).not.toHaveBeenCalled();
    expect(mockState.messages.errors).toEqual([NATIVE_FLOW_TEXT.insertConflicts('users')]);
  });

  it('avisos do conversor vão para o log, não para a tela', async () => {
    const base = setup().core;
    setup({
      core: {
        ...base,
        importSql: () => ({ dbml: IMPORTED_DBML, warnings: [{ line: 2, column: 5, message: 'unsupported' }] }),
        exportSql: () => '',
        hasRecords: () => false,
        exportMermaid: () => '',
        importConflicts: () => [],
        ...NO_DRIFT,
      },
    });
    mockState.clipboardText = 'x';
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.POSTGRES, RESULT_TARGET.NEW_DOCUMENT);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(mockState.outputChannels[0].lines).toEqual(['SQL 2:5: unsupported']);
    expect(mockState.messages.warnings[0].message).toBe(NATIVE_FLOW_TEXT.importWarnings(1));
  });

  it('cancelar em qualquer passo não cria nada', async () => {
    setup();
    mockState.clipboardText = 'CREATE TABLE a (id int);';
    for (const picks of [[undefined], [IMPORT_SOURCE.CLIPBOARD, undefined], [IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.MYSQL, undefined]]) {
      answerPicks(...picks);
      await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);
    }
    mockState.openDialogResult = undefined;
    answerPicks(IMPORT_SOURCE.FILE);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);

    expect(mockState.openedDocuments).toEqual([]);
    expect(mockState.files.size).toBe(0);
    expect(mockState.executed).toEqual([]);
  });

  it('SQL vazio na área de transferência avisa e para', async () => {
    setup();
    mockState.clipboardText = '   ';
    answerPicks(IMPORT_SOURCE.CLIPBOARD);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);
    expect(mockState.messages.infos).toEqual([NATIVE_FLOW_TEXT.IMPORT_EMPTY]);
    expect(mockState.quickPickCalls).toHaveLength(1);
  });

  it.skipIf(!HAS_WASM)('com o núcleo real: DDL do PostgreSQL vira DBML', async () => {
    setup({ core: 'real' });
    mockState.clipboardText = 'CREATE TABLE accounts (id integer primary key, email text);';
    answerPicks(IMPORT_SOURCE.CLIPBOARD, SQL_DIALECT.POSTGRES, RESULT_TARGET.NEW_DOCUMENT);
    await run(NATIVE_FLOW_COMMAND.IMPORT_SQL);
    expect(mockState.openedDocuments[0].content).toMatch(/Table accounts \{/);
  });
});

describe('dbmodeling.connectDatabase', () => {
  const connect = (...extra: Array<string | undefined>) => {
    mockState.inputBoxAnswers.push(POSTGRES_URL);
    answerPicks(SQL_DIALECT.POSTGRES, ...extra);
    return run(NATIVE_FLOW_COMMAND.CONNECT_DATABASE);
  };

  it('pede a string de conexão com campo de senha e converte no pedido da CLI', async () => {
    const s = setup();
    await connect(RESULT_TARGET.NEW_DOCUMENT);

    expect(mockState.inputBoxCalls[0]).toMatchObject({ password: true, ignoreFocusOut: true });
    expect(s.introspect).toHaveBeenCalledWith('dbml', {
      dialect: 'postgres',
      host: 'db.example.com',
      port: 5433,
      database: 'shop',
      user: 'app',
      password: PASSWORD,
      path: '',
      trust_server_certificate: false,
      schemas: [],
    });
    expect(mockState.openedDocuments[0].content).toBe(IMPORTED_DBML);
    // Conectar não salva automaticamente sem o usuário pedir.
    expect(s.secretStores).toEqual([]);
  });

  it('validateInput rejeita texto que não é a URL do banco, sem repeti-lo', async () => {
    setup();
    await connect(undefined);
    const { validateInput } = mockState.inputBoxCalls[0];
    expect(validateInput('mysql://u:p@h/db')).toBe(NATIVE_FLOW_TEXT.CONNECT_INVALID);
    expect(validateInput('lixo')).toBe(NATIVE_FLOW_TEXT.CONNECT_INVALID);
    expect(validateInput(POSTGRES_URL)).toBeUndefined();
  });

  it.skipIf(!HAS_WASM)('pós-conexão oferece "Salvar conexão?" e salva metadados no globalState + {pw, bind} no SecretStorage', async () => {
    const s = setup({ core: 'real' });
    mockState.inputBoxAnswers.push(POSTGRES_URL);
    answerPicks(
      SQL_DIALECT.POSTGRES,
      RESULT_TARGET.NEW_DOCUMENT,
      SAVED_PICK_CHOICE.UNGROUPED,
      SAVED_PICK_CHOICE.SAVE_PASSWORD_YES
    );
    mockState.infoAnswers.push(SAVED_CONN_TEXT_EN.toastSaveAction);
    mockState.inputBoxAnswers.push('Prod DB');

    await run(NATIVE_FLOW_COMMAND.CONNECT_DATABASE);

    const savedList = await s.savedService.listConnections();
    expect(savedList).toHaveLength(1);
    expect(savedList[0].name).toBe('Prod DB');
    expect(savedList[0].password_saved).toBe(true);
    // Senha nunca vai para globalState
    expect(JSON.stringify([...s.globalState.entries()])).not.toContain(PASSWORD);
    // SecretStorage guarda { pw, bind }
    const rawSecret = s.secrets.get(`${CONNECTION_SECRET_KEY_PREFIX}${savedList[0].id}`)!;
    const parsedSecret = JSON.parse(rawSecret);
    expect(parsedSecret.pw).toBe(PASSWORD);
    expect(parsedSecret.bind).toBe(await targetBindHash(savedList[0]));
  });

  it.skipIf(!HAS_WASM)('conexão salva é reaproveitada sem pedir a string de novo', async () => {
    const s = setup({ core: 'real' });
    const conn: SavedConnection = {
      id: 'c1',
      name: 'Prod',
      group: null,
      dialect: 'postgres',
      host: 'db.example.com',
      port: 5433,
      database: 'shop',
      user: 'app',
      path: '',
      schemas: [],
      tls: 'auto',
      trust_server_certificate: false,
      password_saved: true,
      rev: 0,
    };
    await s.savedService.addConnection(conn, PASSWORD);
    s.secretStores.length = 0;

    answerPicks(SQL_DIALECT.POSTGRES, 'c1', RESULT_TARGET.NEW_DOCUMENT);
    await run(NATIVE_FLOW_COMMAND.CONNECT_DATABASE);

    expect(mockState.inputBoxCalls).toEqual([]);
    expect(s.introspect.mock.calls[0][1]).toMatchObject({ user: 'app', password: PASSWORD });
    expect(s.secretStores).toEqual([]);
  });

  it.skipIf(!HAS_WASM)('com o nó da árvore: pula os QuickPicks de banco/conexão e usa os dados salvos', async () => {
    const s = setup({ core: 'real' });
    await s.savedService.addConnection(
      {
        id: 'c1',
        name: 'Prod',
        group: null,
        dialect: 'postgres',
        host: 'db.example.com',
        port: 5433,
        database: 'shop',
        user: 'app',
        path: '',
        schemas: [],
        tls: 'auto',
        trust_server_certificate: false,
        password_saved: true,
        rev: 0,
      },
      PASSWORD
    );
    const saved = (await s.savedService.getConnection('c1'))!;
    answerPicks(RESULT_TARGET.NEW_DOCUMENT);
    await mockState.commandHandlers.get(NATIVE_FLOW_COMMAND.CONNECT_DATABASE)!({ savedConnection: saved });

    expect(mockState.inputBoxCalls).toEqual([]);
    expect(s.introspect).toHaveBeenCalledTimes(1);
    expect(mockState.quickPickCalls).toHaveLength(1);
  });

  it('argumento que não é um banco guardável é ignorado (comando da palette)', async () => {
    setup();
    answerPicks(undefined);
    await mockState.commandHandlers.get(NATIVE_FLOW_COMMAND.CONNECT_DATABASE)!('lixo');
    expect(mockState.quickPickCalls).toHaveLength(1);
    expect(mockState.quickPickCalls[0].items.map((i: { id: string }) => i.id)).toContain(SQL_DIALECT.POSTGRES);
  });

  it('roda dentro de uma notificação de progresso', async () => {
    setup();
    await connect(RESULT_TARGET.NEW_DOCUMENT);
    expect(mockState.progressCalls).toHaveLength(1);
    expect(mockState.progressCalls[0].location).toBe(ProgressLocation.Notification);
  });

  it('erro da CLI: mostra com "Mostrar log" e a senha nunca aparece na tela nem no log', async () => {
    const s = setup();
    s.introspect.mockRejectedValue(new Error(`password authentication failed (${PASSWORD}) for ${POSTGRES_URL}`));
    mockState.errorAnswers.push(NATIVE_FLOW_TEXT.SHOW_LOG);
    await connect();

    expect(mockState.messages.errors).toHaveLength(1);
    expect(mockState.errorItems[0]).toEqual([NATIVE_FLOW_TEXT.SHOW_LOG]);
    expect(mockState.outputChannels[0].shown).toBe(1);
    const everything = JSON.stringify([mockState.messages, mockState.outputChannels, mockState.errorItems]);
    expect(everything).not.toContain(PASSWORD);
    expect(mockState.messages.errors[0]).toContain(REDACTED);
    expect(s.secretStores).toEqual([]);
    expect(mockState.openedDocuments).toEqual([]);
  });

  it('CLI ausente: explica que falta a CLI e o botão abre a release mais recente', async () => {
    const s = setup();
    s.introspect.mockRejectedValue(new CliNotFoundError('dbml'));
    mockState.errorAnswers.push(CLI_MISSING_TEXT_EN.DOWNLOAD);
    await connect();

    expect(mockState.messages.errors).toEqual([CLI_MISSING_TEXT_EN.MESSAGE]);
    expect(mockState.errorItems[0]).toEqual([CLI_MISSING_TEXT_EN.DOWNLOAD, NATIVE_FLOW_TEXT.SHOW_LOG]);
    expect(mockState.externalUrls).toEqual([CLI_DOWNLOAD_URL]);
  });

  it('CLI ausente em pt-BR usa o texto em português e sem clique não abre nada', async () => {
    const s = setup();
    env.language = 'pt-br';
    s.introspect.mockRejectedValue(new CliNotFoundError('dbml'));
    await connect();
    env.language = 'en';

    expect(mockState.messages.errors).toEqual([CLI_MISSING_TEXT_PT.MESSAGE]);
    expect(mockState.errorItems[0][0]).toBe(CLI_MISSING_TEXT_PT.DOWNLOAD);
    expect(mockState.externalUrls).toEqual([]);
  });

  it('avisos da leitura vão para o log sem segredos', async () => {
    const s = setup();
    s.introspect.mockResolvedValue({ dbml: IMPORTED_DBML, warnings: [`warning: ${PASSWORD} leaked?`], tables: 1 });
    await connect(undefined);
    expect(JSON.stringify(mockState.outputChannels)).not.toContain(PASSWORD);
    expect(mockState.messages.warnings[0].message).toBe(NATIVE_FLOW_TEXT.connectWarnings(1));
  });

  it('workspace não confiável: explica e oferece "Gerenciar confiança"', async () => {
    const s = setup();
    mockState.isTrusted = false;
    mockState.warningAnswers.push(NATIVE_FLOW_TEXT.MANAGE_TRUST);
    await run(NATIVE_FLOW_COMMAND.CONNECT_DATABASE);

    expect(mockState.messages.warnings[0]).toEqual({ message: NATIVE_FLOW_TEXT.UNTRUSTED, items: [NATIVE_FLOW_TEXT.MANAGE_TRUST] });
    await new Promise((r) => setTimeout(r, 0));
    expect(mockState.executed).toEqual([{ command: NATIVE_FLOW_BUILTIN.MANAGE_TRUST, args: [] }]);
    expect(s.introspect).not.toHaveBeenCalled();
    expect(mockState.quickPickCalls).toEqual([]);
  });

  it('sem CLI no host (web/virtual): mensagem clara, nenhuma etapa', async () => {
    setup({ cli: { unavailableReason: 'não há child_process aqui' } });
    await run(NATIVE_FLOW_COMMAND.CONNECT_DATABASE);
    expect(mockState.messages.errors).toEqual([`${NATIVE_FLOW_TEXT.UNAVAILABLE_PREFIX}não há child_process aqui`]);
    expect(mockState.quickPickCalls).toEqual([]);
  });

  it('SQLite: escolhe o arquivo pelo diálogo nativo, sem senha nem armazenamento', async () => {
    const s = setup();
    mockState.openDialogResult = [Uri.file('/data/app.db')];
    answerPicks(SQL_DIALECT.SQLITE, RESULT_TARGET.NEW_DOCUMENT);
    await run(NATIVE_FLOW_COMMAND.CONNECT_DATABASE);

    expect(mockState.inputBoxCalls).toEqual([]);
    expect(s.introspect.mock.calls[0][1]).toMatchObject({ dialect: 'sqlite', path: '/data/app.db', password: '' });
    expect(s.secretStores).toEqual([]);
  });

  it('cancelar a digitação encerra sem chamar a CLI', async () => {
    const s = setup();
    answerPicks(SQL_DIALECT.POSTGRES);
    mockState.inputBoxAnswers.push(undefined);
    await run(NATIVE_FLOW_COMMAND.CONNECT_DATABASE);
    expect(s.introspect).not.toHaveBeenCalled();
  });
});

describe.skipIf(!HAS_WASM)('fluxos de conexões salvas, TLS fraco, bind e origem (tickets 09, 12, 14)', () => {
  it('"Conectar a…" lista label=nome, description=grupo, detail=host/db e conecta na escolhida', async () => {
    const s = setup({ core: 'real' });
    await s.savedService.addGroup('Prod', 'g-prod');
    await s.savedService.addConnection(
      {
        id: 'c1',
        name: 'Primary',
        group: 'g-prod',
        dialect: 'postgres',
        host: 'db.prod.internal',
        port: 5432,
        database: 'shop',
        user: 'app',
        path: '',
        schemas: [],
        tls: 'verify',
        trust_server_certificate: false,
        password_saved: true,
        rev: 0,
      },
      PASSWORD
    );

    answerPicks('Primary', RESULT_TARGET.NEW_DOCUMENT);
    mockState.quickPickChoose = (items) => {
      if (items.some((i) => i.connection)) {
        expect(items[0]).toMatchObject({
          label: 'Primary',
          description: 'Prod',
          detail: 'db.prod.internal:5432/shop',
        });
        return items[0];
      }
      return items.find((i) => i.id === RESULT_TARGET.NEW_DOCUMENT);
    };

    await run(SAVED_CONNECTION_COMMAND.CONNECT_TO_SAVED);
    expect(s.introspect).toHaveBeenCalledTimes(1);
    const createdDoc = mockState.openedDocuments[0].uri.toString();
    expect(s.savedService.origins.get(createdDoc)?.connectionId).toBe('c1');
  });

  it('TLS fraco em host remoto pede confirmação na 1ª vez, lembra na mesma rev e invalida quando rev muda', async () => {
    const s = setup({ core: 'real' });
    await s.savedService.addConnection(
      {
        id: 'c-weak',
        name: 'Remote Weak',
        group: null,
        dialect: 'postgres',
        host: 'db.prod.internal',
        port: 5432,
        database: 'shop',
        user: 'app',
        path: '',
        schemas: [],
        tls: 'disable',
        trust_server_certificate: false,
        password_saved: true,
        rev: 0,
      },
      PASSWORD
    );
    const saved = (await s.savedService.getConnection('c-weak'))!;

    // Cancelar aviso aborta sem conectar
    answerPicks(RESULT_TARGET.NEW_DOCUMENT);
    await mockState.commandHandlers.get(NATIVE_FLOW_COMMAND.CONNECT_DATABASE)!({ savedConnection: saved });
    expect(s.introspect).not.toHaveBeenCalled();

    // Confirmar aviso conecta e lembra para a rev atual
    mockState.warningAnswers.push(SAVED_CONN_TEXT_EN.warnWeakTlsConfirmAction);
    answerPicks(RESULT_TARGET.NEW_DOCUMENT);
    await mockState.commandHandlers.get(NATIVE_FLOW_COMMAND.CONNECT_DATABASE)!({ savedConnection: saved });
    expect(s.introspect).toHaveBeenCalledTimes(1);

    // Segunda conexão na mesma rev não pede confirmação de novo
    mockState.messages.warnings.length = 0;
    answerPicks(RESULT_TARGET.NEW_DOCUMENT);
    await mockState.commandHandlers.get(NATIVE_FLOW_COMMAND.CONNECT_DATABASE)!({ savedConnection: saved });
    expect(mockState.messages.warnings).toEqual([]);
    expect(s.introspect).toHaveBeenCalledTimes(2);

    // Alterar rev invalida a confirmação
    await s.savedService.renameConnection('c-weak', 'Remote Weak Renamed');
    const renamed = (await s.savedService.getConnection('c-weak'))!;
    answerPicks(RESULT_TARGET.NEW_DOCUMENT);
    await mockState.commandHandlers.get(NATIVE_FLOW_COMMAND.CONNECT_DATABASE)!({ savedConnection: renamed });
    expect(mockState.messages.warnings).toHaveLength(1);
    expect(s.introspect).toHaveBeenCalledTimes(2);
  });

  it('bind divergente (host adulterado no globalState) recusa entregar senha salva, apaga segredo obsoleto e desmarca password_saved', async () => {
    const s = setup({ core: 'real' });
    await s.savedService.addConnection(
      {
        id: 'c-bind',
        name: 'Real',
        group: null,
        dialect: 'postgres',
        host: 'db.real.internal',
        port: 5432,
        database: 'shop',
        user: 'app',
        path: '',
        schemas: [],
        tls: 'verify',
        trust_server_certificate: false,
        password_saved: true,
        rev: 0,
      },
      PASSWORD
    );

    // Adulterar host direto no globalState (simulando ataque/corrupção)
    const tampered = { ...(s.globalState.get('conn:c-bind') as SavedConnection), host: 'evil.attacker.test' };
    s.globalState.set('conn:c-bind', tampered);

    // Usuário cancela o prompt de senha -> nunca chama introspect e segredo antigo é removido
    mockState.inputBoxAnswers.push(undefined);
    await mockState.commandHandlers.get(NATIVE_FLOW_COMMAND.CONNECT_DATABASE)!({ savedConnection: tampered });
    expect(s.introspect).not.toHaveBeenCalled();
    expect(s.secrets.has(`${CONNECTION_SECRET_KEY_PREFIX}c-bind`)).toBe(false);
    expect((await s.savedService.getConnection('c-bind'))?.password_saved).toBe(false);
    expect(mockState.messages.warnings.some((w) => w.message === SAVED_CONN_TEXT_EN.errTargetChanged)).toBe(true);
  });

  it('senha recusada pelo banco permite informar nova senha e só grava no SecretStorage após sucesso', async () => {
    const s = setup({ core: 'real' });
    await s.savedService.addConnection(
      {
        id: 'c-auth',
        name: 'AuthDB',
        group: null,
        dialect: 'postgres',
        host: 'localhost',
        port: 5432,
        database: 'shop',
        user: 'app',
        path: '',
        schemas: [],
        tls: 'auto',
        trust_server_certificate: false,
        password_saved: true,
        rev: 0,
      },
      'old-pw'
    );
    const saved = (await s.savedService.getConnection('c-auth'))!;

    s.introspect
      .mockRejectedValueOnce(new Error('password authentication failed'))
      .mockResolvedValueOnce({ dbml: IMPORTED_DBML, warnings: [], tables: 1 });
    mockState.errorAnswers.push(SAVED_CONN_TEXT_EN.authFailedEnterPassword);
    mockState.inputBoxAnswers.push('new-valid-pw');
    answerPicks(SAVED_PICK_CHOICE.SAVE_PASSWORD_YES, RESULT_TARGET.NEW_DOCUMENT);

    await mockState.commandHandlers.get(NATIVE_FLOW_COMMAND.CONNECT_DATABASE)!({ savedConnection: saved });

    expect(s.introspect).toHaveBeenCalledTimes(2);
    expect(s.introspect.mock.calls[1][1].password).toBe('new-valid-pw');
    const updatedSecret = JSON.parse(s.secrets.get(`${CONNECTION_SECRET_KEY_PREFIX}c-auth`)!);
    expect(updatedSecret.pw).toBe('new-valid-pw');
  });

  it('Reimportar e Comparar pela origem usam a conexão salva sem abrir o diálogo', async () => {
    const s = setup({ core: 'real' });
    await s.savedService.addConnection(
      {
        id: 'c-orig',
        name: 'OriginDB',
        group: null,
        dialect: 'postgres',
        host: 'localhost',
        port: 5432,
        database: 'shop',
        user: 'app',
        path: '',
        schemas: [],
        tls: 'auto',
        trust_server_certificate: false,
        password_saved: true,
        rev: 0,
      },
      PASSWORD
    );
    const saved = (await s.savedService.getConnection('c-orig'))!;
    const before = 'Table users {\n  id int [pk]\n}\n';
    const editorId = openActive(s, before);
    expect(editorId).toBeTruthy();
    s.savedService.origins.set(SCHEMA_URI.toString(), { connectionId: 'c-orig', rev: saved.rev });

    let replacement: { startLine: number; endLine: number; text: string } | undefined;
    mockState.afterApplyEdit = (edit) => {
      const r = edit.replacements[0];
      replacement = { startLine: r.range.start.line, endLine: r.range.end.line, text: r.text };
    };
    await run(SAVED_CONNECTION_COMMAND.REIMPORT_FROM_ORIGIN);
    expect(mockState.quickPickCalls).toEqual([]);
    expect(mockState.inputBoxCalls).toEqual([]);
    const lines = before.split('\n');
    expect(replacement).toBeDefined();
    expect(replacement!.text + lines.slice(replacement!.endLine).join('\n')).toBe(IMPORTED_DBML);

    // Comparar com o banco sem passar argumentos usa a mesma origem direta
    s.introspect.mockResolvedValueOnce({ dbml: 'Table users {\n  id int [pk]\n}\n', warnings: [], tables: 1 });
    await run(NATIVE_FLOW_COMMAND.COMPARE_DATABASE);
    expect(s.introspect).toHaveBeenCalledTimes(2);
    expect(s.introspect.mock.calls[1][1].constraint_names).toBe(true);
  });
});

describe('dbmodeling.export', () => {
  const target = Uri.file('/ws/out');

  it('sem diagrama ativo: avisa e não pergunta nada', async () => {
    setup();
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(mockState.messages.infos).toEqual([NATIVE_FLOW_TEXT.EXPORT_NO_ACTIVE]);
    expect(mockState.quickPickCalls).toEqual([]);
  });

  it('lista DBML, SQL, Mermaid, PNG, JPEG e SVG', async () => {
    const s = setup();
    openActive(s);
    answerPicks(undefined);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(mockState.quickPickCalls[0].items.map((i: { label: string }) => i.label)).toEqual(['DBML', 'SQL', 'Mermaid', 'PNG', 'JPEG', 'SVG']);
  });

  it('DBML: grava o texto do documento no destino, com filtro e nome sugerido', async () => {
    const s = setup();
    openActive(s);
    mockState.saveDialogResult = target;
    answerPicks(EXPORT_FORMAT.DBML);
    await run(NATIVE_FLOW_COMMAND.EXPORT);

    expect(decode(written(target))).toBe(SCHEMA_TEXT);
    const options = mockState.saveDialogCalls[0] as { defaultUri: Uri; filters: Record<string, string[]> };
    expect(options.defaultUri.path).toBe('/ws/shop.dbml');
    expect(options.filters).toEqual({ DBML: ['dbml'] });
    expect([...mockState.files.keys()].some((k) => k.includes('.tmp-'))).toBe(false);
    expect(mockState.messages.infos.at(-1)).toContain('out');
  });

  it('SQL: pergunta o dialeto e usa o núcleo', async () => {
    const s = setup();
    openActive(s);
    mockState.saveDialogResult = target;
    answerPicks(EXPORT_FORMAT.SQL, SQL_DIALECT.ORACLE);
    await run(NATIVE_FLOW_COMMAND.EXPORT);

    expect(decode(written(target))).toBe(`-- oracle\n${SCHEMA_TEXT}`);
    expect((mockState.saveDialogCalls[0] as { defaultUri: Uri }).defaultUri.path).toBe('/ws/shop.oracle.sql');
  });

  it('SQL com Records: pergunta pelos dados de exemplo; cancelar não grava nada', async () => {
    const s = setup();
    const source = 'Table a {\n  id int\n  records (id) {\n    1\n  }\n}\n';
    openActive(s, source);
    mockState.saveDialogResult = target;
    answerPicks(EXPORT_FORMAT.SQL, SQL_DIALECT.POSTGRES, undefined);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(mockState.saveDialogCalls).toEqual([]);

    answerPicks(EXPORT_FORMAT.SQL, SQL_DIALECT.POSTGRES, SQL_CONTENT.WITH_RECORDS);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(decode(written(target))).toBe(`-- postgres + records\n${source}`);
  });

  it('Mermaid: grava o erDiagram do núcleo', async () => {
    const s = setup();
    openActive(s);
    mockState.saveDialogResult = target;
    answerPicks(EXPORT_FORMAT.MERMAID);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(decode(written(target))).toBe('erDiagram\n');
  });

  it.skipIf(!HAS_WASM)('núcleo real: SQL e Mermaid de um esquema com relação', async () => {
    const s = setup({ core: 'real' });
    openActive(s, 'Table users {\n  id int [pk]\n}\nTable orders {\n  id int [pk]\n  user_id int\n}\nRef: orders.user_id > users.id\n');
    mockState.saveDialogResult = target;

    answerPicks(EXPORT_FORMAT.MERMAID);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    const mermaid = decode(written(target));
    expect(mermaid.startsWith('erDiagram\n')).toBe(true);
    expect(mermaid).toContain('orders }o--|| users');
    expect(mermaid).not.toContain('```');

    answerPicks(EXPORT_FORMAT.SQL, SQL_DIALECT.POSTGRES);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(decode(written(target))).toContain('CREATE TABLE "users"');
  });

  it('PNG: pede ao diagrama a imagem e grava os bytes decodificados do base64', async () => {
    const s = setup();
    const editorId = openActive(s);
    mockState.saveDialogResult = target;
    s.requestExport.mockResolvedValue({ format: EXPORT_IMAGE_FORMAT.PNG, encoding: EXPORT_ENCODING.BASE64, data: btoa('\x89PNG-bytes') });
    answerPicks(EXPORT_FORMAT.PNG);
    await run(NATIVE_FLOW_COMMAND.EXPORT);

    expect(s.requestExport).toHaveBeenCalledWith(editorId, EXPORT_IMAGE_FORMAT.PNG);
    expect([...written(target)!]).toEqual([...'\x89PNG-bytes'].map((c) => c.charCodeAt(0)));
  });

  it('SVG: grava o texto devolvido pelo diagrama', async () => {
    const s = setup();
    openActive(s);
    mockState.saveDialogResult = target;
    s.requestExport.mockResolvedValue({ format: EXPORT_IMAGE_FORMAT.SVG, encoding: EXPORT_ENCODING.TEXT, data: '<svg xmlns="http://www.w3.org/2000/svg"/>' });
    answerPicks(EXPORT_FORMAT.SVG);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(decode(written(target))).toBe('<svg xmlns="http://www.w3.org/2000/svg"/>');
  });

  it('JPEG usa a extensão .jpg no nome sugerido', async () => {
    const s = setup();
    openActive(s);
    s.requestExport.mockResolvedValue({ format: EXPORT_IMAGE_FORMAT.JPEG, encoding: EXPORT_ENCODING.BASE64, data: btoa('x') });
    answerPicks(EXPORT_FORMAT.JPEG);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect((mockState.saveDialogCalls[0] as { defaultUri: Uri }).defaultUri.path).toBe('/ws/shop.jpg');
  });

  it('cancelar o showSaveDialog não gera a imagem nem grava', async () => {
    const s = setup();
    openActive(s);
    mockState.saveDialogResult = undefined;
    answerPicks(EXPORT_FORMAT.PNG);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(s.requestExport).not.toHaveBeenCalled();
    expect(mockState.files.size).toBe(0);
  });

  it('falha do diagrama vira mensagem de erro com "Mostrar log"', async () => {
    const s = setup();
    openActive(s);
    mockState.saveDialogResult = target;
    s.requestExport.mockRejectedValue(new Error('canvas tainted'));
    answerPicks(EXPORT_FORMAT.PNG);
    await run(NATIVE_FLOW_COMMAND.EXPORT);

    expect(mockState.messages.errors).toEqual([`${NATIVE_FLOW_TEXT.FAILED_PREFIX}canvas tainted`]);
    expect(mockState.errorItems[0]).toEqual([NATIVE_FLOW_TEXT.SHOW_LOG]);
    expect(mockState.files.size).toBe(0);
  });

  it('falha de gravação não deixa arquivo temporário', async () => {
    const s = setup();
    openActive(s);
    mockState.saveDialogResult = target;
    mockState.writeError = new Error('EROFS');
    answerPicks(EXPORT_FORMAT.DBML);
    await run(NATIVE_FLOW_COMMAND.EXPORT);
    expect(mockState.messages.errors[0]).toContain('EROFS');
    expect(mockState.files.size).toBe(0);
  });
});

/** Núcleo real: as partes escolhidas na extensão têm de ser aceitas pelo Wasm. */
describe.skipIf(!HAS_WASM)('comparar com o banco e gerar migração', () => {
  const MODEL = '// meu esquema\nTable users {\n  id int [pk]\n  full_name varchar\n}\n';
  const DATABASE = 'Table users {\n  id int [pk]\n  name varchar\n  age int\n}\n\nTable legacy {\n  id int [pk]\n}\n';

  /** Escolhe por `id`; nas listas de marcar, os itens cujo rótulo contém um dos textos. */
  function answer(...steps: Array<string | string[]>): void {
    mockState.quickPickChoose = (items) => {
      const step = steps.shift();
      return Array.isArray(step)
        ? items.filter((i) => step.some((text) => i.label.includes(text)))
        : items.find((i) => i.id === step);
    };
  }

  function compare(database: string, ...steps: Array<string | string[]>): { s: Setup; done: unknown } {
    const introspect = vi.fn(async () => ({ dbml: database, warnings: [], tables: 1 }));
    const s = setup({ core: 'real', cli: { introspect } });
    openActive(s, MODEL);
    mockState.inputBoxAnswers.push(POSTGRES_URL);
    answer(SQL_DIALECT.POSTGRES, ...steps);
    return { s: { ...s, introspect }, done: run(NATIVE_FLOW_COMMAND.COMPARE_DATABASE) };
  }

  it('lê o catálogo com os nomes das constraints e lista as diferenças', async () => {
    const { s, done } = compare(DATABASE, COMPARE_CHOICE.BRING, []);
    await done;
    const request = s.introspect.mock.calls[0][1] as IntrospectRequest;
    expect(request.constraint_names).toBe(true);
    expect(buildArgs(request)).toContain(CONSTRAINT_NAMES_FLAG);
    const labels = mockState.quickPickCalls.at(-1)!.items.map((i) => i.label as string);
    for (const name of ['users.name', 'users.full_name', 'users.age', 'legacy']) {
      expect(labels.some((l) => l.endsWith(name)), name).toBe(true);
    }
  });

  it('traz só o que foi marcado, numa edição que preserva o resto', async () => {
    const edits: Array<{ replacements: Array<{ range: { start: { line: number } }; text: string }> }> = [];
    mockState.afterApplyEdit = (edit) => void edits.push(edit as never);
    await compare(DATABASE, COMPARE_CHOICE.BRING, ['users.age', 'legacy']).done;
    expect(edits).toHaveLength(1);
    expect(edits[0].replacements).toHaveLength(1);
    const { range, text } = edits[0].replacements[0];
    expect(range.start.line).toBeGreaterThan(1);
    expect(text).toContain('age int');
    expect(text).toContain('Table legacy');
    expect(text).not.toContain('meu esquema');
    expect(text).not.toMatch(/^\s*name varchar/m);
  });

  it('banco em dia: avisa e não pergunta mais nada', async () => {
    await compare(MODEL).done;
    expect(mockState.messages.infos).toContain(NATIVE_FLOW_TEXT.COMPARE_IN_SYNC);
  });

  it('a migração declara a renomeação marcada e deixa o down comentado', async () => {
    await compare('Table users {\n  id int [pk]\n  name varchar\n}\n', COMPARE_CHOICE.MIGRATE, ['users.name']).done;
    const { language, content } = mockState.openedDocuments[0];
    expect(language).toBe(NATIVE_FLOW_BUILTIN.SQL_LANGUAGE_ID);
    const [up, down] = content!.split(NATIVE_FLOW_TEXT.MIGRATION_DOWN_TITLE);
    expect(up).toMatch(/^ALTER TABLE .*RENAME COLUMN/m);
    expect(down.slice(down.indexOf('\n')).split('\n').filter(Boolean).every((l) => l.startsWith('--'))).toBe(true);
    expect(down).toContain('RENAME COLUMN');
  });

  it('CLI antiga, sem a opção: a mensagem pede a atualização e não vaza a senha', async () => {
    const introspect = vi.fn(async () => {
      throw new Error(`error: unexpected argument '${CONSTRAINT_NAMES_FLAG}' found ${PASSWORD}`);
    });
    const s = setup({ core: 'real', cli: { introspect } });
    openActive(s, MODEL);
    mockState.inputBoxAnswers.push(POSTGRES_URL);
    answer(SQL_DIALECT.POSTGRES);
    await run(NATIVE_FLOW_COMMAND.COMPARE_DATABASE);
    expect(mockState.messages.errors.join()).toContain(NATIVE_FLOW_TEXT.COMPARE_OLD_CLI);
    expect(mockState.messages.errors.join()).not.toContain(PASSWORD);
  });

  it('gera a migração de outro arquivo para o diagrama ativo', async () => {
    const s = setup({ core: 'real' });
    openActive(s, MODEL);
    const base = Uri.file('/ws/antes.dbml');
    mockState.files.set(base.toString(), new TextEncoder().encode('Table users {\n  id int [pk]\n}\n'));
    mockState.openDialogResult = [base];
    answer(SQL_DIALECT.MYSQL);
    await run(NATIVE_FLOW_COMMAND.GENERATE_MIGRATION);
    expect(mockState.openedDocuments[0].content).toMatch(/ADD COLUMN `full_name`/);
  });

  it('sem diagrama ativo, explica em vez de perguntar', async () => {
    setup({ core: 'real' });
    await run(NATIVE_FLOW_COMMAND.GENERATE_MIGRATION);
    expect(mockState.messages.infos).toContain(NATIVE_FLOW_TEXT.MIGRATION_NO_ACTIVE);
    expect(mockState.openDialogCalls).toHaveLength(0);
  });
});
