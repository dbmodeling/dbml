import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const WEBVIEW_DIR = join(dirname(fileURLToPath(import.meta.url)), '..', 'webview');
const SOURCE_EXT = /\.(ts|css)$/;
const TEST_FILE = /\.test\.ts$/;
/** Pasta de dublês de teste (`webview/test/`): dados falsos, fora do bundle. */
const TEST_HELPERS_DIR = 'test';
/**
 * Módulos autorizados a ter cor literal. Vazio de propósito: a paleta das tabelas vem do wasm
 * (`table_colors`) em runtime e as demais cores vêm de `--vscode-*`.
 */
const PALETTE_ALLOWLIST: readonly string[] = [];
const HEX_COLOR = /#[0-9a-fA-F]{3,8}\b/;
const FUNCTIONAL_COLOR = /\b(?:rgba?|hsla?)\(/i;

export function findLiteralColors(source: string): string[] {
  return source
    .split('\n')
    .flatMap((line, index) => (HEX_COLOR.test(line) || FUNCTIONAL_COLOR.test(line) ? [`${index + 1}: ${line.trim()}`] : []));
}

function listSources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === TEST_HELPERS_DIR ? [] : listSources(full);
    return SOURCE_EXT.test(entry.name) && !TEST_FILE.test(entry.name) ? [full] : [];
  });
}

describe('findLiteralColors', () => {
  it('detecta hex e funções de cor', () => {
    expect(findLiteralColors(`a { color: #${'ff00aa'}; }`)).toHaveLength(1);
    expect(findLiteralColors(`a { color: ${'rgb'}(1, 2, 3); }`)).toHaveLength(1);
    expect(findLiteralColors(`a { color: ${'rgba'}(1, 2, 3, .5); }`)).toHaveLength(1);
  });

  it('ignora var(--vscode-*) e ids/âncoras que não são cor', () => {
    expect(findLiteralColors('a { color: var(--vscode-foreground); }')).toEqual([]);
    expect(findLiteralColors('el.id = "app"; // ver issue #12 de novo')).toEqual([]);
  });
});

describe('webview sem cor literal', () => {
  it('nenhum .ts/.css de webview/ (fora do módulo de paleta) tem #rrggbb, rgb( ou hsl(', () => {
    const offenders = listSources(WEBVIEW_DIR)
      .filter((file) => !PALETTE_ALLOWLIST.includes(relative(WEBVIEW_DIR, file)))
      .flatMap((file) => findLiteralColors(readFileSync(file, 'utf8')).map((hit) => `${relative(WEBVIEW_DIR, file)}:${hit}`));
    expect(offenders).toEqual([]);
  });
});
