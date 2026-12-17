import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { SQL_DIALECT } from './constants.js';
import { createDbmlCore, extractMermaid } from './dbmlCore.js';

const WASM_PATH = fileURLToPath(new URL('../../packages/canvas-web/src/wasm/dbml_wasm_bg.wasm', import.meta.url));

describe('extractMermaid', () => {
  it('devolve só o conteúdo da primeira cerca mermaid', () => {
    const md = '# t\n\n```mermaid\nerDiagram\n    a {\n    }\n```\n\ntexto\n```mermaid\nerDiagram\n```\n';
    expect(extractMermaid(md)).toBe('erDiagram\n    a {\n    }\n');
  });

  it('sem cerca, devolve vazio', () => {
    expect(extractMermaid('# só texto')).toBe('');
  });
});

describe.skipIf(!existsSync(WASM_PATH))('núcleo Wasm real no host', () => {
  const core = () => createDbmlCore(readFileSync(WASM_PATH));

  it('importa DDL de cada dialeto sem lançar e devolve DBML', () => {
    for (const dialect of [SQL_DIALECT.POSTGRES, SQL_DIALECT.MYSQL, SQL_DIALECT.SQLITE]) {
      const result = core().importSql('CREATE TABLE t (id integer primary key);', dialect);
      expect(result.dbml, dialect).toContain('Table t');
      expect(result.warnings, dialect).toEqual([]);
    }
  });

  it('Insert: FK para tabela do documento ativo vira Ref, sem aviso; sem documento avisa (#263)', () => {
    const sql = 'CREATE TABLE pagamentos (id SERIAL PRIMARY KEY, order_id INT NOT NULL REFERENCES orders(id));';
    const existing = 'Table orders {\n  id int [pk]\n}\n';
    const into = core().importSql(sql, SQL_DIALECT.POSTGRES, existing);
    expect(into.warnings).toEqual([]);
    expect(into.dbml).toContain('orders.id');
    expect(into.dbml).not.toContain('Table orders');

    const alone = core().importSql(sql, SQL_DIALECT.POSTGRES);
    expect(alone.warnings).toHaveLength(1);
  });

  it('exporta DDL e Mermaid de um esquema com relação', () => {
    const source = 'Table a {\n  id int [pk]\n}\nTable b {\n  id int [pk]\n  a_id int\n}\nRef: b.a_id > a.id\n';
    expect(core().exportSql(source, SQL_DIALECT.MYSQL, false)).toContain('CREATE TABLE');
    const mermaid = core().exportMermaid(source);
    expect(mermaid.startsWith('erDiagram')).toBe(true);
    expect(mermaid).toContain('b }o--|| a');
  });

  it('detecta nomes repetidos ao anexar', () => {
    expect(core().importConflicts('Table a {\n  id int\n}\n', 'Table a {\n  id int\n}\nTable c {\n  id int\n}\n')).toEqual(['a']);
  });
});
