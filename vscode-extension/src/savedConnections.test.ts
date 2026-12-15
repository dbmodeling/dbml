import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import { describe, expect, it, vi } from 'vitest';
import type { SavedConnection } from '../shared/saved-types.js';
import { CONNECTION_SECRET_KEY_PREFIX, SAVED_CONNECTIONS_STORAGE } from './constants.js';
import { createSavedConnectionsApi } from './dbmlCore.js';
import {
  readBoundPassword,
  SavedConnectionsService,
  storeBoundPassword,
  targetBindHash,
} from './savedConnections.js';

const WASM_PATH = fileURLToPath(new URL('../../packages/canvas-web/src/wasm/dbml_wasm_bg.wasm', import.meta.url));
const HAS_WASM = existsSync(WASM_PATH);

function makeMemento(backing: Map<string, unknown>, setKeysForSync = vi.fn()) {
  return {
    get: <T>(key: string, defaultValue?: T) => (backing.has(key) ? (backing.get(key) as T) : (defaultValue as T)),
    update: async (key: string, value: unknown) => {
      if (value === undefined) backing.delete(key);
      else backing.set(key, structuredClone(value));
    },
    keys: () => [...backing.keys()],
    setKeysForSync,
  };
}

function makeSecrets(backing = new Map<string, string>()) {
  return {
    backing,
    get: async (k: string) => backing.get(k),
    store: async (k: string, v: string) => void backing.set(k, v),
    delete: async (k: string) => void backing.delete(k),
  };
}

const makeConn = (overrides: Partial<SavedConnection> = {}): SavedConnection => ({
  id: 'c1',
  name: 'Prod',
  group: null,
  dialect: 'postgres',
  host: 'db.prod.internal',
  port: 5432,
  database: 'shop',
  user: 'app',
  path: '',
  schemas: [],
  tls: 'verify',
  trust_server_certificate: false,
  password_saved: false,
  rev: 0,
  ...overrides,
});

describe('targetBindHash e { pw, bind } (ticket 12)', () => {
  it('gera SHA-256 hex idêntico à especificação Rust', async () => {
    const conn = makeConn();
    const expected = createHash('sha256')
      .update('postgres|db.prod.internal|5432|app|shop|verify|false')
      .digest('hex');
    expect(await targetBindHash(conn)).toBe(expected);
  });

  it('readBoundPassword recusa bind divergente e remove segredo obsoleto sem vazar a senha', async () => {
    const secrets = makeSecrets();
    const real = makeConn({ id: 'c1', host: 'db.real.internal', password_saved: true });
    await storeBoundPassword(secrets, real, 'TopSecret_2026!');

    const ok = await readBoundPassword(secrets, real);
    expect(ok).toEqual({ status: 'ok', password: 'TopSecret_2026!' });

    const tampered = { ...real, host: 'evil.attacker.test' };
    const rejected = await readBoundPassword(secrets, tampered);
    expect(rejected).toEqual({ status: 'target_changed' });
    expect(secrets.backing.has(`${CONNECTION_SECRET_KEY_PREFIX}c1`)).toBe(false);
  });

  it('readBoundPassword rejeita entrada sem envelope JSON e limpa o segredo', async () => {
    const secrets = makeSecrets(new Map([[`${CONNECTION_SECRET_KEY_PREFIX}c1`, 'raw-legacy-pw']]));
    const res = await readBoundPassword(secrets, makeConn({ id: 'c1' }));
    expect(res).toEqual({ status: 'target_changed' });
    expect(secrets.backing.has(`${CONNECTION_SECRET_KEY_PREFIX}c1`)).toBe(false);
  });
});

describe.skipIf(!HAS_WASM)('SavedConnectionsService — multi-janela, Settings Sync, migração e cofre (tickets 09, 12, 17)', () => {
  const loadApi = async () => createSavedConnectionsApi(readFileSync(WASM_PATH));

  it('armazena uma chave por entrada (conn:<id>, group:<id>) + índice e nunca chama setKeysForSync', async () => {
    const backing = new Map<string, unknown>();
    const setKeysForSync = vi.fn();
    const memento = makeMemento(backing, setKeysForSync);
    const secrets = makeSecrets();
    const service = new SavedConnectionsService(memento, secrets, loadApi);

    await service.addGroup('Dev', 'g1');
    await service.addConnection(makeConn({ id: 'c1', name: 'Local', group: 'g1' }), 's3cr3t!');

    expect(setKeysForSync).not.toHaveBeenCalled();
    expect(backing.has(`${SAVED_CONNECTIONS_STORAGE.GROUP_KEY_PREFIX}g1`)).toBe(true);
    expect(backing.has(`${SAVED_CONNECTIONS_STORAGE.CONN_KEY_PREFIX}c1`)).toBe(true);
    expect(backing.has(SAVED_CONNECTIONS_STORAGE.INDEX_KEY)).toBe(true);
    expect(JSON.stringify([...backing.entries()])).not.toContain('s3cr3t!');
  });

  it('duas janelas intercaladas (dois Mementos sobre o mesmo store) não perdem nem ressuscitam conexões', async () => {
    const sharedStore = new Map<string, unknown>();
    const sharedSecrets = makeSecrets();
    const syncSpyA = vi.fn();
    const syncSpyB = vi.fn();

    const winA = new SavedConnectionsService(makeMemento(sharedStore, syncSpyA), sharedSecrets, loadApi);
    const winB = new SavedConnectionsService(makeMemento(sharedStore, syncSpyB), sharedSecrets, loadApi);

    // Janela A cria c1 e Janela B cria c2 concorrentemente
    await Promise.all([
      winA.addConnection(makeConn({ id: 'c1', name: 'WinA' }), 'pw-a'),
      winB.addConnection(makeConn({ id: 'c2', name: 'WinB' }), 'pw-b'),
    ]);

    const fromA = (await winA.listConnections()).map((c) => c.id);
    const fromB = (await winB.listConnections()).map((c) => c.id);
    expect(fromA.sort()).toEqual(['c1', 'c2']);
    expect(fromB.sort()).toEqual(['c1', 'c2']);

    // Janela A apaga c1 enquanto Janela B cria c3 -> c1 não ressuscita e c3 não se perde
    await Promise.all([
      winA.deleteConnection('c1'),
      winB.addConnection(makeConn({ id: 'c3', name: 'WinB2' })),
    ]);

    expect((await winA.listConnections()).map((c) => c.id).sort()).toEqual(['c2', 'c3']);
    expect((await winB.listConnections()).map((c) => c.id).sort()).toEqual(['c2', 'c3']);

    // Janela A edita c2 (sobe rev de 1 para 2); Janela B tenta editar c2 com rev=1 obsoleta -> Conflict
    const staleCopy = (await winB.getConnection('c2'))!;
    await winA.renameConnection('c2', 'WinA Renamed');
    const conflict = await winB.updateConnection(staleCopy, { ...staleCopy, name: 'WinB Stale' });
    expect(conflict.applied.status).toBe('conflict');
    expect((await winA.getConnection('c2'))?.name).toBe('WinA Renamed');

    expect(syncSpyA).not.toHaveBeenCalled();
    expect(syncSpyB).not.toHaveBeenCalled();
  });

  it('migração concorrente em duas janelas produz ids determinísticos sem duplicatas', async () => {
    const sharedStore = new Map<string, unknown>();
    const sharedSecrets = makeSecrets(
      new Map([
        [`${CONNECTION_SECRET_KEY_PREFIX}postgres`, 'postgres://app:pw1@db.local:5432/shop'],
        [`${CONNECTION_SECRET_KEY_PREFIX}mysql`, 'mysql://root:pw2@127.0.0.1:3306/erp'],
      ])
    );

    const winA = new SavedConnectionsService(makeMemento(sharedStore), sharedSecrets, loadApi);
    const winB = new SavedConnectionsService(makeMemento(sharedStore), sharedSecrets, loadApi);

    await Promise.all([winA.migrateLegacyConnections(), winB.migrateLegacyConnections()]);

    const listA = await winA.listConnections();
    const listB = await winB.listConnections();
    expect(listA.map((c) => c.id).sort()).toEqual(['legacy-mysql', 'legacy-postgres']);
    expect(listB.map((c) => c.id).sort()).toEqual(['legacy-mysql', 'legacy-postgres']);

    // Segunda ativação não cria duplicatas
    await winA.migrateLegacyConnections();
    expect((await winA.listConnections())).toHaveLength(2);

    // Chaves legadas removidas e novas senhas vinculadas presentes
    expect(sharedSecrets.backing.has(`${CONNECTION_SECRET_KEY_PREFIX}postgres`)).toBe(false);
    expect(sharedSecrets.backing.has(`${CONNECTION_SECRET_KEY_PREFIX}mysql`)).toBe(false);
    const pgConn = listA.find((c) => c.id === 'legacy-postgres')!;
    expect(await readBoundPassword(sharedSecrets, pgConn)).toEqual({ status: 'ok', password: 'pw1' });
  });

  it('editar destino sem senha nova limpa password_saved e remove o segredo; rollback em conflito não deixa órfão', async () => {
    const sharedStore = new Map<string, unknown>();
    const sharedSecrets = makeSecrets();
    const service = new SavedConnectionsService(makeMemento(sharedStore), sharedSecrets, loadApi);

    await service.addConnection(makeConn({ id: 'c1', host: 'db1.local' }), 'pw-1');
    const created = (await service.getConnection('c1'))!;
    expect(created.password_saved).toBe(true);
    expect(sharedSecrets.backing.has(`${CONNECTION_SECRET_KEY_PREFIX}c1`)).toBe(true);

    // Mudar host sem senha nova -> apaga segredo e limpa password_saved
    await service.updateConnection(created, { ...created, host: 'db2.local' });
    const afterTargetEdit = (await service.getConnection('c1'))!;
    expect(afterTargetEdit.password_saved).toBe(false);
    expect(sharedSecrets.backing.has(`${CONNECTION_SECRET_KEY_PREFIX}c1`)).toBe(false);

    // Atualizar com nova senha contra rev obsoleta -> conflict + rollback sem segredo órfão
    const conflict = await service.updateConnection(
      { ...afterTargetEdit, rev: 999 },
      { ...afterTargetEdit, host: 'db3.local' },
      { newPassword: 'orphan-check' }
    );
    expect(conflict.applied.status).toBe('conflict');
    expect(sharedSecrets.backing.has(`${CONNECTION_SECRET_KEY_PREFIX}c1`)).toBe(false);
  });

  it('apagar conexão remove segredo imediatamente e desfazer restaura metadados e senha no cofre', async () => {
    const sharedStore = new Map<string, unknown>();
    const sharedSecrets = makeSecrets();
    const service = new SavedConnectionsService(makeMemento(sharedStore), sharedSecrets, loadApi);

    await service.addConnection(makeConn({ id: 'c1' }), 'my-secret');
    await service.deleteConnection('c1');
    expect(await service.getConnection('c1')).toBeUndefined();
    expect(sharedSecrets.backing.has(`${CONNECTION_SECRET_KEY_PREFIX}c1`)).toBe(false);

    await service.undo();
    const restored = await service.getConnection('c1');
    expect(restored?.password_saved).toBe(true);
    expect(await readBoundPassword(sharedSecrets, restored!)).toEqual({ status: 'ok', password: 'my-secret' });
  });
});
