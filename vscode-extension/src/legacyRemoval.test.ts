import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const EXT_DIR = join(dirname(fileURLToPath(import.meta.url)), '..');
const DIST_DIR = join(EXT_DIR, 'dist');
const FORBIDDEN_PATTERNS = [/mountWorkbench/, /DbModelingCanvasLib/, /VsCodeTransport/, /canvas-web\.js/];

describe('remoção do componente antigo (ticket 12)', () => {
  it('dist/ não contém canvas-web.js', () => {
    expect(existsSync(join(DIST_DIR, 'canvas-web.js'))).toBe(false);
  });

  it('bundles gerados em dist/ não contêm símbolos do workbench antigo', () => {
    for (const file of ['extension.cjs', 'extension.web.js', 'diagram.js', 'properties.js']) {
      const full = join(DIST_DIR, file);
      if (!existsSync(full)) continue;
      const content = readFileSync(full, 'utf8');
      for (const pattern of FORBIDDEN_PATTERNS) {
        expect(pattern.test(content), `${file} matched ${pattern}`).toBe(false);
      }
    }
  });

  it('package.json não expõe setting para reativar layout antigo e contribui walkthrough nativo', () => {
    const manifest = JSON.parse(readFileSync(join(EXT_DIR, 'package.json'), 'utf8'));
    const props = Object.keys(manifest.contributes.configuration.properties ?? {});
    expect(props.some((k) => /legacy/i.test(k))).toBe(false);
    expect(manifest.contributes.walkthroughs).toHaveLength(1);
    expect(manifest.contributes.walkthroughs[0].id).toBe('dbmodeling.gettingStarted');
  });
});
