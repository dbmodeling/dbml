import * as fs from 'node:fs';
import { describe, expect, it } from 'vitest';
import { CLS, DATA, NODE_KIND } from './constants.js';
import { DiagramView } from './diagram-view.js';
import { ScenePipeline } from './scene-pipeline.js';
import { FakeDocument, type FakeElement } from './test/fakeDom.js';
import { loadRealParser, SAMPLE_DBML_PATH, SAMPLE_GROUPS, SAMPLE_TABLES } from './test/loadParser.js';
import { Viewport } from './viewport.js';

const parser = loadRealParser();
const SIZE = { w: 1200, h: 800 };

function draw(source: string, layout: unknown) {
  const doc = new FakeDocument();
  const win = doc.createElement('window');
  const pipeline = new ScenePipeline(parser!);
  const view = new DiagramView(doc as unknown as Document, win as never, SIZE, () => {});
  view.setScene(pipeline.compute(source, layout), undefined);
  return { view, svg: view.element as unknown as FakeElement, pipeline };
}

describe.skipIf(!parser)('núcleo Wasm real: sample.dbml (estrutura da tela 1 do protótipo)', () => {
  const source = fs.readFileSync(SAMPLE_DBML_PATH, 'utf8');
  const layout = JSON.parse(fs.readFileSync(`${SAMPLE_DBML_PATH}.layout.json`, 'utf8'));

  it('desenha todas as tabelas e grupos do exemplo e as relações, cada cartão com rótulo acessível', () => {
    const { svg } = draw(source, layout);
    const tables = svg.byClass(CLS.CARD).filter((c) => c.attrs[DATA.KIND] === NODE_KIND.TABLE);
    expect(tables.map((t) => t.attrs[DATA.NAME]).sort()).toEqual([...SAMPLE_TABLES]);
    expect(tables.find((t) => t.attrs[DATA.NAME] === 'users')!.attrs['aria-label']).toBe('Tabela users, 5 colunas');
    expect(svg.byClass(CLS.GROUP).map((g) => g.attrs[DATA.NAME]).sort()).toEqual([...SAMPLE_GROUPS]);
    expect(svg.byClass(CLS.EDGE).length).toBeGreaterThan(0);
    for (const edge of svg.byClass(CLS.EDGE)) expect(edge.findAll((e) => e.tag === 'path')[0].attrs.d).toMatch(/^M /);
  });

  it('cabeçalho do cartão usa o headercolor do DBML; sem ele, a paleta do núcleo', () => {
    const { svg } = draw(source, layout);
    const fillOf = (name: string) =>
      svg.byClass(CLS.CARD).find((c) => c.attrs[DATA.NAME] === name)!.byClass(CLS.CARD_STRIPE)[0].attrs.fill;
    expect(fillOf('users')).toBe('#9e87e0');
    // `orders` pertence ao grupo `sales`: sem headercolor, herda a cor do grupo.
    expect(fillOf('orders')).toBe('#5e9ae7');
  });

  it('tabela solta, sem cor, usa uma cor da paleta do núcleo', () => {
    const { svg } = draw('Table solo {\n  id int [pk]\n}', null);
    const fill = svg.byClass(CLS.CARD_STRIPE)[0].attrs.fill;
    expect(parser!.table_colors()).toContain(fill);
  });

  it('PK e FK aparecem como marcadores nas linhas', () => {
    const { svg } = draw(source, layout);
    const orders = svg.byClass(CLS.CARD).find((c) => c.attrs[DATA.NAME] === 'orders')!;
    const marks = orders.byClass(CLS.ROW_MARK).map((m) => m.textContent);
    expect(marks).toContain('PK');
    expect(marks).toContain('FK');
  });

  it('posições do sidecar valem; sem sidecar o núcleo faz o auto-layout', () => {
    const saved = draw(source, layout).svg.byClass(CLS.CARD).find((c) => c.attrs[DATA.NAME] === 'users')!;
    expect(saved.attrs.transform).toBe(`translate(${layout.tables.users.x}, ${layout.tables.users.y})`);
    const auto = draw(source, null).svg.byClass(CLS.CARD);
    const spots = new Set(auto.filter((c) => c.attrs[DATA.KIND] === NODE_KIND.TABLE).map((c) => c.attrs.transform));
    expect(spots.size).toBe(SAMPLE_TABLES.length);
  });

  it('abrir sem viewport salvo enquadra o diagrama na janela', () => {
    const { view } = draw(source, null);
    const b = view.viewport;
    expect(b.zoom).toBeLessThanOrEqual(1);
    expect(b.worldToScreen({ x: 0, y: 0 }).x).toBeGreaterThanOrEqual(0);
  });

  it('texto vazio ou inválido não quebra o desenho', () => {
    expect(() => draw('', null)).not.toThrow();
    expect(() => draw('Table {{{ not dbml', null)).not.toThrow();
  });

  it('o viewport salvo é respeitado', () => {
    const doc = new FakeDocument();
    const view = new DiagramView(doc as unknown as Document, doc.createElement('w') as never, SIZE, () => {});
    view.setScene(new ScenePipeline(parser!).compute(source, layout), new Viewport({ zoom: 0.5, panX: 1, panY: 2 }));
    expect(view.viewport).toMatchObject({ zoom: 0.5, panX: 1, panY: 2 });
  });
});
