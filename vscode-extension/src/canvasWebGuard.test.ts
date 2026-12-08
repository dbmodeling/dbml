import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import { findForbiddenImports, formatViolations, scanDirectory } from './test/importGuard.js';

const EXTENSION_ROOT = fileURLToPath(new URL('..', import.meta.url));
const CANVAS_WEB = 'canvas-web';

describe('guarda: a extensão não importa o canvas-web (ADR 0012)', () => {
  const tmpDirs: string[] = [];
  afterEach(() => {
    for (const dir of tmpDirs.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
  });

  it('nenhum arquivo de vscode-extension/ importa packages/canvas-web', () => {
    const violations = scanDirectory(EXTENSION_ROOT);
    expect(violations, formatViolations(violations)).toEqual([]);
  });

  it.each([
    [`import { mountWorkbench } from '../../packages/${CANVAS_WEB}/src/index';`],
    [`import x from "${CANVAS_WEB}";`],
    [`export * from '@dbm/${CANVAS_WEB}';`],
    [`import '../packages/${CANVAS_WEB}/dist/index.js';`],
    [`const lib = await import('${CANVAS_WEB}');`],
    [`const lib = require("../packages/${CANVAS_WEB}");`],
  ])('detecta o import plantado: %s', (source) => {
    expect(findForbiddenImports('planted.ts', source)).toHaveLength(1);
  });

  it('não acusa imports legítimos nem menções fora de import', () => {
    const ok = [
      `import * as vscode from 'vscode';`,
      `const WEBVIEW_CANVAS_BUNDLE = '${CANVAS_WEB}.js';`,
      `// ver packages/${CANVAS_WEB}`,
    ].join('\n');
    expect(findForbiddenImports('ok.ts', ok)).toEqual([]);
  });

  it('a varredura falha num fixture com import plantado, com mensagem citando a ADR 0012', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'dbm-guard-'));
    tmpDirs.push(dir);
    fs.mkdirSync(path.join(dir, 'webview'));
    fs.writeFileSync(path.join(dir, 'webview', 'bad.ts'), `import { x } from '../../packages/${CANVAS_WEB}/src/x';\n`);
    fs.mkdirSync(path.join(dir, 'node_modules'));
    fs.writeFileSync(path.join(dir, 'node_modules', 'ignored.js'), `require('${CANVAS_WEB}');\n`);

    const violations = scanDirectory(dir);
    expect(violations).toEqual([{ file: path.join('webview', 'bad.ts'), specifier: `../../packages/${CANVAS_WEB}/src/x` }]);
    expect(formatViolations(violations)).toMatch(/ADR 0012/);
  });
});
