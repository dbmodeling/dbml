import { describe, expect, it } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, ELEMENT_KIND, type DiagramToHost } from '../shared/protocol.js';
import { INSPECTOR_ATTR, INSPECTOR_TEXT,
  INSPECTOR_ACTION,
  INSPECTOR_FIELD,
} from './inspector-constants.js';
import { INSPECTOR_TEXT_EN } from './inspector-i18n.js';
import { PropertiesApp, type PropertiesWindow } from './properties.js';
import { FakeDocument, FakeElement } from './test/fakeDom.js';
import { loadRealParser } from './test/loadParser.js';

const SOURCE = 'Table users {\n  id int [pk]\n}\n';

const parser = loadRealParser();
if (!parser) throw new Error('Wasm parser unavailable');

function start(lang: string) {
  const doc = new FakeDocument();
  doc.documentElement.lang = lang;
  const root = doc.createElement('div');
  const posted: DiagramToHost[] = [];
  let onMessage: (event: MessageEvent) => void = () => {};
  const win = { addEventListener: (_type: string, l: (event: MessageEvent) => void) => void (onMessage = l) } as unknown as PropertiesWindow;
  new PropertiesApp(root as unknown as HTMLElement, { postMessage: (m) => void posted.push(m) }, win, parser).start();
  const send = (data: unknown) => onMessage({ data } as MessageEvent);
  return { root: root as FakeElement, posted, send };
}

const state = (selection: { kind: typeof ELEMENT_KIND.TABLE; name: string } | null) => ({
  type: DIAGRAM_EVENT.PROPERTIES_STATE,
  documentId: 'file:///ws/a.dbml',
  version: 1,
  source: SOURCE,
  selection,
});

const byAction = (root: FakeElement, action: string) => root.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_ACTION) === action);

describe('PropertiesApp', () => {
  it('avisa o host que está pronto e mostra o estado vazio enquanto nada está selecionado', () => {
    const app = start('en');
    expect(app.posted).toContainEqual({ command: DIAGRAM_COMMAND.READY });
    expect(app.root.textContent).toContain(INSPECTOR_TEXT_EN.EMPTY_HELP);
    expect(byAction(app.root, INSPECTOR_ACTION.NEW_TABLE)).toHaveLength(1);
  });

  it('properties_state com uma tabela selecionada mostra o formulário da tabela', () => {
    const app = start('en');
    app.send(state({ kind: ELEMENT_KIND.TABLE, name: 'users' }));
    const name = app.root.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_FIELD) === INSPECTOR_FIELD.TABLE_NAME)[0] as unknown as { value: string };
    expect(name.value).toBe('users');
  });

  it('properties_state sem documento volta ao estado vazio', () => {
    const app = start('en');
    app.send(state({ kind: ELEMENT_KIND.TABLE, name: 'users' }));
    app.send({ type: DIAGRAM_EVENT.PROPERTIES_STATE, documentId: null, version: 0, source: '', selection: null });
    expect(app.root.textContent).toContain(INSPECTOR_TEXT_EN.EMPTY_HELP);
  });

  it('o idioma do webview escolhe os textos: pt-BR em português, outros em inglês', () => {
    expect(start('pt-br').root.textContent).toContain(INSPECTOR_TEXT.EMPTY_HELP);
    expect(start('fr').root.textContent).toContain(INSPECTOR_TEXT_EN.EMPTY_HELP);
  });

  it('o botão Add column vira apply_patch para o host', () => {
    const app = start('en');
    app.send(state({ kind: ELEMENT_KIND.TABLE, name: 'users' }));
    byAction(app.root, INSPECTOR_ACTION.ADD_COLUMN)[0].dispatch('click');
    expect(app.posted.find((m) => m.command === DIAGRAM_COMMAND.APPLY_PATCH)).toBeDefined();
  });
});
