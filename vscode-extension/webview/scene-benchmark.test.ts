import { describe, expect, it } from 'vitest';
import { CLS, DATA, NODE_KIND } from './constants.js';
import { DiagramView } from './diagram-view.js';
import { ScenePipeline } from './scene-pipeline.js';
import { FakeDocument, type FakeElement } from './test/fakeDom.js';
import { loadRealParser } from './test/loadParser.js';
import { Viewport } from './viewport.js';

/**
 * Benchmark de esquema grande (design D3: 300 tabelas com pan a 60 fps).
 *
 * Mede no Node, com o Wasm real e um DOM falso: o custo do DOM do navegador (layout/paint) não
 * entra. Por isso o número que vale para o "60 fps" é o do trabalho por passo de pan (culling +
 * transform), que o renderer controla. Se estourar, abrir decisão sobre o plano B (Canvas 2D).
 */
const BENCH_TABLES = 300;
const BENCH_COLUMNS_PER_TABLE = 8;
const BENCH_GROUP_SIZE = 30;
const BENCH_REF_FAN_OUT = 3;
const BENCH_PAN_STEPS = 200;
const BENCH_PAN_STEP_PX = 40;
/** Zoom típico de navegação em esquema grande. */
const BENCH_ZOOM = 0.4;
const BENCH_PAN_LEG_STEPS = 40;
const BENCH_WARMUP_STEPS = 20;
/** Quadro a 60 fps. O passo de pan inteiro (pior caso medido) tem de caber bem abaixo disto. */
const FRAME_BUDGET_MS = 16;
/** Meta de abertura (parse + auto-layout + roteamento + construção do SVG) no perfil do build de teste. */
const INITIAL_RENDER_BUDGET_MS = 2000;
const SIZE = { w: 1400, h: 900 };

function bigSchema(): string {
  const lines: string[] = [];
  for (let g = 0; g < BENCH_TABLES / BENCH_GROUP_SIZE; g++) {
    const members = Array.from({ length: BENCH_GROUP_SIZE }, (_, i) => `t${g * BENCH_GROUP_SIZE + i}`);
    lines.push(`TableGroup g${g} {\n${members.map((m) => `  ${m}`).join('\n')}\n}`);
  }
  for (let t = 0; t < BENCH_TABLES; t++) {
    const cols = ['  id int [pk]', ...Array.from({ length: BENCH_COLUMNS_PER_TABLE - 1 }, (_, c) => `  c${c} varchar(64)`)];
    lines.push(`Table t${t} {\n${cols.join('\n')}\n}`);
  }
  for (let t = BENCH_REF_FAN_OUT; t < BENCH_TABLES; t++) {
    for (let k = 1; k <= BENCH_REF_FAN_OUT - 1; k++) lines.push(`Ref: t${t}.c${k} > t${Math.floor(t / BENCH_REF_FAN_OUT) - k + 1}.id`);
  }
  return lines.join('\n');
}

const parser = loadRealParser();

describe.skipIf(!parser)(`benchmark: ${BENCH_TABLES} tabelas`, () => {
  it(`abre e faz pan dentro das metas (abertura < ${INITIAL_RENDER_BUDGET_MS} ms, passo de pan < ${FRAME_BUDGET_MS} ms)`, () => {
    const source = bigSchema();
    const doc = new FakeDocument();
    const view = new DiagramView(doc as unknown as Document, doc.createElement('w') as never, SIZE, () => {});
    const pipeline = new ScenePipeline(parser!);

    const t0 = performance.now();
    const model = pipeline.compute(source, null);
    const tModel = performance.now();
    view.setScene(model, undefined);
    const initialMs = performance.now() - t0;

    expect(model.tables).toHaveLength(BENCH_TABLES);
    expect(model.edges.length).toBeGreaterThan(BENCH_TABLES);
    const svg = view.element as unknown as FakeElement;
    expect(svg.byClass(CLS.CARD).filter((c) => c.attrs[DATA.KIND] === NODE_KIND.TABLE)).toHaveLength(BENCH_TABLES);

    // Passo de pan = mover a câmera + culling; só uma parte do esquema cabe na janela.
    Object.assign(view.viewport, new Viewport({ zoom: BENCH_ZOOM }));
    // Vai e volta: a câmera sempre fica sobre o diagrama, então cartões entram e saem da vista.
    const pan = (i: number) => {
      const dir = Math.floor(i / BENCH_PAN_LEG_STEPS) % 2 === 0 ? -1 : 1;
      view.viewport.panBy(0, dir * BENCH_PAN_STEP_PX);
      view.renderer.applyViewport(view.viewport, SIZE);
    };
    for (let i = 0; i < BENCH_WARMUP_STEPS; i++) pan(i);
    const steps: number[] = [];
    for (let i = 0; i < BENCH_PAN_STEPS; i++) {
      const s = performance.now();
      pan(i);
      steps.push(performance.now() - s);
    }
    steps.sort((a, b) => a - b);
    const p50 = steps[Math.floor(steps.length / 2)];
    const worst = steps[steps.length - 1];
    const { tables } = view.renderer.stats;

    process.stdout.write(
      `[bench ${BENCH_TABLES} tabelas] modelo ${(tModel - t0).toFixed(0)} ms, abertura total ${initialMs.toFixed(0)} ms, ` +
        `pan p50 ${p50.toFixed(3)} ms, pior ${worst.toFixed(3)} ms, cartões visíveis ${tables.visible}/${tables.total}, mundo ${JSON.stringify(model.bounds)}\n`
    );

    expect(initialMs).toBeLessThan(INITIAL_RENDER_BUDGET_MS);
    expect(p50).toBeLessThan(FRAME_BUDGET_MS);
    expect(worst).toBeLessThan(FRAME_BUDGET_MS);
    // O culling de fato esconde cartões (se não escondesse, o pan não escalaria).
    expect(tables.visible).toBeGreaterThan(0);
    expect(tables.visible).toBeLessThan(tables.total);
  });
});
