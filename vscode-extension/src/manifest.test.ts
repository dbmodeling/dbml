import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { CONTEXT_KEY, TREE_COMMAND, VIEW_ID } from './constants.js';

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

  it('expõe dbmodeling.defaultEditor (text|canvas) com padrão text, só no nível do usuário', () => {
    const prop = manifest.contributes.configuration.properties['dbmodeling.defaultEditor'];
    expect(prop.enum).toEqual(['text', 'canvas']);
    expect(prop.default).toBe('text');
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

    it('ordem Schema, Relationships, Files, com os ids das constantes', () => {
      expect(views.map((v) => v.id)).toEqual([VIEW_ID.SCHEMA, VIEW_ID.RELATIONSHIPS, VIEW_ID.FILES]);
    });

    it('toda view tem ícone codicon', () => {
      for (const v of views) expect(v.icon, v.id).toMatch(/^\$\([a-z-]+\)$/);
    });

    it('Schema tem welcome sem diagrama com os links de abrir e novo esquema', () => {
      const welcome = manifest.contributes.viewsWelcome.find(
        (w: { view: string; when?: string }) => w.view === VIEW_ID.SCHEMA && w.when === `!${CONTEXT_KEY.DIAGRAM_ACTIVE}`
      );
      expect(welcome).toBeDefined();
      const en = nls('package.nls.json')[String(welcome.contents).replace(/%/g, '')];
      expect(en).toContain('command:dbmodeling.openWorkbench');
      expect(en).toContain('command:dbmodeling.newFile');
    });

    it('as ações da view Schema existem como comandos e aparecem no título da view', () => {
      const ids = manifest.contributes.commands.map((c: { command: string }) => c.command);
      expect(ids).toEqual(expect.arrayContaining([TREE_COMMAND.NEW_TABLE, TREE_COMMAND.FILTER_SCHEMA]));
      const inTitle = manifest.contributes.menus['view/title']
        .filter((m: { when: string }) => m.when.includes(VIEW_ID.SCHEMA))
        .map((m: { command: string }) => m.command);
      expect(inTitle).toEqual(expect.arrayContaining([TREE_COMMAND.NEW_TABLE, TREE_COMMAND.FILTER_SCHEMA]));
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

  it('a versão mínima do VS Code suporta eventos de ativação implícitos (>= 1.74)', () => {
    const [major, minor] = String(manifest.engines.vscode).replace(/^[^\d]*/, '').split('.').map(Number);
    expect(major > 1 || minor >= 74).toBe(true);
  });
});
