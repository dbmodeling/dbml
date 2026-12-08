/**
 * Guarda da ADR 0012: nenhum arquivo da extensão pode importar o `packages/canvas-web`.
 * Só o núcleo (`dbml-wasm`) é compartilhado.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

export const FORBIDDEN_MODULE_FRAGMENT = 'canvas-web';
export const GUARD_SCANNED_EXTENSIONS: readonly string[] = ['.ts', '.tsx', '.js', '.mjs', '.cjs'];
export const GUARD_SKIPPED_DIRS: readonly string[] = ['node_modules', 'dist', '.vitest', '.vite', '.vscode-test'];
export const GUARD_ADR_HINT =
  'ADR 0012 (openspec/adr/0012-extensao-vscode-ui-nativa.md): a extensão não importa packages/canvas-web; só o núcleo via dbml-wasm é compartilhado.';

// `from 'x'`, `import 'x'`, `import('x')` e `require('x')`.
const SPECIFIER_RE = /(?:\bfrom\s*|\bimport\s*\(?\s*|\brequire\s*\(\s*)(['"`])([^'"`\n]+)\1/g;

export interface ForbiddenImport {
  file: string;
  specifier: string;
}

export function findForbiddenImports(file: string, source: string): ForbiddenImport[] {
  const found: ForbiddenImport[] = [];
  for (const match of source.matchAll(SPECIFIER_RE)) {
    if (match[2].includes(FORBIDDEN_MODULE_FRAGMENT)) found.push({ file, specifier: match[2] });
  }
  return found;
}

export function scanDirectory(root: string): ForbiddenImport[] {
  const found: ForbiddenImport[] = [];
  const walk = (dir: string): void => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (!GUARD_SKIPPED_DIRS.includes(entry.name)) walk(full);
      } else if (entry.isFile() && GUARD_SCANNED_EXTENSIONS.includes(path.extname(entry.name))) {
        found.push(...findForbiddenImports(path.relative(root, full), fs.readFileSync(full, 'utf-8')));
      }
    }
  };
  walk(root);
  return found;
}

export function formatViolations(violations: ForbiddenImport[]): string {
  const lines = violations.map((v) => `  ${v.file} importa "${v.specifier}"`);
  return `Import proibido do canvas-web na extensão:\n${lines.join('\n')}\n${GUARD_ADR_HINT}`;
}
