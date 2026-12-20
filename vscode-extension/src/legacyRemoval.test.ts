import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const EXT_DIR = join(dirname(fileURLToPath(import.meta.url)), '..');
const DIST_DIR = join(EXT_DIR, 'dist');
/** `sync-build.sh --package` grava os `.vsix` aqui. */
const VSIX_DIR = join(EXT_DIR, '..', 'target', 'vsix');
const BUILD_HINT = 'rode `npm run build` em vscode-extension/ (ou ./scripts/sync-build.sh) antes dos testes';
const BUILT_BUNDLES = ['extension.cjs', 'extension.web.js', 'diagram.js', 'properties.js'];
const LEGACY_BUNDLE = 'canvas-web.js';
const FORBIDDEN_PATTERNS = [/mountWorkbench/, /DbModelingCanvasLib/, /VsCodeTransport/, /canvas-web\.js/];

// Fim do diretório central de um zip (EOCD) e cabeçalho de cada entrada dele.
const ZIP_EOCD_SIGNATURE = 0x06054b50;
const ZIP_EOCD_MIN_SIZE = 22;
const ZIP_EOCD_ENTRIES_OFFSET = 10;
const ZIP_EOCD_DIR_OFFSET = 16;
const ZIP_LOCAL_SIGNATURE = 0x04034b50;
const ZIP_LOCAL_HEADER_SIZE = 30;
const ZIP_LOCAL_NAME_LEN_OFFSET = 26;
const ZIP_CENTRAL_SIGNATURE = 0x02014b50;
const ZIP_CENTRAL_HEADER_SIZE = 46;
const ZIP_CENTRAL_NAME_LEN_OFFSET = 28;
const ZIP_CENTRAL_EXTRA_LEN_OFFSET = 30;
const ZIP_CENTRAL_COMMENT_LEN_OFFSET = 32;

/** Nomes das entradas de um zip (`.vsix`), lidos do diretório central; sem dependência nova. */
function listZipEntries(zip: Buffer): string[] {
  let eocd = zip.length - ZIP_EOCD_MIN_SIZE;
  while (eocd >= 0 && zip.readUInt32LE(eocd) !== ZIP_EOCD_SIGNATURE) eocd--;
  if (eocd < 0) throw new Error('arquivo não é um zip (EOCD ausente)');
  const count = zip.readUInt16LE(eocd + ZIP_EOCD_ENTRIES_OFFSET);
  let offset = zip.readUInt32LE(eocd + ZIP_EOCD_DIR_OFFSET);
  const names: string[] = [];
  for (let i = 0; i < count; i++) {
    if (zip.readUInt32LE(offset) !== ZIP_CENTRAL_SIGNATURE) throw new Error('diretório central do zip corrompido');
    const nameLen = zip.readUInt16LE(offset + ZIP_CENTRAL_NAME_LEN_OFFSET);
    const extraLen = zip.readUInt16LE(offset + ZIP_CENTRAL_EXTRA_LEN_OFFSET);
    const commentLen = zip.readUInt16LE(offset + ZIP_CENTRAL_COMMENT_LEN_OFFSET);
    names.push(zip.toString('utf8', offset + ZIP_CENTRAL_HEADER_SIZE, offset + ZIP_CENTRAL_HEADER_SIZE + nameLen));
    offset += ZIP_CENTRAL_HEADER_SIZE + nameLen + extraLen + commentLen;
  }
  return names;
}

const vsixFiles = existsSync(VSIX_DIR) ? readdirSync(VSIX_DIR).filter((f) => f.endsWith('.vsix')) : [];

describe('remoção do componente antigo (ticket 12)', () => {
  it('há build em dist/ (sem ele os testes abaixo não verificariam nada)', () => {
    const missing = BUILT_BUNDLES.filter((file) => !existsSync(join(DIST_DIR, file)));
    expect(missing, `faltam bundles em dist/: ${BUILD_HINT}`).toEqual([]);
  });

  it('dist/ não contém canvas-web.js', () => {
    expect(existsSync(join(DIST_DIR, LEGACY_BUNDLE))).toBe(false);
  });

  it('bundles gerados em dist/ não contêm símbolos do workbench antigo', () => {
    for (const file of BUILT_BUNDLES) {
      const full = join(DIST_DIR, file);
      expect(existsSync(full), `${file} ausente: ${BUILD_HINT}`).toBe(true);
      const content = readFileSync(full, 'utf8');
      for (const pattern of FORBIDDEN_PATTERNS) {
        expect(pattern.test(content), `${file} matched ${pattern}`).toBe(false);
      }
    }
  });

  // Só vale quando `sync-build.sh --package` (ou `package-vsix.sh`) gerou um `.vsix` em target/vsix/.
  it.skipIf(vsixFiles.length === 0)('os .vsix em target/vsix/ não levam canvas-web.js nem fontes (.ts) e levam o dbml', () => {
    for (const file of vsixFiles) {
      const entries = listZipEntries(readFileSync(join(VSIX_DIR, file)));
      expect(entries.filter((e) => e.endsWith(LEGACY_BUNDLE)), file).toEqual([]);
      expect(entries.filter((e) => e.endsWith('.ts')), file).toEqual([]);
      expect(entries.some((e) => /^extension\/bin\/[^/]+\/dbml(\.exe)?$/.test(e)), `${file}: falta bin/<alvo>/dbml`).toBe(true);
      expect(entries, file).toContain('extension/dist/diagram.js');
    }
  });

  it('listZipEntries lê o diretório central de um zip', () => {
    // Zip mínimo com uma entrada vazia "a.txt": cabeçalho local + diretório central + EOCD.
    const name = Buffer.from('a.txt');
    const local = Buffer.alloc(ZIP_LOCAL_HEADER_SIZE + name.length);
    local.writeUInt32LE(ZIP_LOCAL_SIGNATURE, 0);
    local.writeUInt16LE(name.length, ZIP_LOCAL_NAME_LEN_OFFSET);
    name.copy(local, ZIP_LOCAL_HEADER_SIZE);
    const central = Buffer.alloc(ZIP_CENTRAL_HEADER_SIZE + name.length);
    central.writeUInt32LE(ZIP_CENTRAL_SIGNATURE, 0);
    central.writeUInt16LE(name.length, ZIP_CENTRAL_NAME_LEN_OFFSET);
    name.copy(central, ZIP_CENTRAL_HEADER_SIZE);
    const eocd = Buffer.alloc(ZIP_EOCD_MIN_SIZE);
    eocd.writeUInt32LE(ZIP_EOCD_SIGNATURE, 0);
    eocd.writeUInt16LE(1, ZIP_EOCD_ENTRIES_OFFSET);
    eocd.writeUInt32LE(local.length, ZIP_EOCD_DIR_OFFSET);
    expect(listZipEntries(Buffer.concat([local, central, eocd]))).toEqual(['a.txt']);
    expect(() => listZipEntries(Buffer.from('não é zip'.padEnd(ZIP_EOCD_MIN_SIZE)))).toThrow();
  });

  it('package.json não expõe setting para reativar layout antigo e contribui walkthrough nativo', () => {
    const manifest = JSON.parse(readFileSync(join(EXT_DIR, 'package.json'), 'utf8'));
    const props = Object.keys(manifest.contributes.configuration.properties ?? {});
    expect(props.some((k) => /legacy/i.test(k))).toBe(false);
    expect(manifest.contributes.walkthroughs).toHaveLength(1);
    expect(manifest.contributes.walkthroughs[0].id).toBe('dbmodeling.gettingStarted');
  });
});
