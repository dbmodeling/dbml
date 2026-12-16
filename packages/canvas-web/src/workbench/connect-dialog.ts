/**
 * Diálogo "Conectar ao banco" (introspecção do esquema e CRUD de conexões salvas):
 * `ConnectDbDialog` abre o diálogo e cada abertura vira uma `ConnectDbSession`.
 */

import {
  CONNECT_DIALOG,
  CONNECT_DIALOG_SAVED,
  CONNECT_NETWORK_ROW_IDS,
  COPY_FEEDBACK_MS,
  ENGINE_COMING_SOON,
  ENGINE_COMING_SOON_LABEL,
  SCHEMA_SEPARATOR,
  TLS_FIELD_LABEL,
  TLS_MODE,
  TLS_ROW_ID,
  TLS_TOGGLE_ID,
  TLS_VERIFY_ID,
  TLS_VERIFY_WRAP_ID,
  URL_PARSE_DEBOUNCE_MS,
  URL_PASTE_SETTLE_MS,
} from '../constants';
import {
  ConnectDbModel,
  ConnectTextField,
  databaseLabel,
  DB_ENGINES,
  DbEngine,
  filterSchemas,
  INTROSPECT_TIMEOUT_MS,
  IntrospectGuard,
  nextEnabledOption,
  urlErrorMessage,
} from '../connect-db';
import { copyText } from '../clipboard';
import { connectionHint, isTlsCertError, t, t as translate } from '../i18n';
import { formatShortcutLabel, isPrimaryModifier } from '../platform';
import {
  findDuplicateConnection,
  hasConnectionNameClash,
  isRemoteConnection,
  isWeakTls,
  suggestConnectionName,
} from '../saved-model';
import type { GroupId, SavedConnection, SavedConnectionDialect } from '../saved-types';
import type {
  ConnectionsApiError,
  HostTransport,
  IntrospectByIdRequest,
  IntrospectPayload,
  IntrospectRequest,
} from '../types';
import type { WorkbenchContext } from './context';
import { WorkbenchPart } from './part';
import { esc, ICON } from './shared';

const ids = CONNECT_DIALOG;
const sids = CONNECT_DIALOG_SAVED;
const FIELD_NAMES: readonly ConnectTextField[] = ['host', 'port', 'database', 'user', 'password', 'path'];
/** Marca de item selecionado no dropdown de schemas. */
const SCHEMA_CHECK_MARK = '✓';
const NO_ACTIVE_OPTION = -1;
type Introspect = NonNullable<HostTransport['introspect']>;

export interface OpenConnectDialogOptions {
  compare?: boolean;
  editingConnection?: SavedConnection;
  unsavedOrigin?: Omit<IntrospectRequest, 'password'>;
  focusField?: 'url' | 'name' | 'password';
  missingPassword?: boolean;
  authRejected?: boolean;
}

/** Marcação do modal; os valores vêm do model no primeiro `syncView`. */
function dialogHtml(
  model: ConnectDbModel,
  compare: boolean,
  canSave: boolean,
  editing: SavedConnection | null
): string {
  const input = (id: string, ph: string, extra = '') =>
    `<input id="db-${id}" type="text" placeholder="${esc(translate(ph))}" autocomplete="off" spellcheck="false" ${extra}>`;
  const field = (id: string, label: string, ph: string) =>
    `<label data-row="${id}" for="db-${id}">${translate(label)}</label>
       <div class="mpair" data-row="${id}">${input(id, ph)}</div>`;
  const engineOptions = [
    ...DB_ENGINES.map((e) => ({ value: e.value as string, label: e.label, disabled: false })),
    { value: ENGINE_COMING_SOON, label: ENGINE_COMING_SOON_LABEL, disabled: true },
  ];
  const titleText = editing
    ? translate('Editar conexão · {}', editing.name)
    : translate(compare ? 'Comparar com banco de dados' : 'Conectar ao banco');
  const subtitleText = translate(
    compare
      ? 'Mostra o que difere entre o modelo e o banco. Somente leitura no banco.'
      : 'Faça engenharia reversa de um esquema existente para DBML.'
  );
  const saveRowStyle = canSave ? '' : 'display:none';

  return `
      <div role="dialog" aria-modal="true" aria-labelledby="db-title" style="display:flex;flex-direction:column;min-height:0;overflow:auto">
        <div class="mhd"><div><div class="tt" id="db-title">${esc(titleText)}</div><div class="st">${esc(subtitleText)}</div></div><span class="grow"></span>
          <button class="ib" id="db-x" type="button" title="${t('Fechar')}" aria-label="${t('Fechar')}">${ICON('X', 15)}</button></div>
        <div class="mform" id="db-form">
          <label data-row="${sids.ROW_NAME_GROUP}" for="${sids.NAME_ID}" style="${saveRowStyle}">${translate('Nome')}</label>
          <div class="mpair conn-name-group" data-row="${sids.ROW_NAME_GROUP}" style="${saveRowStyle}">
            <input id="${sids.NAME_ID}" type="text" placeholder="" autocomplete="off" spellcheck="false" aria-label="${esc(translate('Nome'))}">
            <label class="inl" for="${sids.GROUP_TRIGGER_ID}">${translate('Grupo')}</label>
            <div class="dd conn-grp-dd">
              <button type="button" id="${sids.GROUP_TRIGGER_ID}" class="dd-trigger" role="combobox" aria-haspopup="listbox" aria-expanded="false"
                aria-controls="${sids.GROUP_LIST_ID}" aria-label="${esc(translate('Grupo'))}">
                <span id="${sids.GROUP_VALUE_ID}">${esc(translate('Sem grupo'))}</span>${ICON('ChevronDown', 14)}
              </button>
              <div id="${sids.GROUP_LIST_ID}" class="menu dd-list" role="listbox" aria-label="${esc(translate('Grupo'))}" hidden></div>
            </div>
          </div>
          <div id="${sids.GROUP_NEW_ROW_ID}" class="conn-dlg-new-grp" style="display:none;grid-column:2">
            <input id="${sids.GROUP_NEW_INPUT_ID}" type="text" placeholder="${esc(translate('Nome do grupo'))}" aria-label="${esc(translate('Nome do grupo'))}" autocomplete="off" spellcheck="false">
            <button type="button" class="btn sm primary" id="${sids.GROUP_NEW_CONFIRM_ID}">${translate('Confirmar grupo')}</button>
          </div>

          <label id="${ids.ENGINE_LABEL_ID}" data-row="${ids.ROW_ENGINE}" for="${ids.ENGINE_TRIGGER_ID}">${translate('Tipo de banco')}</label>
          <div class="dd mpair" data-row="${ids.ROW_ENGINE}">
            <button type="button" id="${ids.ENGINE_TRIGGER_ID}" class="dd-trigger" role="combobox" aria-haspopup="listbox" aria-expanded="false"
              aria-controls="${ids.ENGINE_LIST_ID}" aria-labelledby="${ids.ENGINE_LABEL_ID} ${ids.ENGINE_VALUE_ID}">
              <span id="${ids.ENGINE_VALUE_ID}"></span>${ICON('ChevronDown', 14)}</button>
            <div id="${ids.ENGINE_LIST_ID}" class="menu dd-list" role="listbox" aria-labelledby="${ids.ENGINE_LABEL_ID}" hidden>
              ${engineOptions.map((o) => `<div class="mi" role="option" id="${ids.ENGINE_OPTION_ID_PREFIX}${o.value}" data-value="${o.value}" aria-selected="false"${o.disabled ? ' aria-disabled="true"' : ''}>${esc(o.label)}${o.disabled ? `<span class="k">${translate('em breve')}</span>` : ''}</div>`).join('')}
            </div>
          </div>
          <label data-row="${ids.ROW_URL}" for="${ids.URL_ID}">${translate('Connection string')}</label>
          <div class="mcell" data-row="${ids.ROW_URL}">
            <div class="mpair">
              ${input('url', '', model.canParse ? '' : 'readonly')}
              <button class="btn sm" id="${ids.URL_COPY_ID}" type="button" title="${esc(translate('Copia a string com a senha mascarada (***)'))}">${ICON('Copy', 13)}<span id="${ids.URL_COPY_LABEL_ID}">${translate('Copiar string')}</span></button>
            </div>
            <div class="ferr" id="${ids.URL_ERROR_ID}" aria-live="polite"></div>
          </div>
          <label data-row="host" for="db-host">Host</label>
          <div class="mpair" data-row="host">${input('host', 'localhost')}<label class="inl" for="db-port">${translate('Porta')}</label>${input('port', 'porta padrão', 'inputmode="numeric" class="narrow"')}</div>
          ${field('database', 'Banco', 'nome do banco')}
          <label data-row="user" for="db-user">${translate('Usuário')}</label>
          <div class="mpair" data-row="user">${input('user', 'usuário')}<label class="inl" for="${ids.PASSWORD_ID}">${translate('Senha')}</label>
            <div class="pwd"><input id="${ids.PASSWORD_ID}" type="password" placeholder="${esc(translate('senha'))}" autocomplete="off" spellcheck="false">
              <button type="button" class="ib" id="${ids.PASSWORD_TOGGLE_ID}" aria-pressed="false" aria-label="${translate('Mostrar senha')}" title="${translate('Mostrar senha')}">${ICON('Eye', 15)}</button></div></div>

          <div class="conn-save-pw-row" data-row="${sids.ROW_SAVE_PW}" style="${saveRowStyle};grid-column:2">
            <label class="chk-inl" for="${sids.SAVE_PW_ID}">
              <input id="${sids.SAVE_PW_ID}" type="checkbox">
              <span id="${sids.SAVE_PW_LABEL_ID}">${translate('Salvar senha no cofre do sistema')}</span>
            </label>
            <span class="conn-vault-note" id="${sids.SAVE_PW_NOTE_ID}" style="display:none">${translate('Cofre de senhas do sistema indisponível')}</span>
          </div>

          <label id="${ids.SCHEMAS_LABEL_ID}" data-row="${ids.ROW_SCHEMAS}" for="${ids.SCHEMAS_ID}">${translate('Schemas')}</label>
          <div class="mcell dd schemas-cell" data-row="${ids.ROW_SCHEMAS}">
            <div class="chips-field" id="${ids.SCHEMAS_BOX_ID}">
              <span class="chips" id="${ids.SCHEMAS_CHIPS_ID}" role="list" aria-label="${esc(translate('Schemas selecionados'))}"></span>
              <input id="${ids.SCHEMAS_ID}" type="text" role="combobox" aria-autocomplete="list" aria-haspopup="listbox" aria-expanded="false"
                aria-controls="${ids.SCHEMAS_LIST_ID}" autocomplete="off" spellcheck="false">
            </div>
            <div id="${ids.SCHEMAS_LIST_ID}" class="menu dd-list schemas-list" role="listbox" aria-multiselectable="true"
              aria-label="${esc(translate('Schemas do servidor'))}" hidden></div>
          </div>
          <label data-row="${TLS_ROW_ID}" for="${TLS_TOGGLE_ID}">${TLS_FIELD_LABEL}</label>
          <div class="tls-row" data-row="${TLS_ROW_ID}">
            <label class="sw-wrap" for="${TLS_TOGGLE_ID}">
              <input id="${TLS_TOGGLE_ID}" type="checkbox" role="switch" class="sw">
              <span>${translate('Usar SSL')}</span>
            </label>
            <label class="chk-inl" id="${TLS_VERIFY_WRAP_ID}" for="${TLS_VERIFY_ID}">
              <input id="${TLS_VERIFY_ID}" type="checkbox">
              <span>${translate('Verificar certificado')}</span>
            </label>
          </div>
          <label data-row="path" for="db-path">${translate('Arquivo')}</label>
          <div class="mpair" data-row="path">${input('path', '/caminho/para/banco.sqlite')}</div>
        </div>

        <div class="conn-dlg-warns" id="db-inline-warns" style="${saveRowStyle}">
          <div class="conn-dlg-warn" id="${sids.WARN_DUP_ID}" style="display:none"></div>
          <div class="conn-dlg-warn" id="${sids.WARN_NAME_ID}" style="display:none"></div>
          <div class="conn-dlg-warn" id="${sids.WARN_TLS_ID}" style="display:none"></div>
          <div class="conn-dlg-saved" id="${sids.SAVE_INLINE_MSG_ID}" style="display:none" aria-live="polite"></div>
        </div>

        <div class="mnote" id="db-note"><span id="db-ico" style="color:var(--ok);display:flex">${ICON('ShieldCheck', 14)}</span><span id="db-status" aria-live="polite"></span></div>
        <div class="merr-extra" id="${ids.ERROR_EXTRA_ID}" style="display:none">
          <div class="merr-actions">
            <button class="btn sm" id="${ids.USE_TLS_REQUIRE_ID}" type="button" style="display:none">${translate('Usar TLS: Exigir')}</button>
            <button class="btn sm ghost" id="${ids.ERROR_DETAILS_TOGGLE_ID}" type="button" style="display:none">${translate('Detalhes')}</button>
          </div>
          <pre class="merr-detail" id="${ids.ERROR_DETAILS_ID}" style="display:none"></pre>
        </div>
        <div class="mwarn" id="db-warns" style="display:none"></div>
        <div class="mfooter">
          <button class="btn" id="db-test" type="button">${ICON('PlugZap', 13)}${translate('Testar conexão')}</button>
          <div class="mfooter-actions" id="${ids.FOOTER_ACTIONS_ID}">
          <button class="btn ghost" id="db-cancel" type="button">${translate('Cancelar')}</button>
          <div class="conn-save-split" id="${sids.SAVE_WRAP_ID}" style="${saveRowStyle}">
            <button class="btn" id="${sids.SAVE_BTN_ID}" type="button" title="${esc(formatShortcutLabel('Ctrl+S'))}">${translate('Salvar')}</button>
            <button class="btn conn-split-caret" id="${sids.SAVE_SPLIT_TRIGGER_ID}" type="button" aria-haspopup="menu" aria-expanded="false" aria-label="${esc(translate('Mais opções de salvamento'))}" style="${editing ? '' : 'display:none'}">${ICON('ChevronDown', 13)}</button>
            <div class="menu conn-split-menu" id="${sids.SAVE_SPLIT_MENU_ID}" role="menu" hidden>
              <button class="mi" id="${sids.SAVE_AS_NEW_ID}" type="button" role="menuitem">${translate('Salvar como nova')}<span class="k">${esc(formatShortcutLabel('Ctrl+Shift+S'))}</span></button>
            </div>
          </div>
          <button class="btn" id="db-replace" type="button" disabled>${translate('Substituir')}</button>
          <button class="btn primary" id="db-insert" type="button" disabled>${translate('Inserir')}</button>
          <button class="btn primary" id="db-connect" type="button">${translate('Conectar')}</button>
          </div>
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
  openConnectDbModal(compare = false, options?: OpenConnectDialogOptions): void {
    if (!this.s.transport.introspect) {
      this.ctx.chrome.toast(translate('Conectar ao banco precisa do servidor `dbml run` ou da CLI dbml no PATH.'));
      return;
    }
    this.ctx.connections.ensureLoaded();
    const introspect = this.s.transport.introspect.bind(this.s.transport);
    const parseUrl = this.s.wasm?.parse_connection_url?.bind(this.s.wasm);
    const initialEngine = options?.editingConnection?.dialect ?? options?.unsavedOrigin?.dialect ?? this.s.connectEngine;
    const model = new ConnectDbModel(initialEngine, parseUrl);
    new ConnectDbSession(this.ctx, introspect, model, compare, options ?? {}).open();
  }

  /** Abre o diálogo em modo edição para uma conexão salva (nunca recebe senha). */
  openSavedConnectionDialog(
    conn: SavedConnection,
    options?: Omit<OpenConnectDialogOptions, 'editingConnection'>
  ): void {
    this.openConnectDbModal(options?.compare ?? false, {
      ...options,
      editingConnection: conn,
      focusField: options?.missingPassword || options?.authRejected ? 'password' : options?.focusField ?? 'name',
    });
  }

  /** Abre o diálogo pré-preenchido a partir da origem atual não salva (toast pós-conexão / Salvar conexão atual). */
  openFromUnsavedOrigin(origin: Omit<IntrospectRequest, 'password'>): void {
    this.openConnectDbModal(false, {
      unsavedOrigin: origin,
      focusField: 'name',
    });
  }
}

/** Uma abertura do diálogo: estado efêmero (timers, dropdown, chamada em curso) e listeners. */
class ConnectDbSession extends WorkbenchPart {
  private readonly bg: HTMLElement;
  private readonly titleEl: HTMLElement;
  private readonly nameInput: HTMLInputElement;
  private readonly groupTrigger: HTMLButtonElement;
  private readonly groupValueEl: HTMLElement;
  private readonly groupListEl: HTMLElement;
  private readonly groupNewRow: HTMLElement;
  private readonly groupNewInput: HTMLInputElement;
  private readonly groupNewConfirm: HTMLButtonElement;
  private readonly savePwCheckbox: HTMLInputElement;
  private readonly savePwLabelEl: HTMLElement;
  private readonly savePwNoteEl: HTMLElement;
  private readonly saveBtn: HTMLButtonElement;
  private readonly saveSplitTrigger: HTMLButtonElement;
  private readonly saveSplitMenu: HTMLElement;
  private readonly saveAsNewBtn: HTMLButtonElement;
  private readonly saveInlineMsgEl: HTMLElement;
  private readonly warnDupEl: HTMLElement;
  private readonly warnNameEl: HTMLElement;
  private readonly warnTlsEl: HTMLElement;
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
  private readonly schemasInput: HTMLInputElement;
  private readonly schemasBox: HTMLElement;
  private readonly schemasChipsEl: HTMLElement;
  private readonly schemasListEl: HTMLElement;

  private cliStatus: 'checking' | 'ready' | 'missing';
  private urlTimer: number | undefined;
  private copyTimer: number | undefined;
  private listOpen = false;
  private groupListOpen = false;
  private activeOption = 0;
  private schemasOpen = false;
  private schemasActive = NO_ACTIVE_OPTION;
  private guard: IntrospectGuard | null = null;

  private readonly canSave: boolean;
  private editingConnection: SavedConnection | null;
  private connectionName = '';
  private selectedGroupId: GroupId | null = null;
  private savePassword = true;
  private savedFeedbackText = '';
  private missingPasswordNotice: boolean;
  private authRejectedNotice: boolean;
  private lastConnectedUnsaved: IntrospectRequest | null = null;

  constructor(
    ctx: WorkbenchContext,
    private readonly introspect: Introspect,
    private readonly model: ConnectDbModel,
    private readonly compare: boolean,
    private readonly options: OpenConnectDialogOptions
  ) {
    super(ctx);
    this.canSave = this.ctx.connections.isSupported();
    this.editingConnection = options.editingConnection ?? null;
    this.missingPasswordNotice = Boolean(options.missingPassword);
    this.authRejectedNotice = Boolean(options.authRejected);

    this.applyInitialValues();

    const bg = (this.bg = this.ctx.overlays.modal(
      dialogHtml(model, compare, this.canSave, this.editingConnection),
      'w560',
      'top76'
    ));
    const $ = <T extends HTMLElement>(sel: string) => bg.querySelector(sel) as T;
    this.titleEl = $<HTMLElement>('#db-title');
    this.nameInput = $<HTMLInputElement>(`#${sids.NAME_ID}`);
    this.groupTrigger = $<HTMLButtonElement>(`#${sids.GROUP_TRIGGER_ID}`);
    this.groupValueEl = $<HTMLElement>(`#${sids.GROUP_VALUE_ID}`);
    this.groupListEl = $<HTMLElement>(`#${sids.GROUP_LIST_ID}`);
    this.groupNewRow = $<HTMLElement>(`#${sids.GROUP_NEW_ROW_ID}`);
    this.groupNewInput = $<HTMLInputElement>(`#${sids.GROUP_NEW_INPUT_ID}`);
    this.groupNewConfirm = $<HTMLButtonElement>(`#${sids.GROUP_NEW_CONFIRM_ID}`);
    this.savePwCheckbox = $<HTMLInputElement>(`#${sids.SAVE_PW_ID}`);
    this.savePwLabelEl = $<HTMLElement>(`#${sids.SAVE_PW_LABEL_ID}`);
    this.savePwNoteEl = $<HTMLElement>(`#${sids.SAVE_PW_NOTE_ID}`);
    this.saveBtn = $<HTMLButtonElement>(`#${sids.SAVE_BTN_ID}`);
    this.saveSplitTrigger = $<HTMLButtonElement>(`#${sids.SAVE_SPLIT_TRIGGER_ID}`);
    this.saveSplitMenu = $<HTMLElement>(`#${sids.SAVE_SPLIT_MENU_ID}`);
    this.saveAsNewBtn = $<HTMLButtonElement>(`#${sids.SAVE_AS_NEW_ID}`);
    this.saveInlineMsgEl = $<HTMLElement>(`#${sids.SAVE_INLINE_MSG_ID}`);
    this.warnDupEl = $<HTMLElement>(`#${sids.WARN_DUP_ID}`);
    this.warnNameEl = $<HTMLElement>(`#${sids.WARN_NAME_ID}`);
    this.warnTlsEl = $<HTMLElement>(`#${sids.WARN_TLS_ID}`);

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
    this.schemasInput = $<HTMLInputElement>(`#${ids.SCHEMAS_ID}`);
    this.schemasBox = $<HTMLElement>(`#${ids.SCHEMAS_BOX_ID}`);
    this.schemasChipsEl = $<HTMLElement>(`#${ids.SCHEMAS_CHIPS_ID}`);
    this.schemasListEl = $<HTMLElement>(`#${ids.SCHEMAS_LIST_ID}`);
  }

  private applyInitialValues(): void {
    if (this.editingConnection) {
      this.loadConnectionIntoForm(this.editingConnection);
      if (this.missingPasswordNotice || this.authRejectedNotice) {
        this.savePassword = false;
      }
      return;
    }
    if (this.options.unsavedOrigin) {
      const o = this.options.unsavedOrigin;
      this.model.setEngine(o.dialect);
      this.model.setField('host', o.host);
      this.model.setField('port', o.port != null ? String(o.port) : '');
      this.model.setField('database', o.database);
      this.model.setField('user', o.user);
      this.model.setField('path', o.path);
      this.model.setSchemas(o.schemas);
      this.model.setTrustCert(o.trust_server_certificate);
      this.model.setTls(o.tls ?? TLS_MODE.AUTO);
      this.savePassword = this.s.keychainAvailable;
      return;
    }
    this.savePassword = this.s.keychainAvailable;
  }

  private loadConnectionIntoForm(conn: SavedConnection): void {
    this.editingConnection = conn;
    this.connectionName = conn.name;
    this.selectedGroupId = conn.group;
    this.model.setEngine(conn.dialect);
    this.model.setField('host', conn.host);
    this.model.setField('port', conn.port != null ? String(conn.port) : '');
    this.model.setField('database', conn.database);
    this.model.setField('user', conn.user);
    this.model.setField('password', '');
    this.model.setField('path', conn.path);
    this.model.setSchemas(conn.schemas);
    this.model.setTrustCert(conn.trust_server_certificate);
    this.model.setTls(conn.tls);
    this.savePassword = conn.password_saved && this.s.keychainAvailable;
  }

  private $<T extends HTMLElement>(sel: string): T {
    return this.bg.querySelector(sel) as T;
  }

  /** Liga os listeners, mostra o estado inicial e consulta a CLI. */
  open(): void {
    this.bindNameAndGroup();
    this.bindEngineDropdown();
    this.bindFields();
    this.bindSchemas();
    this.bindUrl();
    this.bindPassword();
    this.bindCopy();
    this.bindActions();
    this.syncView();

    if (this.options.focusField === 'password') {
      this.pwdInput.focus();
    } else if (this.options.focusField === 'name' && this.canSave) {
      this.nameInput.focus();
      this.nameInput.select();
    } else {
      this.urlInput.focus();
    }

    void this.s.transport.checkDatabaseSupport?.().then(
      () => {
        this.cliStatus = 'ready';
        if (this.bg.isConnected) this.syncView();
      },
      () => {
        this.cliStatus = 'missing';
        if (this.bg.isConnected) this.syncView();
      }
    );
  }

  private setHidden(sel: string, hidden: boolean, shown = ''): void {
    this.bg.querySelectorAll<HTMLElement>(sel).forEach((n) => (n.style.display = hidden ? 'none' : shown));
  }

  private suggestedName(): string {
    const port = Number.parseInt(this.model.fields.port.trim(), 10);
    return suggestConnectionName(this.s.wasm, {
      dialect: this.model.engine as SavedConnectionDialect,
      host: this.model.fields.host,
      port: Number.isInteger(port) && port > 0 && port < 65536 ? port : null,
      database: this.model.fields.database,
      user: this.model.fields.user,
      path: this.model.fields.path,
    });
  }

  private effectiveName(): string {
    return this.connectionName.trim() || this.suggestedName();
  }

  private groupLabel(gid: GroupId | null): string {
    if (!gid) return translate('Sem grupo');
    return this.s.connectionsData.groups.find((g) => g.id === gid)?.name ?? translate('Sem grupo');
  }

  /** Campos, string, dropdown, senha e metadados salvos: tudo que depende do model. */
  private syncForm(): void {
    const model = this.model;
    const isFile = model.engine === 'sqlite';
    const connecting = model.status === 'connecting';
    for (const id of CONNECT_NETWORK_ROW_IDS) this.setHidden(`[data-row="${id}"]`, isFile);
    this.setHidden('[data-row="path"]', !isFile);
    if (this.canSave) {
      this.setHidden(`[data-row="${sids.ROW_SAVE_PW}"]`, isFile);
    }
    for (const name of FIELD_NAMES) {
      const el = this.$<HTMLInputElement>(`#db-${name}`);
      if (el.value !== model.fields[name]) el.value = model.fields[name];
    }
    this.syncTls(connecting);
    this.syncSchemas(connecting);
    const port = DB_ENGINES.find((e) => e.value === model.engine)?.port;
    this.$<HTMLInputElement>('#db-port').placeholder = port ? String(port) : translate('porta padrão');
    this.syncUrl(connecting);

    const revealed = model.passwordRevealed;
    this.pwdInput.type = revealed ? 'text' : 'password';
    this.pwdInput.placeholder =
      this.editingConnection?.password_saved && !this.missingPasswordNotice
        ? translate('Senha salva (deixe vazio para manter)')
        : translate('senha');
    this.pwdToggle.setAttribute('aria-pressed', String(revealed));
    this.pwdToggle.title = translate(revealed ? 'Ocultar senha' : 'Mostrar senha');
    this.pwdToggle.innerHTML = ICON(revealed ? 'EyeOff' : 'Eye', 15);
    this.$<HTMLElement>(`#${ids.ENGINE_VALUE_ID}`).textContent =
      DB_ENGINES.find((e) => e.value === model.engine)?.label ?? '';
    this.trigger.disabled = connecting;
    this.optionEls.forEach((o) => o.setAttribute('aria-selected', String(o.dataset.value === model.engine)));

    if (this.canSave) {
      this.syncSavedMeta(connecting);
    }
  }

  private syncSavedMeta(connecting: boolean): void {
    this.titleEl.textContent = this.editingConnection
      ? translate('Editar conexão · {}', this.editingConnection.name)
      : translate(this.compare ? 'Comparar com banco de dados' : 'Conectar ao banco');

    if (this.nameInput.value !== this.connectionName) {
      this.nameInput.value = this.connectionName;
    }
    this.nameInput.placeholder = this.suggestedName();
    this.nameInput.disabled = connecting;
    this.groupTrigger.disabled = connecting;
    this.groupValueEl.textContent = this.groupLabel(this.selectedGroupId);

    const vaultOk = this.s.keychainAvailable;
    this.savePwCheckbox.disabled = connecting || !vaultOk;
    this.savePwCheckbox.checked = vaultOk && this.savePassword;
    this.savePwLabelEl.textContent = translate(
      this.authRejectedNotice ? 'Atualizar senha salva' : 'Salvar senha no cofre do sistema'
    );
    this.savePwNoteEl.style.display = vaultOk ? 'none' : 'inline';

    this.saveBtn.disabled = connecting;
    this.saveSplitTrigger.style.display = this.editingConnection ? '' : 'none';
    this.saveSplitTrigger.disabled = connecting;
    this.saveAsNewBtn.disabled = connecting;

    this.syncInlineWarnings();
  }

  private syncInlineWarnings(): void {
    const port = Number.parseInt(this.model.fields.port.trim(), 10);
    const parsedPort = Number.isInteger(port) && port > 0 && port < 65536 ? port : null;
    const dialect = this.model.engine as SavedConnectionDialect;
    const dup = findDuplicateConnection(this.s.wasm, this.s.connectionsData, {
      dialect,
      host: this.model.fields.host,
      port: parsedPort,
      database: this.model.fields.database,
      user: this.model.fields.user,
      path: this.model.fields.path,
      exclude_id: this.editingConnection?.id ?? null,
    });
    if (dup) {
      this.warnDupEl.style.display = 'flex';
      this.warnDupEl.innerHTML = `${ICON('TriangleAlert', 13)}<span>${esc(translate('Já existe "{}" com estes dados', dup.name))}</span><button type="button" class="btn sm ghost" id="${sids.WARN_DUP_OPEN_ID}">${esc(translate('Abrir'))}</button>`;
      this.warnDupEl.querySelector(`#${sids.WARN_DUP_OPEN_ID}`)?.addEventListener('click', () => {
        this.savedFeedbackText = '';
        this.missingPasswordNotice = false;
        this.authRejectedNotice = false;
        this.loadConnectionIntoForm(dup);
        this.syncView();
      });
    } else {
      this.warnDupEl.style.display = 'none';
      this.warnDupEl.innerHTML = '';
    }

    const effName = this.effectiveName();
    const clash = hasConnectionNameClash(
      this.s.wasm,
      this.s.connectionsData,
      effName,
      this.selectedGroupId,
      this.editingConnection?.id ?? null
    );
    if (clash) {
      this.warnNameEl.style.display = 'flex';
      this.warnNameEl.innerHTML = `${ICON('TriangleAlert', 13)}<span>${esc(translate('Já existe "{}" neste grupo', effName))}</span>`;
    } else {
      this.warnNameEl.style.display = 'none';
      this.warnNameEl.innerHTML = '';
    }

    const weakTls =
      isRemoteConnection(dialect, this.model.fields.host) &&
      isWeakTls(dialect, this.model.tls, this.model.trustCert);
    if (weakTls) {
      this.warnTlsEl.style.display = 'flex';
      this.warnTlsEl.innerHTML = `${ICON('TriangleAlert', 13)}<span>${esc(translate('TLS fraco em host remoto (a senha pode viajar sem verificação)'))}</span>`;
    } else {
      this.warnTlsEl.style.display = 'none';
      this.warnTlsEl.innerHTML = '';
    }

    if (this.savedFeedbackText) {
      this.saveInlineMsgEl.style.display = 'flex';
      this.saveInlineMsgEl.innerHTML = `${ICON('CircleCheck', 13)}<span>${esc(this.savedFeedbackText)}</span>`;
    } else {
      this.saveInlineMsgEl.style.display = 'none';
      this.saveInlineMsgEl.innerHTML = '';
    }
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
    if (this.urlTimer === undefined && urlInput.value !== model.urlText) urlInput.value = model.urlText;
    urlInput.placeholder = model.urlPlaceholder;
    const invalid = model.urlError !== null;
    urlInput.setAttribute('aria-invalid', String(invalid));
    if (invalid) urlInput.setAttribute('aria-describedby', ids.URL_ERROR_ID);
    else urlInput.removeAttribute('aria-describedby');
    this.urlErrorEl.textContent = model.urlError ? urlErrorMessage(model.urlError) : '';
    this.copyBtn.disabled = connecting;
    this.copyBtn.title = model.passwordRevealed
      ? translate('Copia a string completa, com a senha')
      : translate('Copia a string com a senha mascarada (***)');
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
    this.connectBtn.textContent = connecting
      ? translate('Conectando…')
      : translate(this.compare ? 'Comparar' : 'Conectar');
    const showApply = ready && !this.compare;
    this.insertBtn.style.display = this.replaceBtn.style.display = showApply ? '' : 'none';
    // com o resultado pronto, Substituir/Inserir tomam o lugar de Conectar; voltam a sumir ao mudar o alvo
    this.connectBtn.style.display = showApply ? 'none' : '';
    this.replaceBtn.textContent = model.confirmReplace
      ? translate('Confirmar substituição?')
      : translate('Substituir');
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
    const isMissingPw = this.missingPasswordNotice && model.status === 'idle';
    const isErr = cliStatus === 'missing' || model.status === 'failed' || isMissingPw;
    this.statusEl.style.color = isErr ? 'var(--danger)' : 'var(--muted)';
    this.$<HTMLElement>('#db-ico').style.color = isErr ? 'var(--danger)' : 'var(--ok)';
    this.statusEl.textContent =
      cliStatus === 'checking'
        ? t('Verificando CLI dbml…')
        : cliStatus === 'missing'
          ? t('CLI dbml indisponível. Instale-a ou configure dbmodeling.cliPath.')
          : isMissingPw
            ? translate('Senha salva não encontrada no cofre')
            : model.status === 'connecting'
              ? translate('Conectando e lendo o esquema…')
              : model.status === 'failed'
                ? model.error
                : model.status === 'ready'
                  ? translate(
                      model.tables === 1
                        ? '{} tabela encontrada. Substitua o documento ou insira-a.'
                        : '{} tabelas encontradas. Substitua o documento ou insira-as.',
                      model.tables
                    )
                  : model.status === 'tested'
                    ? model.error
                    : translate('Somente leitura: apenas o catálogo é lido, nunca os seus dados.');
  }

  private syncError(connecting: boolean): void {
    const model = this.model;
    const failed = model.status === 'failed';
    const hasDetail =
      failed && model.errorDetail.trim().length > 0 && model.errorDetail.trim() !== model.error.trim();
    const offerTlsRequire =
      failed &&
      model.engine !== 'sqlite' &&
      model.tls !== TLS_MODE.REQUIRE &&
      isTlsCertError(model.errorDetail);
    this.errExtraEl.style.display = hasDetail || offerTlsRequire ? 'flex' : 'none';
    this.useTlsRequireBtn.style.display = offerTlsRequire ? '' : 'none';
    this.useTlsRequireBtn.disabled = connecting;
    this.errToggleBtn.style.display = hasDetail ? '' : 'none';
    this.errToggleBtn.textContent = translate(model.showErrorDetails ? 'Ocultar detalhes' : 'Detalhes');
    this.errDetailEl.style.display = hasDetail && model.showErrorDetails ? 'block' : 'none';
    this.errDetailEl.textContent = hasDetail ? model.errorDetail : '';
  }

  // ── nome e grupo ──

  private renderGroupOptions(): void {
    const groups = [...this.s.connectionsData.groups].sort((a, b) => a.name.localeCompare(b.name));
    const options = [
      `<div class="mi" role="option" data-group-opt="" aria-selected="${this.selectedGroupId === null}">${esc(translate('Sem grupo'))}</div>`,
      ...groups.map(
        (g) =>
          `<div class="mi" role="option" data-group-opt="${esc(g.id)}" aria-selected="${this.selectedGroupId === g.id}">${esc(g.name)}</div>`
      ),
      `<hr><div class="mi" role="option" data-group-opt="__new__">${ICON('FolderPlus', 13)}<span>${esc(translate('Novo grupo…'))}</span></div>`,
    ];
    this.groupListEl.innerHTML = options.join('');
    this.groupListEl.querySelectorAll<HTMLElement>('[data-group-opt]').forEach((opt) => {
      opt.addEventListener('mousedown', (e) => e.preventDefault());
      opt.addEventListener('click', () => {
        const val = opt.dataset.groupOpt ?? '';
        this.closeGroupList();
        if (val === '__new__') {
          this.groupNewRow.style.display = 'flex';
          this.groupNewInput.value = '';
          this.groupNewInput.focus();
          return;
        }
        this.selectedGroupId = val || null;
        this.savedFeedbackText = '';
        this.syncForm();
      });
    });
  }

  private openGroupList(): void {
    if (this.groupTrigger.disabled) return;
    this.renderGroupOptions();
    this.groupListOpen = true;
    this.groupListEl.hidden = false;
    this.groupTrigger.setAttribute('aria-expanded', 'true');
  }

  private closeGroupList(refocus = false): void {
    this.groupListOpen = false;
    this.groupListEl.hidden = true;
    this.groupTrigger.setAttribute('aria-expanded', 'false');
    if (refocus) this.groupTrigger.focus();
  }

  private async confirmInlineNewGroup(): Promise<void> {
    const name = this.groupNewInput.value.trim();
    this.groupNewRow.style.display = 'none';
    if (!name) return;
    const created = await this.ctx.connections.createGroup(name);
    if (created && this.bg.isConnected) {
      this.selectedGroupId = created.id;
      this.syncForm();
    }
  }

  private bindNameAndGroup(): void {
    this.nameInput.addEventListener('input', () => {
      this.connectionName = this.nameInput.value;
      this.savedFeedbackText = '';
      this.syncInlineWarnings();
    });
    this.groupTrigger.addEventListener('click', () =>
      this.groupListOpen ? this.closeGroupList() : this.openGroupList()
    );
    this.groupTrigger.addEventListener('blur', () => {
      if (this.groupListOpen) this.closeGroupList(false);
    });
    this.groupTrigger.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && this.groupListOpen) {
        e.preventDefault();
        e.stopPropagation();
        this.closeGroupList(true);
      } else if ((e.key === 'Enter' || e.key === ' ' || e.key === 'ArrowDown') && !this.groupListOpen) {
        e.preventDefault();
        e.stopPropagation();
        this.openGroupList();
      }
    });
    this.groupNewConfirm.addEventListener('click', () => void this.confirmInlineNewGroup());
    this.groupNewInput.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        e.stopPropagation();
        void this.confirmInlineNewGroup();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        this.groupNewRow.style.display = 'none';
        this.groupTrigger.focus();
      }
    });
    this.savePwCheckbox.addEventListener('change', () => {
      this.savePassword = this.savePwCheckbox.checked;
      this.savedFeedbackText = '';
    });
    this.saveSplitTrigger.addEventListener('click', (e) => {
      e.stopPropagation();
      const open = !this.saveSplitMenu.hidden;
      this.saveSplitMenu.hidden = open;
      this.saveSplitTrigger.setAttribute('aria-expanded', String(!open));
    });
    this.saveAsNewBtn.addEventListener('click', () => {
      this.saveSplitMenu.hidden = true;
      this.saveSplitTrigger.setAttribute('aria-expanded', 'false');
      void this.saveConnection(true);
    });
    this.saveBtn.addEventListener('click', () => void this.saveConnection(false));
  }

  // ── campo Schemas (chips + dropdown inline) ──

  private schemaOptions(): string[] {
    return filterSchemas(this.model.availableSchemas, this.schemasInput.value);
  }

  private syncSchemas(connecting: boolean): void {
    const { schemas } = this.model.fields;
    const loaded = this.model.availableSchemas;
    this.schemasInput.disabled = connecting;
    this.schemasInput.placeholder = schemas.length === 0 ? translate('todos os schemas (ou: public, sales)') : '';
    this.schemasChipsEl.innerHTML = schemas
      .map((name) => {
        const missing = loaded.length > 0 && !loaded.includes(name);
        const label = esc(translate('Remover schema {}', name));
        return `<span class="chip${missing ? ` ${ids.SCHEMA_CHIP_MISSING_CLASS}` : ''}" role="listitem" ${ids.SCHEMA_CHIP_ATTR}="${esc(name)}"${
          missing ? ` title="${esc(translate('Schema não encontrado neste servidor'))}"` : ''
        }><span class="chip-name">${esc(name)}</span><button type="button" class="chip-x" ${ids.SCHEMA_REMOVE_ATTR}="${esc(name)}" aria-label="${label}" title="${label}" tabindex="-1"${
          connecting ? ' disabled' : ''
        }>${ICON('X', 11)}</button></span>`;
      })
      .join('');
    if (loaded.length === 0 || connecting) this.closeSchemaList();
    else this.renderSchemaList();
  }

  private renderSchemaList(): void {
    const options = this.schemaOptions();
    if (this.schemasActive >= options.length) this.schemasActive = options.length - 1;
    const show = this.schemasOpen && options.length > 0;
    const selected = new Set(this.model.fields.schemas);
    this.schemasListEl.innerHTML = options
      .map((name, i) => {
        const on = selected.has(name);
        return `<div class="mi${i === this.schemasActive ? ' on' : ''}" role="option" id="${ids.SCHEMAS_OPTION_ID_PREFIX}${i}" ${ids.SCHEMA_OPTION_ATTR}="${esc(name)}" aria-selected="${on}"><span class="mk" aria-hidden="true">${on ? SCHEMA_CHECK_MARK : ''}</span><span>${esc(name)}</span></div>`;
      })
      .join('');
    this.schemasListEl.hidden = !show;
    this.schemasInput.setAttribute('aria-expanded', String(show));
    if (show && this.schemasActive >= 0) {
      this.schemasInput.setAttribute('aria-activedescendant', `${ids.SCHEMAS_OPTION_ID_PREFIX}${this.schemasActive}`);
      this.schemasListEl.querySelector('.on')?.scrollIntoView?.({ block: 'nearest' });
    } else {
      this.schemasInput.removeAttribute('aria-activedescendant');
    }
  }

  private openSchemaList(): void {
    if (this.schemasInput.disabled || this.model.availableSchemas.length === 0) return;
    this.schemasOpen = true;
    this.renderSchemaList();
  }

  private closeSchemaList(): void {
    this.schemasOpen = false;
    this.schemasActive = NO_ACTIVE_OPTION;
    this.schemasListEl.hidden = true;
    this.schemasInput.setAttribute('aria-expanded', 'false');
    this.schemasInput.removeAttribute('aria-activedescendant');
  }

  /** Edição dos chips: o resultado antigo deixa de valer e o resumo do rodapé acompanha. */
  private schemasEdited(): void {
    this.savedFeedbackText = '';
    this.syncView();
  }

  private toggleSchemaAt(index: number): void {
    const name = this.schemaOptions()[index];
    if (name === undefined) return;
    this.flushUrl();
    this.model.toggleSchema(name);
    this.schemasInput.value = '';
    this.schemasActive = this.model.availableSchemas.indexOf(name);
    this.schemasEdited();
  }

  /** O que está digitado vira chip(s); vazio não faz nada. */
  private commitSchemaText(): void {
    this.flushUrl();
    this.model.addSchemas(this.schemasInput.value);
    this.schemasInput.value = '';
    this.schemasActive = NO_ACTIVE_OPTION;
    this.schemasEdited();
  }

  /** Antes de conectar/testar/salvar: texto ainda no input não pode ficar de fora. */
  private flushSchemaText(): void {
    if (this.schemasInput.value.trim() === '') return;
    this.model.addSchemas(this.schemasInput.value);
    this.schemasInput.value = '';
    this.syncForm();
  }

  private moveSchemaActive(step: 1 | -1): void {
    const count = this.schemaOptions().length;
    if (count === 0) return;
    if (this.schemasActive === NO_ACTIVE_OPTION) this.schemasActive = step === 1 ? 0 : count - 1;
    else this.schemasActive = Math.min(count - 1, Math.max(0, this.schemasActive + step));
  }

  private onSchemasKey(e: KeyboardEvent): void {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const input = this.schemasInput;
    const stop = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp':
        if (this.model.availableSchemas.length === 0) return;
        stop();
        if (!this.schemasOpen) this.schemasOpen = true;
        this.moveSchemaActive(e.key === 'ArrowDown' ? 1 : -1);
        this.renderSchemaList();
        break;
      case 'Enter':
        if (this.schemasOpen && this.schemasActive !== NO_ACTIVE_OPTION) {
          stop();
          this.toggleSchemaAt(this.schemasActive);
        } else if (input.value.trim() !== '') {
          stop();
          this.commitSchemaText();
        }
        // campo vazio e nada destacado: Enter segue para o diálogo (conectar)
        break;
      case SCHEMA_SEPARATOR:
        stop();
        this.commitSchemaText();
        break;
      case 'Escape':
        if (!this.schemasOpen) return;
        stop();
        this.closeSchemaList();
        break;
      case 'Backspace':
        if (input.value !== '' || this.model.fields.schemas.length === 0) return;
        stop();
        this.flushUrl();
        this.model.removeLastSchema();
        this.schemasEdited();
        break;
      case 'Tab':
        this.closeSchemaList();
        break;
    }
  }

  private bindSchemas(): void {
    const input = this.schemasInput;
    input.addEventListener('focus', () => this.openSchemaList());
    input.addEventListener('blur', () => this.closeSchemaList());
    input.addEventListener('click', () => this.openSchemaList());
    input.addEventListener('input', () => {
      this.flushUrl();
      if (input.value.includes(SCHEMA_SEPARATOR)) {
        this.commitSchemaText();
        return;
      }
      this.schemasActive = NO_ACTIVE_OPTION;
      this.openSchemaList();
      this.renderSchemaList();
    });
    input.addEventListener('keydown', (e) => this.onSchemasKey(e));
    this.schemasBox.addEventListener('click', (e) => {
      const remove = (e.target as HTMLElement).closest<HTMLElement>(`[${ids.SCHEMA_REMOVE_ATTR}]`);
      if (remove) {
        this.flushUrl();
        this.model.removeSchema(remove.getAttribute(ids.SCHEMA_REMOVE_ATTR) ?? '');
        this.schemasEdited();
      }
      if (!input.disabled) input.focus();
    });
    this.schemasListEl.addEventListener('mousedown', (e) => e.preventDefault());
    this.schemasListEl.addEventListener('click', (e) => {
      const opt = (e.target as HTMLElement).closest<HTMLElement>(`[${ids.SCHEMA_OPTION_ATTR}]`);
      if (!opt) return;
      const index = [...this.schemasListEl.children].indexOf(opt);
      if (index >= 0) this.toggleSchemaAt(index);
    });
  }

  // ── dropdown do banco ──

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
    const stop = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    if (!this.listOpen) {
      if (['Enter', ' ', 'ArrowDown', 'ArrowUp'].includes(e.key)) {
        stop();
        this.openList();
      }
      return;
    }
    switch (e.key) {
      case 'ArrowDown':
        stop();
        this.setActive(nextEnabledOption(this.optionsState(), this.activeOption, 1));
        break;
      case 'ArrowUp':
        stop();
        this.setActive(nextEnabledOption(this.optionsState(), this.activeOption, -1));
        break;
      case 'Home':
        stop();
        this.setActive(nextEnabledOption(this.optionsState(), this.activeOption, 'first'));
        break;
      case 'End':
        stop();
        this.setActive(nextEnabledOption(this.optionsState(), this.activeOption, 'last'));
        break;
      case 'Enter':
      case ' ':
        stop();
        this.chooseOption(this.activeOption);
        break;
      case 'Escape':
        stop();
        this.closeList();
        break;
      case 'Tab':
        this.closeList(false);
        break;
    }
  }

  private bindEngineDropdown(): void {
    const trigger = this.trigger;
    trigger.addEventListener('click', () => (this.listOpen ? this.closeList() : this.openList()));
    trigger.addEventListener('keyup', (e) => {
      if (e.key === ' ') e.preventDefault();
    });
    trigger.addEventListener('keydown', (e) => this.onTriggerKey(e));
    trigger.addEventListener('blur', () => {
      if (this.listOpen) this.closeList(false);
    });
    this.optionEls.forEach((o, i) => {
      o.addEventListener('mousedown', (e) => e.preventDefault());
      o.addEventListener('mousemove', () => {
        if (o.getAttribute('aria-disabled') !== 'true') this.setActive(i);
      });
      o.addEventListener('click', () => this.chooseOption(i));
    });
  }

  // ── campos, string e senha ──

  private bindFields(): void {
    for (const name of FIELD_NAMES) {
      this.$<HTMLInputElement>(`#db-${name}`).addEventListener('input', (e) => {
        this.flushUrl();
        this.model.setField(name, (e.target as HTMLInputElement).value);
        this.savedFeedbackText = '';
        this.syncView();
      });
    }
    this.$<HTMLInputElement>(`#${TLS_TOGGLE_ID}`).addEventListener('change', (e) => {
      this.flushUrl();
      const on = (e.target as HTMLInputElement).checked;
      this.model.setTrustCert(false);
      this.model.setTls(on ? TLS_MODE.REQUIRE : TLS_MODE.DISABLE);
      this.savedFeedbackText = '';
      this.syncView();
    });
    this.$<HTMLInputElement>(`#${TLS_VERIFY_ID}`).addEventListener('change', (e) => {
      this.flushUrl();
      const verify = (e.target as HTMLInputElement).checked;
      this.model.setTrustCert(false);
      this.model.setTls(verify ? TLS_MODE.VERIFY : TLS_MODE.REQUIRE);
      this.savedFeedbackText = '';
      this.syncForm();
    });
  }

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
    this.syncView();
  }

  private scheduleUrl(delay: number, commit: boolean): void {
    window.clearTimeout(this.urlTimer);
    this.urlTimer = window.setTimeout(() => this.applyUrl(commit), delay);
  }

  private bindUrl(): void {
    this.urlInput.addEventListener('input', () => this.scheduleUrl(URL_PARSE_DEBOUNCE_MS, false));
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
    this.s.connectDialog = {
      bg: this.bg,
      togglePassword: () => {
        this.togglePassword();
        this.pwdToggle.focus();
      },
    };
  }

  private bindCopy(): void {
    this.copyBtn.addEventListener('click', () => {
      this.flushUrl();
      void copyText(this.model.urlForCopy()).then((ok) => {
        if (!this.bg.isConnected) return;
        if (!ok) {
          this.ctx.chrome.toast(translate('Não foi possível copiar a string.'));
          return;
        }
        const label = this.$<HTMLElement>(`#${ids.URL_COPY_LABEL_ID}`);
        label.textContent = translate('Copiado');
        window.clearTimeout(this.copyTimer);
        this.copyTimer = window.setTimeout(() => {
          label.textContent = translate('Copiar string');
        }, COPY_FEEDBACK_MS);
      });
    });
  }

  // ── salvar conexão (D9, sem exigir teste e sem fechar o diálogo) ──

  private async saveConnection(asNew: boolean): Promise<void> {
    if (!this.canSave || this.model.status === 'connecting') return;
    this.flushUrl();
    this.flushSchemaText();
    const req = this.model.buildRequest();
    const name = this.effectiveName();
    const shouldSavePw =
      this.s.keychainAvailable && this.savePassword && req.dialect !== 'sqlite' && req.password.length > 0;

    let saved: SavedConnection | null = null;
    if (!this.editingConnection || asNew) {
      saved = await this.ctx.connections.createConnection({
        name,
        group: this.selectedGroupId,
        dialect: req.dialect,
        host: req.host,
        port: req.port,
        database: req.database,
        user: req.user,
        path: req.path,
        schemas: [...req.schemas],
        tls: req.tls ?? TLS_MODE.AUTO,
        trust_server_certificate: req.trust_server_certificate,
        ...(shouldSavePw ? { password: req.password, save_password: true } : { save_password: false }),
      });
    } else {
      const clearPw = !this.savePassword && this.editingConnection.password_saved && req.password.length === 0;
      saved = await this.ctx.connections.updateConnection(this.editingConnection.id, {
        name,
        group: this.selectedGroupId,
        dialect: req.dialect,
        host: req.host,
        port: req.port,
        database: req.database,
        user: req.user,
        path: req.path,
        schemas: [...req.schemas],
        tls: req.tls ?? TLS_MODE.AUTO,
        trust_server_certificate: req.trust_server_certificate,
        ...(shouldSavePw ? { password: req.password, password_saved: true } : {}),
        ...(clearPw ? { clear_password: true, password_saved: false } : {}),
      });
    }

    if (!saved || !this.bg.isConnected) return;
    this.editingConnection = saved;
    this.connectionName = saved.name;
    this.selectedGroupId = saved.group;
    this.missingPasswordNotice = false;
    this.authRejectedNotice = false;
    this.savedFeedbackText = translate('Salvo em {}', this.groupLabel(saved.group));
    this.model.setField('password', '');
    this.syncView();
  }

  // ── rede e aplicação do resultado ──

  private canUseSavedIdForNetwork(): boolean {
    if (!this.editingConnection) return false;
    const c = this.editingConnection;
    const req = this.model.buildRequest();
    if (req.password.length > 0) return false;
    if (c.dialect !== 'sqlite' && !c.password_saved) return false;
    return (
      c.dialect === req.dialect &&
      c.host.trim() === req.host.trim() &&
      (c.port ?? null) === (req.port ?? null) &&
      c.database.trim() === req.database.trim() &&
      c.user.trim() === req.user.trim() &&
      c.path.trim() === req.path.trim() &&
      (c.tls ?? TLS_MODE.AUTO) === (req.tls ?? TLS_MODE.AUTO) &&
      c.trust_server_certificate === req.trust_server_certificate
    );
  }

  private buildPayload(forCompare: boolean): { payload: IntrospectPayload; explicitReq: IntrospectRequest } {
    this.flushUrl();
    this.flushSchemaText();
    const explicitReq = this.model.buildRequest();
    if (forCompare) explicitReq.constraint_names = true;
    if (this.canUseSavedIdForNetwork() && this.editingConnection) {
      const byId: IntrospectByIdRequest = {
        connection_id: this.editingConnection.id,
        schemas: [...this.model.fields.schemas],
        ...(forCompare ? { constraint_names: true } : {}),
      };
      return { payload: byId, explicitReq };
    }
    return { payload: explicitReq, explicitReq };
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
      if (g.cancelled) {
        model.cancel();
      } else if (g.timedOut) {
        model.fail(
          translate(
            'A conexão demorou mais de {} s e foi cancelada. Confira o host e a porta.',
            INTROSPECT_TIMEOUT_MS / 1000
          )
        );
      } else {
        const apiErr = e as Partial<ConnectionsApiError> | null;
        if (apiErr?.code === 'password_missing' && this.editingConnection) {
          this.missingPasswordNotice = true;
          this.editingConnection = { ...this.editingConnection, password_saved: false };
          this.savePassword = false;
          model.cancel();
          this.pwdInput.focus();
        } else {
          const raw = e instanceof Error ? e.message : String(e);
          model.fail(connectionHint(raw, dialect === 'sqlite'), raw);
        }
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
    const { payload, explicitReq } = this.buildPayload(false);
    return this.run(
      explicitReq.dialect,
      (signal) => testConnection(payload, signal),
      (r) => this.model.finishTest(r.server, r.schemas)
    );
  }

  private async connect(): Promise<void> {
    const { payload, explicitReq } = this.buildPayload(this.compare);
    this.model.hidePassword();
    await this.run(
      explicitReq.dialect,
      (signal) => this.introspect(payload, signal),
      (r) => {
        this.model.finish(r);
        if (!this.model.canApply()) return;
        // Se estava atualizando senha recusada, só grava no cofre depois que a conexão deu certo
        if (this.authRejectedNotice && this.editingConnection && this.savePassword && explicitReq.password) {
          void this.ctx.connections.updateConnection(
            this.editingConnection.id,
            { password: explicitReq.password, password_saved: true },
            false
          );
          this.authRejectedNotice = false;
        }
        if (this.editingConnection) {
          this.ctx.connections.setSavedDocOrigin(this.editingConnection);
          this.lastConnectedUnsaved = null;
        } else {
          this.lastConnectedUnsaved = explicitReq;
        }
        if (this.compare) this.startCompare(explicitReq);
        else if (this.s.source.trim().length === 0) this.applyToEmptyDocument();
      }
    );
  }

  /** Documento vazio: não há o que confirmar, então aplica direto e fecha. */
  private applyToEmptyDocument(): void {
    const warnings = [...this.model.warnings];
    this.applyMode('replace');
    if (warnings.length) this.ctx.chrome.toast(warnings.join(' '));
  }

  private startCompare(req: IntrospectRequest): void {
    const { dbml, warnings } = this.model;
    this.model.close();
    this.ctx.overlays.closeModal();
    this.ctx.diffs.startDatabaseDiff(dbml, {
      label: this.editingConnection?.name ?? databaseLabel(req),
      dialect: req.dialect,
      schemas: req.schemas,
    });
    if (warnings.length) this.ctx.chrome.toast(warnings.join(' '));
    else if (this.lastConnectedUnsaved && this.canSave) {
      this.ctx.connections.recordUnsavedOriginAndPrompt(this.lastConnectedUnsaved);
    }
  }

  /** Durante a conexão, Cancelar/Esc/X só abortam a chamada; fora dela, fecham o modal. */
  private dismiss(): void {
    if (this.guard) {
      this.guard.cancel();
      return;
    }
    this.model.close();
    this.ctx.overlays.closeModal();
  }

  private applyMode(mode: 'insert' | 'replace'): void {
    const model = this.model;
    if (!model.canApply() || (mode === 'insert' && this.ctx.importSql.importConflicts(model.dbml).length)) {
      return;
    }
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
    if (this.lastConnectedUnsaved && this.canSave) {
      this.ctx.connections.recordUnsavedOriginAndPrompt(this.lastConnectedUnsaved);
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
        return;
      }
      if (isPrimaryModifier(e) || e.ctrlKey || e.metaKey) {
        const k = e.key.toLowerCase();
        if (k === 's') {
          e.preventDefault();
          e.stopPropagation();
          void this.saveConnection(e.shiftKey && !!this.editingConnection);
          return;
        }
        if (e.key === 'Enter') {
          e.preventDefault();
          e.stopPropagation();
          void this.connect();
          return;
        }
      }
      if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT') {
        e.preventDefault();
        void this.connect();
      }
    });
  }
}
