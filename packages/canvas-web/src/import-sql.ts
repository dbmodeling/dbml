export type ImportDialect = 'postgres' | 'mysql' | 'sqlite' | 'sqlserver' | 'oracle';

/** Mesmos bancos, rótulos e ordem do dropdown de exportação. */
export const IMPORT_DIALECTS: ReadonlyArray<{ value: ImportDialect; label: string }> = [
  { value: 'postgres', label: 'PostgreSQL' },
  { value: 'mysql', label: 'MySQL' },
  { value: 'sqlite', label: 'SQLite' },
  { value: 'sqlserver', label: 'SQL Server' },
  { value: 'oracle', label: 'Oracle' },
];

export interface ImportWarning {
  line: number;
  column: number;
  message: string;
}

export interface ImportSqlResult {
  dbml: string;
  warnings: ImportWarning[];
}

/**
 * `existing` é o DBML do documento aberto: com ele, FKs para tabelas já existentes viram `Ref`
 * (modo Insert). Sem ele, só o próprio SQL conta como destino (modo Replace).
 */
export type RunSqlImport = (sql: string, dialect: ImportDialect, existing?: string) => ImportSqlResult;

export const MAX_IMPORT_BYTES = 5 * 1024 * 1024;

export class ImportSqlModel {
  dialect: ImportDialect;
  sql = '';
  /** Prévia do Insert: enxerga as tabelas do documento. */
  dbml = '';
  /** DBML do Replace: o documento é descartado, então não há tabelas conhecidas. */
  replaceDbml = '';
  warnings: ImportWarning[] = [];
  /** Avisos da rodada do Replace (sem as tabelas do documento). */
  replaceWarnings: ImportWarning[] = [];
  tooLarge = false;
  confirmReplace = false;

  constructor(initialDialect: ImportDialect = 'postgres', private readonly existing = '') {
    this.dialect = initialDialect;
  }

  setDialect(dialect: ImportDialect, runImport: RunSqlImport): void {
    this.dialect = dialect;
    this.recompute(runImport);
  }

  setSql(sql: string, runImport: RunSqlImport): void {
    this.sql = sql;
    this.confirmReplace = false;
    this.recompute(runImport);
  }

  recompute(runImport: RunSqlImport): void {
    if (this.sql.length > MAX_IMPORT_BYTES) {
      this.tooLarge = true;
      this.dbml = '';
      this.replaceDbml = '';
      this.warnings = [];
      this.replaceWarnings = [];
      return;
    }
    this.tooLarge = false;
    if (!this.sql.trim()) {
      this.dbml = '';
      this.replaceDbml = '';
      this.warnings = [];
      this.replaceWarnings = [];
      return;
    }
    const base = this.existing.trim() ? this.existing : undefined;
    const res = runImport(this.sql, this.dialect, base);
    const replaceRes = base ? runImport(this.sql, this.dialect) : res;
    this.dbml = res.dbml ?? '';
    this.replaceDbml = replaceRes.dbml ?? '';
    this.warnings = Array.isArray(res.warnings) ? res.warnings : [];
    this.replaceWarnings = Array.isArray(replaceRes.warnings) ? replaceRes.warnings : [];
  }

  /** DBML exibido no preview: em Replace pendente, o da rodada sem o documento. */
  previewDbml(): string {
    return this.confirmReplace ? this.replaceDbml : this.dbml;
  }

  /** Avisos exibidos no preview: em Replace pendente, os da rodada sem o documento. */
  previewWarnings(): ImportWarning[] {
    return this.confirmReplace ? this.replaceWarnings : this.warnings;
  }

  canApply(): boolean {
    return !this.tooLarge && this.sql.trim().length > 0 && this.dbml.trim().length > 0;
  }

  buildMergedSource(existing: string, mode: 'insert' | 'replace'): string {
    if (mode === 'replace') return this.replaceDbml;
    if (existing.trim().length === 0) return this.dbml;
    const trimmed = existing.replace(/\s+$/, '');
    return `${trimmed}\n\n${this.dbml}`;
  }
}
