import * as glue from 'dbml-wasm-glue';
import { MERMAID_DOC_TITLE, MERMAID_FENCE, type SqlDialect } from './constants.js';

export interface SqlImportWarning {
  line: number;
  column: number;
  message: string;
}

export interface SqlImportResult {
  dbml: string;
  warnings: SqlImportWarning[];
}

/** O que o host precisa do núcleo DBML (o mesmo `dbml-wasm` do diagrama). */
export interface DbmlCore {
  importSql(sql: string, dialect: SqlDialect): SqlImportResult;
  exportSql(source: string, dialect: SqlDialect): string;
  exportMermaid(source: string): string;
  /** Nomes que já existem em `existing` e voltam a aparecer em `incoming`. */
  importConflicts(existing: string, incoming: string): string[];
}

/** Primeira cerca ```mermaid ... ``` do Markdown de documentação do núcleo. */
export function extractMermaid(markdown: string): string {
  const lines = markdown.split('\n');
  const start = lines.findIndex((line) => line.trim() === MERMAID_FENCE.OPEN);
  if (start < 0) return '';
  const body: string[] = [];
  for (const line of lines.slice(start + 1)) {
    if (line.trim() === MERMAID_FENCE.CLOSE) break;
    body.push(line);
  }
  return `${body.join('\n')}\n`;
}

let initialized = false;

/** Instancia o Wasm uma única vez por processo e devolve o núcleo. */
export function createDbmlCore(wasmBytes: Uint8Array): DbmlCore {
  if (!initialized) {
    glue.initSync({ module: wasmBytes });
    initialized = true;
  }
  return {
    importSql: (sql, dialect) => glue.import_sql_ddl(sql, dialect) as SqlImportResult,
    exportSql: (source, dialect) => glue.export_sql_ddl(source, dialect),
    exportMermaid: (source) => extractMermaid(glue.export_docs_markdown(source, MERMAID_DOC_TITLE)),
    importConflicts: (existing, incoming) => glue.import_conflicts(existing, incoming),
  };
}
