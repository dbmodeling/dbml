/**
 * Diálogo "Conectar ao banco" (introspecção do esquema): `ConnectDbDialog` abre o diálogo e
 * cada abertura vira uma `ConnectDbSession`, dona do model, dos elementos e dos timers.
 */

import {
  CONNECT_DIALOG,
  CONNECT_NETWORK_ROW_IDS,
  COPY_FEEDBACK_MS,
  ENGINE_COMING_SOON,
  ENGINE_COMING_SOON_LABEL,
  TLS_FIELD_LABEL,
  TLS_MODE,
  TLS_ROW_ID,
  TLS_TOGGLE_ID,
  TLS_VERIFY_ID,
  TLS_VERIFY_WRAP_ID,
  URL_PARSE_DEBOUNCE_MS,
  URL_PASTE_SETTLE_MS,
} from '../constants';
import { HostTransport, IntrospectRequest } from '../types';
import { connectionHint, isTlsCertError, t, t as translate } from '../i18n';
import {
  ConnectDbModel,
  databaseLabel,
  DB_ENGINES,
  DbEngine,
  INTROSPECT_TIMEOUT_MS,
  IntrospectGuard,
  nextEnabledOption,
  urlErrorMessage,
} from '../connect-db';
import { copyText } from '../clipboard';
import type { WorkbenchContext } from './context';
import { esc, ICON } from './shared';
import { WorkbenchPart } from './part';

const ids = CONNECT_DIALOG;
const FIELD_NAMES = ['host', 'port', 'database', 'user', 'password', 'path', 'schemas'] as const;
type Introspect = NonNullable<HostTransport['introspect']>;

/** Marcação do modal; os valores vêm do model no primeiro `syncView`. */
function dialogHtml(model: ConnectDbModel, compare: boolean): string {
  const input = (id: string, ph: string, extra = '') =>
    `<input id="db-${id}" type="text" placeholder="${esc(translate(ph))}" autocomplete="off" spellcheck="false" ${extra}>`;
  const field = (id: string, label: string, ph: string) =>
    `<label data-row="${id}" for="db-${id}">${translate(label)}</label>
       <div class="mpair" data-row="${id}">${input(id, ph)}</div>`;
  const engineOptions = [
    ...DB_ENGINES.map((e) => ({ value: e.value as string, label: e.label, disabled: false })),
    { value: ENGINE_COMING_SOON, label: ENGINE_COMING_SOON_LABEL, disabled: true },
  ];
  return `
      <div role="dialog" aria-modal="true" aria-labelledby="db-title" style="display:flex;flex-direction:column;min-height:0;overflow:auto">
        <div class="mhd"><div><div class="tt" id="db-title">${translate(compare ? "Comparar com banco de dados" : "Conectar ao banco")}</div><div class="st">${translate(compare ? "Mostra o que difere entre o modelo e o banco. Somente leitura no banco." : "Faça engenharia reversa de um esquema existente para DBML.")}</div></div><span class="grow"></span>
          <button class="ib" id="db-x" type="button" title="${t("Fechar")}" aria-label="${t("Fechar")}">${ICON('X', 15)}</button></div>
        <div class="mform" id="db-form">
          <label id="${ids.ENGINE_LABEL_ID}" data-row="${ids.ROW_ENGINE}" for="${ids.ENGINE_TRIGGER_ID}">${translate("Tipo de banco")}</label>
          <div class="dd mpair" data-row="${ids.ROW_ENGINE}">
            <button type="button" id="${ids.ENGINE_TRIGGER_ID}" class="dd-trigger" role="combobox" aria-haspopup="listbox" aria-expanded="false"
              aria-controls="${ids.ENGINE_LIST_ID}" aria-labelledby="${ids.ENGINE_LABEL_ID} ${ids.ENGINE_VALUE_ID}">
              <span id="${ids.ENGINE_VALUE_ID}"></span>${ICON('ChevronDown', 14)}</button>
            <div id="${ids.ENGINE_LIST_ID}" class="menu dd-list" role="listbox" aria-labelledby="${ids.ENGINE_LABEL_ID}" hidden>
              ${engineOptions.map((o) => `<div class="mi" role="option" id="${ids.ENGINE_OPTION_ID_PREFIX}${o.value}" data-value="${o.value}" aria-selected="false"${o.disabled ? ' aria-disabled="true"' : ''}>${esc(o.label)}${o.disabled ? `<span class="k">${translate("em breve")}</span>` : ''}</div>`).join('')}
            </div>
          </div>
          <label data-row="${ids.ROW_URL}" for="${ids.URL_ID}">${translate("Connection string")}</label>
          <div class="mcell" data-row="${ids.ROW_URL}">
            <div class="mpair">
              ${input('url', '', model.canParse ? '' : 'readonly')}
              <button class="btn sm" id="${ids.URL_COPY_ID}" type="button" title="${esc(translate("Copia a string com a senha mascarada (***)"))}">${ICON('Copy', 13)}<span id="${ids.URL_COPY_LABEL_ID}">${translate("Copiar string")}</span></button>
            </div>
            <div class="ferr" id="${ids.URL_ERROR_ID}" aria-live="polite"></div>
          </div>
          <label data-row="host" for="db-host">Host</label>
          <div class="mpair" data-row="host">${input('host', 'localhost')}<label class="inl" for="db-port">${translate("Porta")}</label>${input('port', 'porta padrão', 'inputmode="numeric" class="narrow"')}</div>
          ${field('database', 'Banco', 'nome do banco')}
          <label data-row="user" for="db-user">${translate("Usuário")}</label>
          <div class="mpair" data-row="user">${input('user', 'usuário')}<label class="inl" for="${ids.PASSWORD_ID}">${translate("Senha")}</label>
            <div class="pwd"><input id="${ids.PASSWORD_ID}" type="password" placeholder="${esc(translate('senha'))}" autocomplete="off" spellcheck="false">
              <button type="button" class="ib" id="${ids.PASSWORD_TOGGLE_ID}" aria-pressed="false" aria-label="${translate("Mostrar senha")}" title="${translate("Mostrar senha")}">${ICON('Eye', 15)}</button></div></div>
          ${field('schemas', 'Schemas', 'todos os schemas (ou: public, sales)')}
          <label data-row="${TLS_ROW_ID}" for="${TLS_TOGGLE_ID}">${TLS_FIELD_LABEL}</label>
          <div class="tls-row" data-row="${TLS_ROW_ID}">
            <label class="sw-wrap" for="${TLS_TOGGLE_ID}">
              <input id="${TLS_TOGGLE_ID}" type="checkbox" role="switch" class="sw">
              <span>${translate("Usar SSL")}</span>
            </label>
            <label class="chk-inl" id="${TLS_VERIFY_WRAP_ID}" for="${TLS_VERIFY_ID}">
              <input id="${TLS_VERIFY_ID}" type="checkbox">
              <span>${translate("Verificar certificado")}</span>
            </label>
          </div>
          <label data-row="path" for="db-path">${translate("Arquivo")}</label>
          <div class="mpair" data-row="path">${input('path', '/caminho/para/banco.sqlite')}</div>
        </div>
        <div class="mnote" id="db-note"><span id="db-ico" style="color:var(--ok);display:flex">${ICON('ShieldCheck', 14)}</span><span id="db-status" aria-live="polite"></span></div>
        <div class="merr-extra" id="${ids.ERROR_EXTRA_ID}" style="display:none">
          <div class="merr-actions">
            <button class="btn sm" id="${ids.USE_TLS_REQUIRE_ID}" type="button" style="display:none">${translate("Usar TLS: Exigir")}</button>
            <button class="btn sm ghost" id="${ids.ERROR_DETAILS_TOGGLE_ID}" type="button" style="display:none">${translate("Detalhes")}</button>
          </div>
          <pre class="merr-detail" id="${ids.ERROR_DETAILS_ID}" style="display:none"></pre>
        </div>
        <div class="mwarn" id="db-warns" style="display:none"></div>
        <div class="mfooter">
          <button class="btn" id="db-test" type="button">${ICON('PlugZap', 13)}${translate("Testar conexão")}</button><span class="grow"></span>
          <button class="btn ghost" id="db-cancel" type="button">${translate("Cancelar")}</button>
          <button class="btn" id="db-replace" type="button" disabled>${translate("Substituir")}</button>
          <button class="btn primary" id="db-insert" type="button" disabled>${translate("Inserir")}</button>
          <button class="btn primary" id="db-connect" type="button">${translate("Conectar")}</button>
        </div>
      </div>`;
}

export class ConnectDbDialog extends WorkbenchPart {
  /** O diálogo de conexão, enquanto estiver no DOM e não estiver saindo. */
  connectDialogOpen(): { bg: HTMLElement; togglePassword: () => void } | null {
    const dialog = this.s.connectDialog;
    if (dialog && dialog.bg.isConnected && !dialog.bg.classList.contains('out')) return dialog;
    this.s.connectDialog = null;
    return null;
  }

  /** `compare`: em vez de importar, compara o banco com o modelo. */
  openConnectDbModal(compare = false): void {
    if (!this.s.transport.introspect) {
      this.ctx.chrome.toast(translate("Conectar ao banco precisa do servidor `dbml run` ou da CLI dbml no PATH."));
      return;
    }
    const introspect = this.s.transport.introspect.bind(this.s.transport);
    const parseUrl = this.s.wasm?.parse_connection_url?.bind(this.s.wasm);
    new ConnectDbSession(this.ctx, introspect, new ConnectDbModel(this.s.connectEngine, parseUrl), compare).open();
  }
}

/** Uma abertura do diálogo: estado efêmero (timers, dropdown, chamada em curso) e listeners. */
class ConnectDbSession extends WorkbenchPart {
  private readonly bg: HTMLElement;
  private readonly statusEl: HTMLElement;
  private readonly errExtraEl: HTMLElement;
  private readonly errToggleBtn: HTMLButtonElement;
  private readonly errDetailEl: HTMLElement;
  private readonly useTlsRequireBtn: HTMLButtonElement;
  private readonly warnsEl: HTMLElement;
  private readonly connectBtn: HTMLButtonElement;
  private readonly testBtn: HTMLButtonElement;
  private readonly replaceBtn: HTMLButtonElement;
  private readonly insertBtn: HTMLButtonElement;
  private readonly urlInput: HTMLInputElement;
  private readonly urlErrorEl: HTMLElement;
  private readonly copyBtn: HTMLButtonElement;
  private readonly pwdInput: HTMLInputElement;
  private readonly pwdToggle: HTMLButtonElement;
  private readonly trigger: HTMLButtonElement;
  private readonly list: HTMLElement;
  private readonly optionEls: HTMLElement[];
  private cliStatus: 'checking' | 'ready' | 'missing';
  /** Definido = há texto digitado na string ainda não interpretado; o `syncForm` não o sobrescreve. */
  private urlTimer: number | undefined;
  private copyTimer: number | undefined;
  private listOpen = false;
  private activeOption = 0;
  private guard: IntrospectGuard | null = null;

  constructor(
    ctx: WorkbenchContext,
    private readonly introspect: Introspect,
    private readonly model: ConnectDbModel,
    private readonly compare: boolean,
  ) {
    super(ctx);
    const bg = (this.bg = this.ctx.overlays.modal(dialogHtml(model, compare), 'w560', 'top76'));
    const $ = <T extends HTMLElement>(sel: string) => bg.querySelector(sel) as T;
    this.statusEl = $<HTMLElement>('#db-status');
    this.errExtraEl = $<HTMLElement>(`#${ids.ERROR_EXTRA_ID}`);
    this.errToggleBtn = $<HTMLButtonElement>(`#${ids.ERROR_DETAILS_TOGGLE_ID}`);
    this.errDetailEl = $<HTMLElement>(`#${ids.ERROR_DETAILS_ID}`);
    this.useTlsRequireBtn = $<HTMLButtonElement>(`#${ids.USE_TLS_REQUIRE_ID}`);
    this.warnsEl = $<HTMLElement>('#db-warns');
    this.connectBtn = $<HTMLButtonElement>('#db-connect');
    this.testBtn = $<HTMLButtonElement>('#db-test');
    this.replaceBtn = $<HTMLButtonElement>('#db-replace');
    this.insertBtn = $<HTMLButtonElement>('#db-insert');
    this.cliStatus = this.s.transport.checkDatabaseSupport ? 'checking' : 'ready';
    this.urlInput = $<HTMLInputElement>(`#${ids.URL_ID}`);
    this.urlErrorEl = $<HTMLElement>(`#${ids.URL_ERROR_ID}`);
    this.copyBtn = $<HTMLButtonElement>(`#${ids.URL_COPY_ID}`);
    this.pwdInput = $<HTMLInputElement>(`#${ids.PASSWORD_ID}`);
    this.pwdToggle = $<HTMLButtonElement>(`#${ids.PASSWORD_TOGGLE_ID}`);
    this.trigger = $<HTMLButtonElement>(`#${ids.ENGINE_TRIGGER_ID}`);
    this.list = $<HTMLElement>(`#${ids.ENGINE_LIST_ID}`);
    this.optionEls = [...this.list.querySelectorAll<HTMLElement>('[role="option"]')];
  }

  private $<T extends HTMLElement>(sel: string): T {
    return this.bg.querySelector(sel) as T;
  }

  /** Liga os listeners, mostra o estado inicial e consulta a CLI. */
  open(): void {
    this.bindEngineDropdown();
    this.bindFields();
    this.bindUrl();
    this.bindPassword();
    this.bindCopy();
    this.bindActions();
    this.syncView();
    this.urlInput.focus();
    void this.s.transport.checkDatabaseSupport?.().then(
      () => { this.cliStatus = 'ready'; if (this.bg.isConnected) this.syncView(); },
      () => { this.cliStatus = 'missing'; if (this.bg.isConnected) this.syncView(); },
    );
  }

  private setHidden(sel: string, hidden: boolean, shown = ''): void {
    this.bg.querySelectorAll<HTMLElement>(sel).forEach((n) => (n.style.display = hidden ? 'none' : shown));
  }

  /** Campos, string, dropdown, senha e erro: tudo que depende só do model. */
  private syncForm(): void {
    const model = this.model;
    const isFile = model.engine === 'sqlite';
    const connecting = model.status === 'connecting';
    for (const id of CONNECT_NETWORK_ROW_IDS) this.setHidden(`[data-row="${id}"]`, isFile);
    this.setHidden('[data-row="path"]', !isFile);
    for (const name of FIELD_NAMES) {
      const el = this.$<HTMLInputElement>(`#db-${name}`);
      if (el.value !== model.fields[name]) el.value = model.fields[name];
    }
    this.syncTls(connecting);
    const port = DB_ENGINES.find((e) => e.value === model.engine)?.port;
    this.$<HTMLInputElement>('#db-port').placeholder = port ? String(port) : translate("porta padrão");
    this.syncUrl(connecting);
    const revealed = model.passwordRevealed;
    this.pwdInput.type = revealed ? 'text' : 'password';
    this.pwdToggle.setAttribute('aria-pressed', String(revealed));
    this.pwdToggle.title = translate(revealed ? "Ocultar senha" : "Mostrar senha");
    this.pwdToggle.innerHTML = ICON(revealed ? 'EyeOff' : 'Eye', 15);
    this.$<HTMLElement>(`#${ids.ENGINE_VALUE_ID}`).textContent = DB_ENGINES.find((e) => e.value === model.engine)?.label ?? '';
    this.trigger.disabled = connecting;
    this.optionEls.forEach((o) => o.setAttribute('aria-selected', String(o.dataset.value === model.engine)));
  }

  private syncTls(connecting: boolean): void {
    const sslOn = this.model.tls !== TLS_MODE.DISABLE;
    const tlsToggle = this.$<HTMLInputElement>(`#${TLS_TOGGLE_ID}`);
    const tlsVerify = this.$<HTMLInputElement>(`#${TLS_VERIFY_ID}`);
    const tlsVerifyWrap = this.$<HTMLElement>(`#${TLS_VERIFY_WRAP_ID}`);
    tlsToggle.checked = sslOn;
    tlsToggle.disabled = connecting;
    tlsVerify.checked = this.model.tls === TLS_MODE.VERIFY;
    tlsVerify.disabled = connecting || !sslOn;
    tlsVerifyWrap.style.display = sslOn ? 'inline-flex' : 'none';
  }

  private syncUrl(connecting: boolean): void {
    const model = this.model;
    const urlInput = this.urlInput;
    // com um parse pendente o campo é do usuário: não o sobrescrever no meio da digitação
    if (this.urlTimer === undefined && urlInput.value !== model.urlText) urlInput.value = model.urlText;
    urlInput.placeholder = model.urlPlaceholder;
    const invalid = model.urlError !== null;
    urlInput.setAttribute('aria-invalid', String(invalid));
    if (invalid) urlInput.setAttribute('aria-describedby', ids.URL_ERROR_ID);
    else urlInput.removeAttribute('aria-describedby');
    this.urlErrorEl.textContent = model.urlError ? urlErrorMessage(model.urlError) : '';
    this.copyBtn.disabled = connecting;
    this.copyBtn.title = model.passwordRevealed
      ? translate("Copia a string completa, com a senha")
      : translate("Copia a string com a senha mascarada (***)");
  }

  private syncView(): void {
    this.syncForm();
    const model = this.model;
    const connecting = model.status === 'connecting';
    const ready = model.canApply();
    const conflicts = ready ? this.ctx.importSql.importConflicts(model.dbml) : [];
    this.replaceBtn.disabled = !ready;
    this.insertBtn.disabled = !ready || conflicts.length > 0;
    this.connectBtn.disabled = connecting || this.cliStatus !== 'ready';
    this.connectBtn.classList.toggle('primary', !ready);
    this.testBtn.disabled = connecting || this.cliStatus !== 'ready' || !this.s.transport.testConnection;
    this.connectBtn.textContent = connecting ? translate("Conectando…") : translate(this.compare ? "Comparar" : "Conectar");
    this.insertBtn.style.display = this.replaceBtn.style.display = ready && !this.compare ? '' : 'none';
    this.replaceBtn.textContent = model.confirmReplace ? translate("Confirmar substituição?") : translate("Substituir");
    this.syncStatus();
    this.syncError(connecting);
    const warnings = [...model.warnings];
    if (conflicts.length) warnings.push(translate('Já existem no modelo: {}.', conflicts.join(', ')));
    this.warnsEl.style.display = warnings.length ? 'block' : 'none';
    this.warnsEl.innerHTML = warnings.map((w) => `<div>${esc(w)}</div>`).join('');
  }

  private syncStatus(): void {
    const model = this.model;
    const cliStatus = this.cliStatus;
    this.statusEl.style.color = cliStatus === 'missing' || model.status === 'failed' ? 'var(--danger)' : 'var(--muted)';
    this.$<HTMLElement>('#db-ico').style.color = cliStatus === 'missing' || model.status === 'failed' ? 'var(--danger)' : 'var(--ok)';
    this.statusEl.textContent =
      cliStatus === 'checking' ? t('Verificando CLI dbml…')
      : cliStatus === 'missing' ? t('CLI dbml indisponível. Instale-a ou configure dbmodeling.cliPath.')
      : model.status === 'connecting'
        ? translate("Conectando e lendo o esquema…")
        : model.status === 'failed'
          ? model.error
          : model.status === 'ready'
            ? translate(model.tables === 1 ? '{} tabela encontrada. Substitua o documento ou insira-a.' : '{} tabelas encontradas. Substitua o documento ou insira-as.', model.tables)
            : model.status === 'tested'
              ? model.error
              : translate("Somente leitura: apenas o catálogo é lido, nunca os seus dados.");
  }

  private syncError(connecting: boolean): void {
    const model = this.model;
    const failed = model.status === 'failed';
    const hasDetail = failed && model.errorDetail.trim().length > 0 && model.errorDetail.trim() !== model.error.trim();
    const offerTlsRequire = failed && model.engine !== 'sqlite' && model.tls !== TLS_MODE.REQUIRE && isTlsCertError(model.errorDetail);
    this.errExtraEl.style.display = hasDetail || offerTlsRequire ? 'flex' : 'none';
    this.useTlsRequireBtn.style.display = offerTlsRequire ? '' : 'none';
    this.useTlsRequireBtn.disabled = connecting;
    this.errToggleBtn.style.display = hasDetail ? '' : 'none';
    this.errToggleBtn.textContent = translate(model.showErrorDetails ? 'Ocultar detalhes' : 'Detalhes');
    this.errDetailEl.style.display = hasDetail && model.showErrorDetails ? 'block' : 'none';
    this.errDetailEl.textContent = hasDetail ? model.errorDetail : '';
  }

  // ── dropdown do banco (combobox select-only: o foco fica no botão) ──

  private setActive(index: number): void {
    this.activeOption = index;
    this.optionEls.forEach((o, i) => o.classList.toggle('on', i === index));
    this.trigger.setAttribute('aria-activedescendant', this.optionEls[index].id);
  }

  private openList(): void {
    if (this.trigger.disabled) return;
    this.listOpen = true;
    this.list.hidden = false;
    this.trigger.setAttribute('aria-expanded', 'true');
    this.setActive(Math.max(0, DB_ENGINES.findIndex((e) => e.value === this.model.engine)));
  }

  private closeList(refocus = true): void {
    this.listOpen = false;
    this.list.hidden = true;
    this.trigger.setAttribute('aria-expanded', 'false');
    this.trigger.removeAttribute('aria-activedescendant');
    if (refocus) this.trigger.focus();
  }

  private chooseOption(index: number): void {
    const option = this.optionEls[index];
    if (!option || option.getAttribute('aria-disabled') === 'true') return;
    this.flushUrl();
    this.s.connectEngine = option.dataset.value as DbEngine;
    this.model.setEngine(this.s.connectEngine);
    this.closeList();
    this.syncView();
  }

  private optionsState(): Array<{ disabled: boolean }> {
    return this.optionEls.map((o) => ({ disabled: o.getAttribute('aria-disabled') === 'true' }));
  }

  private onTriggerKey(e: KeyboardEvent): void {
    const stop = () => { e.preventDefault(); e.stopPropagation(); };
    if (!this.listOpen) {
      if (['Enter', ' ', 'ArrowDown', 'ArrowUp'].includes(e.key)) { stop(); this.openList(); }
      return;
    }
    switch (e.key) {
      case 'ArrowDown': stop(); this.setActive(nextEnabledOption(this.optionsState(), this.activeOption, 1)); break;
      case 'ArrowUp': stop(); this.setActive(nextEnabledOption(this.optionsState(), this.activeOption, -1)); break;
      case 'Home': stop(); this.setActive(nextEnabledOption(this.optionsState(), this.activeOption, 'first')); break;
      case 'End': stop(); this.setActive(nextEnabledOption(this.optionsState(), this.activeOption, 'last')); break;
      case 'Enter': case ' ': stop(); this.chooseOption(this.activeOption); break;
      case 'Escape': stop(); this.closeList(); break;
      case 'Tab': this.closeList(false); break;
    }
  }

  private bindEngineDropdown(): void {
    const trigger = this.trigger;
    trigger.addEventListener('click', () => (this.listOpen ? this.closeList() : this.openList()));
    // Enter/Espaço abrem pelo teclado sem disparar o clique nativo do botão
    trigger.addEventListener('keyup', (e) => {
      if (e.key === ' ') e.preventDefault();
    });
    trigger.addEventListener('keydown', (e) => this.onTriggerKey(e));
    trigger.addEventListener('blur', () => { if (this.listOpen) this.closeList(false); });
    this.optionEls.forEach((o, i) => {
      o.addEventListener('mousedown', (e) => e.preventDefault()); // não tirar o foco do botão
      o.addEventListener('mousemove', () => { if (o.getAttribute('aria-disabled') !== 'true') this.setActive(i); });
      o.addEventListener('click', () => this.chooseOption(i));
    });
  }

  // ── campos, string e senha ──

  private bindFields(): void {
    for (const name of FIELD_NAMES) {
      this.$<HTMLInputElement>(`#db-${name}`).addEventListener('input', (e) => {
        this.flushUrl();
        this.model.setField(name, (e.target as HTMLInputElement).value);
        this.syncForm();
      });
    }
    this.$<HTMLInputElement>(`#${TLS_TOGGLE_ID}`).addEventListener('change', (e) => {
      this.flushUrl();
      const on = (e.target as HTMLInputElement).checked;
      this.model.setTrustCert(false);
      this.model.setTls(on ? TLS_MODE.REQUIRE : TLS_MODE.DISABLE);
      this.syncForm();
    });
    this.$<HTMLInputElement>(`#${TLS_VERIFY_ID}`).addEventListener('change', (e) => {
      this.flushUrl();
      const verify = (e.target as HTMLInputElement).checked;
      this.model.setTrustCert(false);
      this.model.setTls(verify ? TLS_MODE.VERIFY : TLS_MODE.REQUIRE);
      this.syncForm();
    });
  }

  /** Aplica agora o texto da string, sem esperar o debounce. */
  private flushUrl(): void {
    if (this.urlTimer === undefined) return;
    window.clearTimeout(this.urlTimer);
    this.urlTimer = undefined;
    this.model.setUrl(this.urlInput.value);
  }

  private applyUrl(commit: boolean): void {
    this.flushUrl();
    if (commit) this.model.commitUrl();
    this.s.connectEngine = this.model.engine;
    this.syncForm();
  }

  private scheduleUrl(delay: number, commit: boolean): void {
    window.clearTimeout(this.urlTimer);
    this.urlTimer = window.setTimeout(() => this.applyUrl(commit), delay);
  }

  private bindUrl(): void {
    this.urlInput.addEventListener('input', () => this.scheduleUrl(URL_PARSE_DEBOUNCE_MS, false));
    // o texto colado só entra no campo depois do evento `paste`
    this.urlInput.addEventListener('paste', () => this.scheduleUrl(URL_PASTE_SETTLE_MS, true));
    this.urlInput.addEventListener('change', () => this.applyUrl(true));
  }

  private togglePassword(): void {
    this.flushUrl();
    this.model.togglePassword();
    this.syncForm();
  }

  private bindPassword(): void {
    this.pwdToggle.addEventListener('click', () => this.togglePassword());
    // a paleta fecha ao executar: o foco volta para o botão do olho
    this.s.connectDialog = { bg: this.bg, togglePassword: () => { this.togglePassword(); this.pwdToggle.focus(); } };
  }

  private bindCopy(): void {
    this.copyBtn.addEventListener('click', () => {
      this.flushUrl();
      void copyText(this.model.urlForCopy()).then((ok) => {
        if (!this.bg.isConnected) return;
        if (!ok) { this.ctx.chrome.toast(translate("Não foi possível copiar a string.")); return; }
        const label = this.$<HTMLElement>(`#${ids.URL_COPY_LABEL_ID}`);
        label.textContent = translate("Copiado");
        window.clearTimeout(this.copyTimer);
        this.copyTimer = window.setTimeout(() => { label.textContent = translate("Copiar string"); }, COPY_FEEDBACK_MS);
      });
    });
  }

  // ── rede e aplicação do resultado ──

  private readRequest(): IntrospectRequest {
    this.flushUrl();
    return this.model.buildRequest();
  }

  /** Chamada de rede com prazo e cancelamento; o modal pode ter sido fechado no meio. */
  private async run<T>(
    dialect: IntrospectRequest['dialect'],
    call: (signal: AbortSignal) => Promise<T>,
    done: (result: T) => void
  ): Promise<void> {
    const model = this.model;
    if (model.status === 'connecting') return;
    model.start();
    this.syncView();
    const g = (this.guard = new IntrospectGuard());
    try {
      done(await g.race(call(g.signal)));
    } catch (e) {
      if (g.cancelled) model.cancel();
      else if (g.timedOut) model.fail(translate('A conexão demorou mais de {} s e foi cancelada. Confira o host e a porta.', INTROSPECT_TIMEOUT_MS / 1000));
      else {
        const raw = e instanceof Error ? e.message : String(e);
        model.fail(connectionHint(raw, dialect === 'sqlite'), raw);
      }
    } finally {
      g.dispose();
      if (this.guard === g) this.guard = null;
    }
    if (this.bg.isConnected) this.syncView();
  }

  private test(): Promise<void> | undefined {
    const testConnection = this.s.transport.testConnection?.bind(this.s.transport);
    if (!testConnection) return;
    const req = this.readRequest();
    return this.run(req.dialect, (signal) => testConnection(req, signal), (r) => this.model.finishTest(r.server, r.schemas));
  }

  private connect(): Promise<void> {
    const req = this.readRequest();
    this.model.hidePassword();
    if (this.compare) req.constraint_names = true;
    return this.run(req.dialect, (signal) => this.introspect(req, signal), (r) => {
      this.model.finish(r);
      if (this.compare && this.model.canApply()) this.startCompare(req);
    });
  }

  private startCompare(req: IntrospectRequest): void {
    const { dbml, warnings } = this.model;
    this.model.close();
    this.ctx.overlays.closeModal();
    this.ctx.diffs.startDatabaseDiff(dbml, { label: databaseLabel(req), dialect: req.dialect, schemas: req.schemas });
    if (warnings.length) this.ctx.chrome.toast(warnings.join(' '));
  }

  /** Durante a conexão, Cancelar/Esc/X só abortam a chamada; fora dela, fecham o modal. */
  private dismiss(): void {
    if (this.guard) { this.guard.cancel(); return; }
    this.model.close();
    this.ctx.overlays.closeModal();
  }

  private applyMode(mode: 'insert' | 'replace'): void {
    const model = this.model;
    if (!model.canApply() || (mode === 'insert' && this.ctx.importSql.importConflicts(model.dbml).length)) return;
    if (mode === 'replace' && this.s.source.trim().length > 0 && !model.confirmReplace) {
      model.confirmReplace = true;
      this.syncView();
      return;
    }
    const next = model.buildMergedSource(this.s.source, mode);
    model.close();
    this.ctx.overlays.closeModal();
    this.ctx.doc.applyPatch(this.ctx.doc.fullReplace(next));
    if (mode === 'replace') {
      this.ctx.doc.relayout(true, false);
    } else {
      this.ctx.doc.computeScene();
      this.ctx.canvas.fit();
      this.ctx.doc.queueSaveLayout();
      this.ctx.render.scheduleRender();
    }
  }

  private bindActions(): void {
    this.errToggleBtn.addEventListener('click', () => {
      this.model.toggleErrorDetails();
      this.syncView();
    });
    this.useTlsRequireBtn.addEventListener('click', () => {
      this.flushUrl();
      this.model.setTls(TLS_MODE.REQUIRE);
      this.model.reset();
      this.syncView();
    });
    this.testBtn.addEventListener('click', () => void this.test());
    this.connectBtn.addEventListener('click', () => void this.connect());
    this.replaceBtn.addEventListener('click', () => this.applyMode('replace'));
    this.insertBtn.addEventListener('click', () => this.applyMode('insert'));
    this.$<HTMLButtonElement>('#db-cancel').addEventListener('click', () => this.dismiss());
    this.$<HTMLButtonElement>('#db-x').addEventListener('click', () => this.dismiss());

    const modalEl = this.bg.querySelector('.modal') as HTMLElement;
    modalEl.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        this.dismiss();
      } else if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT') {
        e.preventDefault();
        void this.connect();
      }
    });
  }
}
