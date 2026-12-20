import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
  AGENT_VIEW_ID,
  COMMAND_ID,
  CONTEXT_KEY,
  DEFAULT_EDITOR_CONFIG,
  DEFAULT_EDITOR_MODE,
  DIAGRAM_ACTION_COMMAND,
  NATIVE_FLOW_COMMAND,
  SAVED_CONNECTION_COMMAND,
  TREE_COMMAND,
  TREE_CONTEXT_VALUE,
  VIEW_ID,
  WHEN_CLAUSE,
} from './constants.js';

const manifest = JSON.parse(readFileSync(fileURLToPath(new URL('../package.json', import.meta.url)), 'utf-8'));

describe('manifesto da extensão', () => {
  it('não ativa em toda janela (sem onStartupFinished nem eventos implícitos)', () => {
    const events: string[] = manifest.activationEvents ?? [];
    expect(events).not.toContain('onStartupFinished');
    expect(events.some((e) => /^(onCommand|onView|onLanguage|onCustomEditor):/.test(e))).toBe(false);
    expect(events.includes('*')).toBe(false);
  });

  it('o editor customizado não assume todo .dbml (priority option)', () => {
    expect(manifest.contributes.customEditors[0].priority).toBe('option');
  });

  it('expõe dbmodeling.defaultEditor (text|canvas|both) com padrão both (texto + diagrama), só no nível do usuário', () => {
    const prop = manifest.contributes.configuration.properties[DEFAULT_EDITOR_CONFIG.FULL_KEY];
    expect(prop.enum).toEqual(Object.values(DEFAULT_EDITOR_MODE));
    expect(prop.enumDescriptions).toHaveLength(prop.enum.length);
    expect(prop.default).toBe(DEFAULT_EDITOR_MODE.BOTH);
    expect(prop.scope).toBe('application');
  });

  it('há botão na barra de título para abrir o canvas', () => {
    const item = manifest.contributes.menus['editor/title'].find((m: { command: string }) => m.command === 'dbmodeling.openCanvas');
    expect(item?.when).toContain('.dbml');
  });

  it('registra "Abrir DBML ao lado" e o zoom, com títulos em package.nls*.json', () => {
    const read = (file: string) => JSON.parse(readFileSync(fileURLToPath(new URL(`../${file}`, import.meta.url)), 'utf-8'));
    const nls = read('package.nls.json');
    const nlsPt = read('package.nls.pt-br.json');
    for (const id of ['dbmodeling.openTextBeside', 'dbmodeling.setZoom']) {
      const command = manifest.contributes.commands.find((c: { command: string }) => c.command === id);
      expect(command, id).toBeDefined();
      const key = String(command.title).replace(/^%|%$/g, '');
      expect(nls[key]).toBeTruthy();
      expect(nlsPt[key]).toBeTruthy();
    }
    expect(nlsPt['command.openTextBeside.title']).toBe('Abrir DBML ao lado');
  });

  it('tem metadados de repositório e o empacotamento não suprime o aviso do vsce', () => {
    expect(manifest.repository.url).toBe('https://github.com/dbmodeling/dbml.git');
    expect(manifest.bugs.url).toMatch(/^https:\/\/github\.com\/dbmodeling\/dbml\/issues/);
    expect(manifest.homepage).toMatch(/^https:\/\/github\.com\/dbmodeling\/dbml/);
    expect(manifest.scripts.package).not.toContain('--allow-missing-repository');
  });

  it('declara suporte limitado a workspaces virtuais e entrada para o extension host web', () => {
    expect(manifest.capabilities.virtualWorkspaces.supported).toBe('limited');
    expect(manifest.browser).toBe('./dist/extension.web.js');
    expect(manifest.main).toBe('./dist/extension.cjs');
  });

  describe('views nativas (ticket 07)', () => {
    const views: Array<{ id: string; name: string; icon?: string }> = manifest.contributes.views['dbmodeling-sidebar'];
    const nls = (file: string): Record<string, string> =>
      JSON.parse(readFileSync(fileURLToPath(new URL(`../${file}`, import.meta.url)), 'utf-8'));

    it('ordem Schema, Relationships, Problems, Connections, Participantes e Agente, com os ids das constantes', () => {
      expect(views.map((v) => v.id)).toEqual([
        VIEW_ID.SCHEMA,
        VIEW_ID.RELATIONSHIPS,
        VIEW_ID.PROBLEMS,
        VIEW_ID.CONNECTIONS,
        VIEW_ID.PARTICIPANTS,
        AGENT_VIEW_ID,
      ]);
    });

    it('a antiga view Files saiu do container e do manifesto (id, welcome, menus e comando de atualizar)', () => {
      const text = JSON.stringify(manifest);
      expect(text).not.toContain('dbmodeling.workspaceView');
      expect(text).not.toContain('dbmodeling.refresh');
      expect(text).not.toContain('view.files.name');
    });

    it('Problems e Connections têm welcome (com e sem diagrama; sem conexões, com o link de conectar)', () => {
      const welcomes: Array<{ view: string; contents: string; when?: string }> = manifest.contributes.viewsWelcome;
      const text = (view: string): string[] =>
        welcomes.filter((w) => w.view === view).map((w) => nls('package.nls.json')[w.contents.replace(/%/g, '')]);
      expect(text(VIEW_ID.PROBLEMS)).toHaveLength(2);
      expect(welcomes.filter((w) => w.view === VIEW_ID.PROBLEMS).map((w) => w.when)).toEqual([
        `!${CONTEXT_KEY.DIAGRAM_ACTIVE}`,
        CONTEXT_KEY.DIAGRAM_ACTIVE,
      ]);
      const [connections] = text(VIEW_ID.CONNECTIONS);
      expect(connections).toContain(`command:${NATIVE_FLOW_COMMAND.CONNECT_DATABASE}`);
    });

    it('Connections: "+" nova conexão, novo grupo e conectar a… no título; ações de item e grupo no menu de contexto', () => {
      const title = manifest.contributes.menus['view/title'].filter((m: { when: string }) => m.when.includes(VIEW_ID.CONNECTIONS));
      expect(title.map((m: { command: string }) => m.command)).toEqual([
        SAVED_CONNECTION_COMMAND.NEW_CONNECTION,
        SAVED_CONNECTION_COMMAND.NEW_GROUP,
        SAVED_CONNECTION_COMMAND.CONNECT_TO_SAVED,
      ]);
      const item = manifest.contributes.menus['view/item/context'].filter((m: { when: string }) => m.when.includes(VIEW_ID.CONNECTIONS));
      const inline = item.filter((m: { group?: string }) => m.group?.startsWith('inline'));
      expect(inline.map((m: { command: string }) => m.command)).toEqual([
        NATIVE_FLOW_COMMAND.CONNECT_DATABASE,
        SAVED_CONNECTION_COMMAND.DELETE_CONNECTION,
      ]);
      for (const m of inline) {
        expect(m.when).toContain(`viewItem == ${TREE_CONTEXT_VALUE.CONNECTION}`);
      }
      expect(item.map((m: { command: string }) => m.command)).toEqual(
        expect.arrayContaining([
          SAVED_CONNECTION_COMMAND.EDIT_CONNECTION,
          SAVED_CONNECTION_COMMAND.RENAME_CONNECTION,
          SAVED_CONNECTION_COMMAND.MOVE_TO_GROUP,
          SAVED_CONNECTION_COMMAND.DUPLICATE_CONNECTION,
          SAVED_CONNECTION_COMMAND.COPY_CONNECTION_STRING,
          SAVED_CONNECTION_COMMAND.RENAME_GROUP,
          SAVED_CONNECTION_COMMAND.DELETE_GROUP,
        ])
      );
    });

    it('toda view tem ícone codicon', () => {
      for (const v of views) expect(v.icon, v.id).toMatch(/^\$\([a-z-]+\)$/);
    });

    it('Schema tem welcome sem diagrama com os links de abrir, novo esquema e ver exemplo', () => {
      const welcome = manifest.contributes.viewsWelcome.find(
        (w: { view: string; when?: string }) => w.view === VIEW_ID.SCHEMA && w.when === `!${CONTEXT_KEY.DIAGRAM_ACTIVE}`
      );
      expect(welcome).toBeDefined();
      const en = nls('package.nls.json')[String(welcome.contents).replace(/%/g, '')];
      expect(en).toContain('command:dbmodeling.openWorkbench');
      expect(en).toContain('command:dbmodeling.newFile');
      expect(en).toContain(`command:${COMMAND_ID.OPEN_SAMPLE}`);
    });

    it('as ações da view Schema existem como comandos e aparecem no título da view', () => {
      const ids = manifest.contributes.commands.map((c: { command: string }) => c.command);
      expect(ids).toEqual(expect.arrayContaining([TREE_COMMAND.NEW_TABLE, TREE_COMMAND.FILTER_SCHEMA, COMMAND_ID.OPEN_SAMPLE]));
      const inTitle = manifest.contributes.menus['view/title']
        .filter((m: { when: string }) => m.when.includes(VIEW_ID.SCHEMA))
        .map((m: { command: string }) => m.command);
      expect(inTitle).toEqual(expect.arrayContaining([TREE_COMMAND.NEW_TABLE, TREE_COMMAND.FILTER_SCHEMA, COMMAND_ID.OPEN_SAMPLE]));
    });

    it('todo %chave% do manifesto existe em package.nls.json e package.nls.pt-br.json', () => {
      const keys = [...JSON.stringify(manifest).matchAll(/"%([^%"]+)%"/g)].map((m) => m[1]);
      expect(keys.length).toBeGreaterThan(0);
      for (const file of ['package.nls.json', 'package.nls.pt-br.json']) {
        const dict = nls(file);
        for (const key of keys) expect(dict[key], `${file}: ${key}`).toBeTruthy();
      }
    });
  });

  it('a view Properties fica na Secondary Sidebar, em container próprio', () => {
    const containers = manifest.contributes.viewsContainers;
    const container = containers.secondarySidebar?.find((c: { id: string }) => manifest.contributes.views[c.id]);
    expect(container, 'container na secondarySidebar com views').toBeDefined();
    const view = manifest.contributes.views[container.id].find((v: { id: string }) => v.id === VIEW_ID.PROPERTIES);
    expect(view?.type).toBe('webview');
    expect(containers.panel ?? []).toHaveLength(0);
  });

  it('a versão mínima do VS Code suporta viewsContainers.secondarySidebar (>= 1.106)', () => {
    const [major, minor] = String(manifest.engines.vscode).replace(/^[^\d]*/, '').split('.').map(Number);
    expect(major > 1 || minor >= 106).toBe(true);
  });

  describe('editor/title do diagrama (ticket C)', () => {
    const items: Array<{ command: string; when: string; group: string }> = manifest.contributes.menus['editor/title'];
    const order = (group: string): number => Number(group.split('@')[1]);

    it('os ícones visíveis, nessa ordem: DBML ao lado, ajustar, exportar imagem, Properties', () => {
      const visible = items
        .filter((m) => m.when === WHEN_CLAUSE.ACTIVE_DIAGRAM_EDITOR && m.group.startsWith('navigation'))
        .sort((a, b) => order(a.group) - order(b.group))
        .map((m) => m.command);
      expect(visible).toEqual([
        COMMAND_ID.OPEN_TEXT_BESIDE,
        DIAGRAM_ACTION_COMMAND.ZOOM_FIT,
        NATIVE_FLOW_COMMAND.EXPORT_IMAGE,
        COMMAND_ID.OPEN_PROPERTIES,
      ]);
    });

    it('o resto fica no menu "…" (grupos fora de navigation), só no editor de diagrama', () => {
      const overflow = items.filter((m) => !m.group.startsWith('navigation'));
      expect(overflow.length).toBeGreaterThan(0);
      for (const m of overflow) expect(m.when, m.command).toBe(WHEN_CLAUSE.ACTIVE_DIAGRAM_EDITOR);
    });

    it('"Abrir no canvas" é só para o texto do .dbml: não aparece no diagrama (onde já se está)', () => {
      const open = items.find((m) => m.command === COMMAND_ID.OPEN_CANVAS)!;
      expect(open.when).toContain(WHEN_CLAUSE.DBML_RESOURCE);
      expect(open.when).toContain('activeCustomEditorId != dbmodeling.editor');
    });

    it('Abrir DBML ao lado usa o ícone {} (json)', () => {
      const command = manifest.contributes.commands.find((c: { command: string }) => c.command === COMMAND_ID.OPEN_TEXT_BESIDE);
      expect(command.icon).toBe('$(json)');
    });
  });

  it('a versão mínima do VS Code suporta eventos de ativação implícitos (>= 1.74)', () => {
    const [major, minor] = String(manifest.engines.vscode).replace(/^[^\d]*/, '').split('.').map(Number);
    expect(major > 1 || minor >= 74).toBe(true);
  });
});
