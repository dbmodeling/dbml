import * as fs from 'node:fs';
import { describe, expect, it, vi } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, EXPORT_ENCODING, EXPORT_IMAGE_FORMAT, type DocumentSnapshot } from '../shared/protocol.js';
import { CLS, EXPORT_ERROR, EXPORT_IMAGE, EXPORT_THEME_FALLBACK, SVG_NS } from './constants.js';
import { buildExportSvg, exportDiagramImage, type ExportEnv } from './export.js';
import { DiagramApp } from './main.js';
import { ScenePipeline } from './scene-pipeline.js';
import { FakeDocument, fakeRoot } from './test/fakeDom.js';
import { fakeParser } from './test/fakeParser.js';
import { loadRealParser, SAMPLE_DBML_PATH, SAMPLE_GROUPS, SAMPLE_TABLES } from './test/loadParser.js';
import { THEME_VAR } from './styles.js';

const THEME: Record<string, string> = {
  [THEME_VAR.CANVAS_BG]: '#101820',
  [THEME_VAR.CARD_BG]: '#223344',
  [THEME_VAR.FG]: '#eeeeee',
  [THEME_VAR.FONT_UI]: 'Inter, "Segoe UI"',
};

function env(overrides: Partial<ExportEnv> = {}): ExportEnv {
  return {
    doc: new FakeDocument() as unknown as Document,
    cssVar: (name) => THEME[name] ?? '',
    rasterize: async () => 'UE5H',
    ...overrides,
  };
}

const SOURCE = 'Table users {}\nTable orders {}\nTable products {}';
const modelOf = (source = SOURCE) => new ScenePipeline(fakeParser().parser).compute(source, null);
const count = (text: string, needle: string) => text.split(needle).length - 1;

/** Confere o aninhamento das tags (não há parser XML na extensão). */
function assertBalanced(xml: string): void {
  const stack: string[] = [];
  for (const [token, closing, name] of Array.from(xml.matchAll(/<(\/?)([\w-]+)[^>]*>/g), (m) => [m[0], m[1], m[2]] as const)) {
    if (token.endsWith('/>')) continue;
    if (closing) expect(stack.pop(), token).toBe(name);
    else stack.push(name);
  }
  expect(stack).toEqual([]);
}

describe('buildExportSvg', () => {
  it('gera um SVG autônomo com todos os cartões, sem recorte de viewport', () => {
    const { svg, width, height } = buildExportSvg(modelOf(), env());

    expect(svg.startsWith(EXPORT_IMAGE.XML_PROLOG)).toBe(true);
    expect(svg).toContain(`xmlns="${SVG_NS}"`);
    expect(count(svg, `class="${CLS.CARD}"`)).toBe(3);
    for (const name of ['users', 'orders', 'products']) expect(svg).toContain(`>${name}<`);
    expect(svg).not.toContain('display');
    expect(svg).not.toContain('transform: ');
    expect(width).toBeGreaterThan(2 * EXPORT_IMAGE.PADDING_PX);
    expect(svg).toContain(`width="${width}" height="${height}"`);
    assertBalanced(svg);
  });

  it('o viewBox abrange os cartões mais a margem', () => {
    const model = modelOf();
    const { svg } = buildExportSvg(model, env());
    const b = model.bounds!;
    const pad = EXPORT_IMAGE.PADDING_PX;
    expect(svg).toContain(`viewBox="${b.x - pad} ${b.y - pad} ${b.w + 2 * pad} ${b.h + 2 * pad}"`);
  });

  it('troca as variáveis --dbm-* pelas cores resolvidas do tema (o arquivo vale fora do VS Code)', () => {
    const { svg } = buildExportSvg(modelOf(), env());
    expect(svg).not.toContain('var(');
    expect(svg).toContain('fill: #223344');
    expect(svg).toContain('fill: #eeeeee');
    expect(svg).toContain('fill="#101820"');
    expect(svg).toContain('font-family: Inter, &quot;Segoe UI&quot;');
  });

  it('variável sem valor usa o fallback nomeado', () => {
    const { svg } = buildExportSvg(modelOf(), env({ cssVar: () => '' }));
    expect(svg).toContain(`fill="${EXPORT_THEME_FALLBACK[THEME_VAR.CANVAS_BG]}"`);
    expect(svg).not.toContain('var(');
  });

  it('escapa texto e atributos (nome de tabela com <, & e aspas)', () => {
    const fake = fakeParser();
    const parser = fake.parser;
    const pipeline = new ScenePipeline(parser);
    const model = pipeline.compute('Table users {}', null);
    model.tables[0].label = 'Tabela "a" & <b>';
    const { svg } = buildExportSvg(model, env());
    expect(svg).toContain('aria-label="Tabela &quot;a&quot; &amp; &lt;b&gt;"');
    assertBalanced(svg);
  });

  it('esquema vazio ainda gera um SVG válido', () => {
    const { svg, width } = buildExportSvg(modelOf('// nada'), env());
    expect(width).toBe(2 * EXPORT_IMAGE.PADDING_PX);
    assertBalanced(svg);
  });
});

describe('exportDiagramImage', () => {
  it('SVG: devolve o texto, sem rasterizar', async () => {
    const rasterize = vi.fn();
    const body = await exportDiagramImage(EXPORT_IMAGE_FORMAT.SVG, modelOf(), env({ rasterize }));
    expect(body).toMatchObject({ format: 'svg', encoding: EXPORT_ENCODING.TEXT });
    expect('data' in body && body.data.startsWith('<?xml')).toBe(true);
    expect(rasterize).not.toHaveBeenCalled();
  });

  it.each([EXPORT_IMAGE_FORMAT.PNG, EXPORT_IMAGE_FORMAT.JPEG])('%s: rasteriza o mesmo SVG no tamanho dele e devolve base64', async (format) => {
    const rasterize = vi.fn(async () => 'QUJD');
    const body = await exportDiagramImage(format, modelOf(), env({ rasterize }));
    expect(body).toEqual({ format, encoding: EXPORT_ENCODING.BASE64, data: 'QUJD' });
    const [svg, size, asked] = rasterize.mock.calls[0] as unknown as [string, { w: number; h: number }, string];
    expect(svg).toContain('<svg');
    expect(size.w).toBeGreaterThan(0);
    expect(asked).toBe(format);
  });

  it('falhas viram `error` no corpo (nunca lançam)', async () => {
    const failing = env({ rasterize: async () => Promise.reject(new Error('canvas tainted')) });
    expect(await exportDiagramImage(EXPORT_IMAGE_FORMAT.PNG, modelOf(), failing)).toEqual({ format: 'png', error: 'canvas tainted' });
    expect(await exportDiagramImage(EXPORT_IMAGE_FORMAT.PNG, undefined, env())).toEqual({ format: 'png', error: EXPORT_ERROR.NO_SCENE });
    expect(await exportDiagramImage(EXPORT_IMAGE_FORMAT.PNG, modelOf(), env({ rasterize: async () => '' }))).toEqual({
      format: 'png',
      error: EXPORT_ERROR.EMPTY_IMAGE,
    });
  });
});

describe('DiagramApp: export_request -> export_data', () => {
  const snapshot: DocumentSnapshot = {
    documentId: 'file:///a.dbml',
    version: 1,
    saved: true,
    title: 'a.dbml',
    source: SOURCE,
    layout: null,
  };

  function setup(exportEnv: ExportEnv) {
    const root = fakeRoot(1000, 600);
    const listeners = new Map<string, Array<(ev: unknown) => void>>();
    const win = { addEventListener: (type: string, cb: (ev: unknown) => void) => listeners.set(type, [...(listeners.get(type) ?? []), cb]) };
    const host = { postMessage: vi.fn() };
    const app = new DiagramApp(root as never, host, win as never, fakeParser().parser, exportEnv);
    app.start();
    const dispatch = (data: unknown) => (listeners.get('message') ?? []).forEach((l) => l({ data }));
    /** Respostas `export_data` (o diagrama também posta ready/outline/status, que aqui não interessam). */
    const exportReplies = () =>
      host.postMessage.mock.calls.map(([m]) => m).filter((m) => m?.command === DIAGRAM_COMMAND.EXPORT_DATA);
    return { host, dispatch, exportReplies };
  }

  it('responde ao pedido de PNG com o mesmo id e a imagem em base64', async () => {
    const { dispatch, exportReplies } = setup(env({ rasterize: async () => 'UE5H' }));
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });
    dispatch({ type: DIAGRAM_EVENT.EXPORT_REQUEST, id: 7, format: 'png' });
    await vi.waitFor(() => expect(exportReplies()).toHaveLength(1));

    expect(exportReplies()[0]).toEqual({
      command: DIAGRAM_COMMAND.EXPORT_DATA,
      id: 7,
      format: 'png',
      encoding: EXPORT_ENCODING.BASE64,
      data: 'UE5H',
    });
  });

  it('SVG: o host recebe o texto com todos os cartões', async () => {
    const { dispatch, exportReplies } = setup(env());
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });
    dispatch({ type: DIAGRAM_EVENT.EXPORT_REQUEST, id: 8, format: 'svg' });
    await vi.waitFor(() => expect(exportReplies()).toHaveLength(1));

    const reply = exportReplies()[0];
    expect(reply).toMatchObject({ command: DIAGRAM_COMMAND.EXPORT_DATA, id: 8, format: 'svg', encoding: EXPORT_ENCODING.TEXT });
    expect(count(reply.data, `class="${CLS.CARD}"`)).toBe(3);
  });

  it('antes do primeiro init, responde com erro em vez de ficar sem resposta', async () => {
    const { dispatch, exportReplies } = setup(env());
    dispatch({ type: DIAGRAM_EVENT.EXPORT_REQUEST, id: 9, format: 'jpeg' });
    await vi.waitFor(() => expect(exportReplies()).toHaveLength(1));
    expect(exportReplies()[0]).toEqual({
      command: DIAGRAM_COMMAND.EXPORT_DATA,
      id: 9,
      format: 'jpeg',
      error: EXPORT_ERROR.NO_SCENE,
    });
  });

  it('pedido malformado é ignorado', async () => {
    const { dispatch, exportReplies } = setup(env());
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });
    dispatch({ type: DIAGRAM_EVENT.EXPORT_REQUEST, id: 'x', format: 'png' });
    dispatch({ type: DIAGRAM_EVENT.EXPORT_REQUEST, id: 1, format: 'gif' });
    await Promise.resolve();
    expect(exportReplies()).toHaveLength(0);
  });
});

const realParser = loadRealParser();

describe.skipIf(!realParser)('núcleo Wasm real: SVG exportado de sample.dbml', () => {
  it('contém todos os cartões e grupos do esquema, sem variáveis CSS soltas', () => {
    const source = fs.readFileSync(SAMPLE_DBML_PATH, 'utf8');
    const layout = JSON.parse(fs.readFileSync(`${SAMPLE_DBML_PATH}.layout.json`, 'utf8'));
    const model = new ScenePipeline(realParser!).compute(source, layout);
    const { svg } = buildExportSvg(model, env());

    expect(count(svg, `class="${CLS.CARD}"`)).toBe(SAMPLE_TABLES.length);
    for (const name of SAMPLE_TABLES) expect(svg).toContain(`data-name="${name}"`);
    expect(count(svg, `class="${CLS.GROUP}"`)).toBe(SAMPLE_GROUPS.length);
    expect(count(svg, `class="${CLS.EDGE}"`)).toBeGreaterThan(0);
    expect(svg).not.toContain('var(');
    assertBalanced(svg);
  });
});
