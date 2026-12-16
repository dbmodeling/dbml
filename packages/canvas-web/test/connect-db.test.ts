import { describe, it, expect } from 'vitest';
import { ConnectDbModel, buildRequest, filterSchemas, parseSchemas, summarizeTest, DB_ENGINES } from '../src/connect-db';
import { catalog } from '../src/actions';
import { fakeParser } from './helpers/url-parser';

const fields = {
  host: ' db.local ',
  port: '5433',
  database: 'shop',
  user: 'app',
  password: ' p@ss ',
  path: '',
  schemas: ['public', 'sales'],
};

describe('connect to database', () => {
  it('builds the request without trimming the password', () => {
    const r = buildRequest('postgres', fields, true);
    expect(r).toMatchObject({
      dialect: 'postgres',
      host: 'db.local',
      port: 5433,
      database: 'shop',
      user: 'app',
      password: ' p@ss ',
      schemas: ['public', 'sales'],
      trust_server_certificate: false,
    });
  });

  it('only SQL Server honours trust-certificate and SQLite ignores schemas', () => {
    expect(buildRequest('sqlserver', fields, true).trust_server_certificate).toBe(true);
    expect(buildRequest('sqlite', { ...fields, path: '/a.db' }, true)).toMatchObject({
      schemas: [],
      trust_server_certificate: false,
      path: '/a.db',
    });
  });

  it('falls back to the default port for blank or invalid values', () => {
    for (const p of ['', 'abc', '0', '70000']) {
      expect(buildRequest('mysql', { ...fields, port: p }, false).port).toBeNull();
    }
  });

  it('copies the chips into the request in order', () => {
    expect(buildRequest('postgres', { ...fields, schemas: ['sales', 'public'] }, false).schemas).toEqual(['sales', 'public']);
  });

  it('parses the schema list', () => {
    expect(parseSchemas(' a, b ,,c ')).toEqual(['a', 'b', 'c']);
    expect(parseSchemas('  ')).toEqual([]);
  });

  it('walks idle -> connecting -> ready and merges by replace or insert', () => {
    const m = new ConnectDbModel();
    expect(m.canApply()).toBe(false);
    m.start();
    expect(m.status).toBe('connecting');
    m.finish({ dbml: 'Table b {\n  id int\n}\n', warnings: ['w'], tables: 1 });
    expect(m.canApply()).toBe(true);
    const existing = 'Table a {\n  id int\n}\n';
    expect(m.buildMergedSource(existing, 'insert')).toBe(
      'Table a {\n  id int\n}\n\nTable b {\n  id int\n}\n'
    );
    expect(m.buildMergedSource(existing, 'replace')).toBe('Table b {\n  id int\n}\n');
    expect(m.buildMergedSource('  ', 'insert')).toBe('Table b {\n  id int\n}\n');
  });

  it('reports failures and zero-table results, and clears them on engine change', () => {
    const m = new ConnectDbModel();
    m.fail('boom');
    expect(m.status).toBe('failed');
    expect(m.canApply()).toBe(false);
    m.start();
    m.finish({ dbml: '', warnings: [], tables: 0 });
    expect(m.status).toBe('failed');
    expect(m.error).toContain('nenhuma tabela');
    m.setEngine('mysql');
    expect(m.status).toBe('idle');
  });

  it('lists the four supported engines and exposes the action in the palette', () => {
    expect(DB_ENGINES.map((e) => e.label)).toEqual(['PostgreSQL', 'MySQL', 'SQL Server', 'SQLite']);
    const a = catalog().find((e) => e.id === 'ConnectDatabase');
    expect(a?.group).toBe('Arquivo');
    expect(a?.label).toBe('Conectar ao banco…');
  });
});

describe('test connection', () => {
  it('summarizes the server and the schema count without listing names', () => {
    expect(summarizeTest('SQLite 3.45', [])).toBe('Conectado a SQLite 3.45.');
    expect(summarizeTest('PG 16', ['a', 'b'])).toBe('Conectado a PG 16 · 2 schemas');
    const many = Array.from({ length: 11 }, (_, i) => `s${i}`);
    const text = summarizeTest('X', many);
    expect(text).toBe('Conectado a X · 11 schemas');
    expect(text).not.toContain('s7');
    expect(text).not.toContain('a mais');
  });

  it('a successful test never enables Replace/Insert and clears older results', () => {
    const m = new ConnectDbModel();
    m.finish({ dbml: 'Table a {\n  id int\n}\n', warnings: [], tables: 1 });
    expect(m.canApply()).toBe(true);
    m.finishTest('MySQL 8.4', ['shop']);
    expect(m.status).toBe('tested');
    expect(m.error).toBe('Conectado a MySQL 8.4 · 1 schemas');
    expect(m.canApply()).toBe(false);
  });
});

describe('schema chips', () => {
  const loaded = () => {
    const m = new ConnectDbModel();
    m.setField('host', 'db');
    m.start();
    m.finishTest('PG 16', ['public', 'sales', 'audit']);
    return m;
  };

  it('keeps the loaded list after a test and after a connect', () => {
    const m = loaded();
    expect(m.availableSchemas).toEqual(['public', 'sales', 'audit']);
    m.start();
    m.finish({ dbml: 'Table a {\n  id int\n}\n', warnings: [], tables: 1, availableSchemas: ['public', 'zeta'] });
    expect(m.availableSchemas).toEqual(['public', 'zeta']);
  });

  it('a connect response without the field keeps the list from the test', () => {
    const m = loaded();
    m.start();
    m.finish({ dbml: 'Table a {\n  id int\n}\n', warnings: [], tables: 1 });
    expect(m.availableSchemas).toEqual(['public', 'sales', 'audit']);
  });

  it('a connect that finds no tables still keeps the list', () => {
    const m = new ConnectDbModel();
    m.start();
    m.finish({ dbml: '', warnings: [], tables: 0, availableSchemas: ['a', 'b'] });
    expect(m.status).toBe('failed');
    expect(m.availableSchemas).toEqual(['a', 'b']);
  });

  it('drops the list (keeping chips) when the dialect or the target changes', () => {
    for (const change of [
      (m: ConnectDbModel) => m.setEngine('mysql'),
      (m: ConnectDbModel) => m.setField('host', 'other'),
      (m: ConnectDbModel) => m.setField('port', '5433'),
      (m: ConnectDbModel) => m.setField('database', 'shop'),
      (m: ConnectDbModel) => m.setField('user', 'bob'),
      (m: ConnectDbModel) => m.setField('path', '/x.db'),
    ]) {
      const m = loaded();
      m.addSchemas('public');
      change(m);
      expect(m.availableSchemas).toEqual([]);
      expect(m.fields.schemas).toEqual(['public']);
    }
  });

  it('keeps the list when only the password, the chips or an equal value change', () => {
    const m = loaded();
    m.setField('password', 'x');
    m.addSchemas('sales');
    m.setField('host', 'db');
    expect(m.availableSchemas).toEqual(['public', 'sales', 'audit']);
  });

  it('drops the list when a pasted connection string points to another server', () => {
    const m = new ConnectDbModel('postgres', fakeParser);
    m.setUrl('postgres://u@h1/db');
    m.finishTest('PG', ['a']);
    m.setUrl('postgres://u@h2/db');
    expect(m.availableSchemas).toEqual([]);
  });

  it('toggles chips, appending in order', () => {
    const m = loaded();
    m.toggleSchema('sales');
    m.toggleSchema('public');
    expect(m.fields.schemas).toEqual(['sales', 'public']);
    m.toggleSchema('sales');
    expect(m.fields.schemas).toEqual(['public']);
  });

  it('free text: trims, splits on commas, ignores empties and duplicates', () => {
    const m = new ConnectDbModel();
    expect(m.addSchemas('  a , b,, a ,  ')).toBe(true);
    expect(m.fields.schemas).toEqual(['a', 'b']);
    expect(m.addSchemas('b, a')).toBe(false);
    expect(m.addSchemas('   ')).toBe(false);
    expect(m.fields.schemas).toEqual(['a', 'b']);
  });

  it('removes a chip and the last chip', () => {
    const m = new ConnectDbModel();
    m.addSchemas('a, b, c');
    m.removeSchema('b');
    expect(m.fields.schemas).toEqual(['a', 'c']);
    m.removeSchema('zzz');
    m.removeLastSchema();
    expect(m.fields.schemas).toEqual(['a']);
    m.removeLastSchema();
    m.removeLastSchema();
    expect(m.fields.schemas).toEqual([]);
  });

  it('filters the list by query, ignoring case', () => {
    expect(filterSchemas(['Public', 'sales', 'audit'], 'PU')).toEqual(['Public']);
    expect(filterSchemas(['a', 'b'], '  ')).toEqual(['a', 'b']);
    expect(filterSchemas(['a'], 'z')).toEqual([]);
  });

  it('changing chips or the target invalidates a result that was ready to apply', () => {
    const m = loaded();
    const ready = () => {
      m.start();
      m.finish({ dbml: 'Table a {\n  id int\n}\n', warnings: [], tables: 1 });
      expect(m.canApply()).toBe(true);
    };
    ready();
    m.toggleSchema('public');
    expect(m.canApply()).toBe(false);
    expect(m.status).toBe('idle');
    ready();
    m.setField('database', 'other');
    expect(m.status).toBe('idle');
    ready();
    m.setField('password', 'x');
    expect(m.canApply()).toBe(true);
  });
});
