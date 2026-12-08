import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import type { DbmParser } from '../scene-types.js';

const EXTENSION_ROOT = fileURLToPath(new URL('../..', import.meta.url));
export const WASM_BUNDLE_PATH = path.join(EXTENSION_ROOT, 'dist', 'dbml-wasm.bundle.js');
export const SAMPLE_DBML_PATH = path.join(EXTENSION_ROOT, '..', 'crates', 'app', 'assets', 'sample.dbml');

/**
 * Carrega o `dbml-wasm.bundle.js` real (o mesmo que o webview usa) num `window` falso.
 * Devolve `undefined` se o bundle ainda não foi gerado (`npm run build`); os testes que
 * dependem dele ficam `skipIf` nesse caso.
 */
export function loadRealParser(): DbmParser | undefined {
  if (!fs.existsSync(WASM_BUNDLE_PATH)) return undefined;
  const win: { DbModelingParser?: DbmParser } = {};
  new Function('window', fs.readFileSync(WASM_BUNDLE_PATH, 'utf8'))(win);
  return win.DbModelingParser;
}
