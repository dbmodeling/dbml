/* @ts-self-types="./dbml_wasm.d.ts" */

/**
 * Sessão Wasm: analisa o DBML uma vez por versão de texto e roteia arestas sem reparse.
 *
 * O JS deve chamar `free()` quando descartar a sessão (`Workbench.destroy()`).
 */
export class Session {
    __destroy_into_raw() {
        const ptr = this.__wbg_ptr;
        this.__wbg_ptr = 0;
        SessionFinalization.unregister(this);
        return ptr;
    }
    free() {
        const ptr = this.__destroy_into_raw();
        wasm.__wbg_session_free(ptr, 0);
    }
    /**
     * Número de análises completas feitas por esta sessão (diagnóstico/testes).
     * @returns {number}
     */
    get analysis_count() {
        const ret = wasm.session_analysis_count(this.__wbg_ptr);
        return ret >>> 0;
    }
    /**
     * Mesmo retorno de `parse_and_analyze(source)`; reanalisa só se `source` mudou.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if JSON serialization fails.
     * @param {string} source
     * @returns {any}
     */
    analyze(source) {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.session_analyze(this.__wbg_ptr, ptr0, len0);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Auto-layout (`{ positions }`) com os grupos recolhidos como blocos (D7). `positions` são as
     * posições atuais (guiam o arranjo interno dos grupos recolhidos); não altera nada na sessão.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if JSON serialization fails.
     * @param {string} source
     * @param {any} positions_js
     * @returns {any}
     */
    auto_layout(source, positions_js) {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.session_auto_layout(this.__wbg_ptr, ptr0, len0, positions_js);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Mesmo retorno de `compute_scene(source, positions)`, reaproveitando a análise da versão.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if JSON serialization fails.
     * @param {string} source
     * @param {any} positions_js
     * @returns {any}
     */
    compute_scene(source, positions_js) {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.session_compute_scene(this.__wbg_ptr, ptr0, len0, positions_js);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Como `compute_scene`, mas com todos os grupos expandidos e sem alterar o estado da sessão:
     * o Modo Comparar nunca esconde diferenças (D9).
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if JSON serialization fails.
     * @param {string} source
     * @param {any} positions_js
     * @returns {any}
     */
    compute_scene_expanded(source, positions_js) {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.session_compute_scene_expanded(this.__wbg_ptr, ptr0, len0, positions_js);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Cria uma sessão vazia.
     */
    constructor() {
        const ret = wasm.session_new();
        this.__wbg_ptr = ret;
        SessionFinalization.register(this, this.__wbg_ptr, this);
        return this;
    }
    /**
     * Arestas roteadas (`RoutedEdge[]`) para `positions`, sem reanalisar. Barato o bastante
     * para rodar a cada quadro do arrasto. Exige `analyze`/`compute_scene` prévio.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if there is no analysed document yet, `positions_js` is not
     * a `{name: {x, y}}` object, or JSON serialization fails.
     * @param {any} positions_js
     * @returns {any}
     */
    route_edges(positions_js) {
        const ret = wasm.session_route_edges(this.__wbg_ptr, positions_js);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Ligações agrupadas (`GroupedLink[]`) que tocam os blocos, para `positions`, sem reanalisar.
     * Exige `analyze`/`compute_scene` prévio.
     *
     * # Errors
     *
     * Same as `route_edges`.
     * @param {any} positions_js
     * @returns {any}
     */
    route_grouped_links(positions_js) {
        const ret = wasm.session_route_grouped_links(this.__wbg_ptr, positions_js);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Arestas de linhagem (`RoutedLineageEdge[]`) para `positions`, nas mesmas condições de
     * `route_edges`.
     *
     * # Errors
     *
     * Same as `route_edges`.
     * @param {any} positions_js
     * @returns {any}
     */
    route_lineage_edges(positions_js) {
        const ret = wasm.session_route_lineage_edges(this.__wbg_ptr, positions_js);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Grupos recolhidos (`string[]` com nomes de `TableGroup`): valem para `compute_scene`, as
     * rotas e o auto-layout seguintes, sem reanalisar. Nome inexistente é ignorado; lista vazia
     * expande tudo. O estado salvo (sidecar) é de quem chama.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if `groups_js` is not a list of strings.
     * @param {any} groups_js
     */
    set_collapsed_groups(groups_js) {
        const ret = wasm.session_set_collapsed_groups(this.__wbg_ptr, groups_js);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * Nível de detalhe dos cartões: `{ default?: "full" | "keys_only" | "collapsed", tables?: { tabela: nível } }`
     * (aceita também o formato legado `{ tabela: "keys" | "header" }`). Vale para `compute_scene` e as rotas
     * seguintes, sem reanalisar.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if `levels_js` cannot be deserialized as a [`DetailConfig`].
     * @param {any} levels_js
     */
    set_detail(levels_js) {
        const ret = wasm.session_set_detail(this.__wbg_ptr, levels_js);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * Posições com as tabelas de `group` deslocadas por `(dx, dy)`, para arrastar o bloco de um
     * grupo recolhido (D4).
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if there is no analysed document yet, `positions_js` is not
     * a `{name: {x, y}}` object, or JSON serialization fails.
     * @param {any} positions_js
     * @param {string} group
     * @param {number} dx
     * @param {number} dy
     * @returns {any}
     */
    translate_group(positions_js, group, dx, dy) {
        const ptr0 = passStringToWasm0(group, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.session_translate_group(this.__wbg_ptr, positions_js, ptr0, len0, dx, dy);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
}
if (Symbol.dispose) Session.prototype[Symbol.dispose] = Session.prototype.free;

/**
 * Aplica um comando semântico e gera o patch textual mínimo com metadados de UI.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if `command_js` cannot be deserialized or serialization fails.
 * @param {string} source
 * @param {any} command_js
 * @returns {any}
 */
export function apply_command(source, command_js) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.apply_command(ptr0, len0, command_js);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Applies an [`Op`] to `state_json` and returns `{ state, applied }`.
 *
 * # Errors
 *
 * Throws `{ code, message }` if `state_json` or `op_val` is invalid, if `state_json` has a
 * future version, or if `op_val` attempts to save an unsupported dialect.
 * @param {string} state_json
 * @param {any} op_val
 * @returns {any}
 */
export function apply_saved_op(state_json, op_val) {
    const ptr0 = passStringToWasm0(state_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.apply_saved_op(ptr0, len0, op_val);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Alinha ou distribui cartões: recebe `{x, y, w, h}[]` e devolve `{x, y}[]` na mesma ordem.
 *
 * `how`: `left`, `center_x`, `right`, `top`, `center_y`, `bottom`, `distribute_x` ou
 * `distribute_y`.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if `how` is unknown or `cards_js` is not a list of rectangles.
 * @param {any} cards_js
 * @param {string} how
 * @returns {any}
 */
export function arrange_cards(cards_js, how) {
    const ptr0 = passStringToWasm0(how, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.arrange_cards(cards_js, ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Leva para o texto do modelo o lado do banco de `changes`, um `SchemaDiff` (ou parte dele)
 * devolvido por [`drift_report`]. Devolve o texto novo, com edições mínimas.
 *
 * # Errors
 *
 * Retorna erro se `changes` não for um `SchemaDiff` ou se o modelo tiver erros de DBML.
 * @param {string} model
 * @param {any} changes
 * @returns {string}
 */
export function bring_to_model(model, changes) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(model, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.bring_to_model(ptr0, len0, changes);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Executa o algoritmo de auto-layout oficial (`auto_layout_schema`: `layout::layered` ou `layout::clustered`).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 * @param {string} source
 * @param {any} _params_js
 * @returns {any}
 */
export function compute_layout(source, _params_js) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.compute_layout(ptr0, len0, _params_js);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Calcula toda a cena geométrica (posições de tabelas, caixas de grupos, FKs, polilinhas ortogonais SVG).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 * @param {string} source
 * @param {any} positions_js
 * @returns {any}
 */
export function compute_scene(source, positions_js) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.compute_scene(ptr0, len0, positions_js);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Deslocamento (x e y) das cópias dos cartões em `sources` (`{x, y}[]`) que não cai exatamente
 * sobre nenhum cartão de `taken` (`{x, y}[]`): colar de novo forma uma cascata.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if an argument is not a list of points.
 * @param {any} sources_js
 * @param {any} taken_js
 * @returns {number}
 */
export function copy_offset(sources_js, taken_js) {
    const ret = wasm.copy_offset(sources_js, taken_js);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0];
}

/**
 * Texto DBML das tabelas `names` para a área de transferência, com as relações entre elas e os
 * enums e `TablePartial`s que usam; `undefined` se nenhuma existe. Cole com `paste_tables`.
 * @param {string} source
 * @param {string[]} names
 * @returns {string | undefined}
 */
export function copy_tables(source, names) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArrayJsValueToWasm0(names, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.copy_tables(ptr0, len0, ptr1, len1);
    let v3;
    if (ret[0] !== 0) {
        v3 = getStringFromWasm0(ret[0], ret[1]);
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v3;
}

/**
 * Compara dois textos DBML estruturalmente (base vs. head).
 *
 * Retorna `{ diff, summary }`: `diff` é o `SchemaDiff` (`tables`, `enums`, `refs`; cada
 * mudança é `{ kind: "added" | "removed" | "modified", value }`) e `summary` é `{ added, removed, modified }` (`SchemaDiff::summary`). Itens casados por nome, sem
 * heurística de rename.
 *
 * # Errors
 *
 * Retorna erro com prefixo `base` ou `head` se o respectivo texto tiver diagnósticos de
 * severidade erro, ou se a serialização falhar.
 * @param {string} base_source
 * @param {string} head_source
 * @returns {any}
 */
export function diff_dbml(base_source, head_source) {
    const ptr0 = passStringToWasm0(base_source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(head_source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.diff_dbml(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Compara o modelo com o catálogo de um banco (`dbml import --url ... --constraint-names`).
 *
 * Mesmo formato de [`diff_dbml`], do banco (base) para o modelo (head): `added` só existe no
 * modelo, e `removed`, só no banco. Sem `schemas`, valem os schemas que o modelo usa.
 *
 * # Errors
 *
 * Retorna erro com prefixo `base` (banco) ou `head` (modelo) se o texto tiver erros.
 * @param {string} model
 * @param {string} database
 * @param {string} dialect
 * @param {string[]} schemas
 * @returns {any}
 */
export function drift_report(model, database, dialect, schemas) {
    const ptr0 = passStringToWasm0(model, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(database, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(dialect, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passArrayJsValueToWasm0(schemas, wasm.__wbindgen_malloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.drift_report(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Exports DBML `source` to a self-contained static HTML documentation page.
 *
 * When `svg` is empty, an SVG diagram is rendered automatically from the auto-layout scene.
 * @param {string} source
 * @param {string} title
 * @param {string} svg
 * @returns {string}
 */
export function export_docs_html(source, title, svg) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(title, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(svg, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.export_docs_html(ptr0, len0, ptr1, len1, ptr2, len2);
        deferred4_0 = ret[0];
        deferred4_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Exports DBML `source` to structured Markdown documentation (table index, Mermaid ER diagram,
 * columns, indexes, relationships, enums, and notes).
 * @param {string} source
 * @param {string} title
 * @returns {string}
 */
export function export_docs_markdown(source, title) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(title, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.export_docs_markdown(ptr0, len0, ptr1, len1);
        deferred3_0 = ret[0];
        deferred3_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Exports DBML `source` to SQL DDL for the requested `dialect`
 * (`postgres`, `mysql`, `sqlite`, `sqlserver`/`mssql`, `oracle`).
 *
 * # Errors
 *
 * Returns an error if `dialect` is not recognized.
 * @param {string} source
 * @param {string} dialect
 * @returns {string}
 */
export function export_sql_ddl(source, dialect) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(dialect, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.export_sql_ddl(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Exports SQL DDL for `dialect`, optionally appending `INSERT` seed statements for non-`[example]`
 * `Records` blocks (D8).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if `dialect` is unknown or `source` has errors.
 * @param {string} source
 * @param {string} dialect
 * @param {boolean} include_records
 * @returns {string}
 */
export function export_sql_with_records(source, dialect, include_records) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(dialect, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.export_sql_with_records(ptr0, len0, ptr1, len1, include_records);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Finds an existing saved connection matching `candidate_val`, or `null` if none matches.
 *
 * # Errors
 *
 * Throws `{ code, message }` if `state_val` or `candidate_val` cannot be deserialized, or if
 * serialization fails.
 * @param {any} state_val
 * @param {any} candidate_val
 * @returns {any}
 */
export function find_duplicate_connection(state_val, candidate_val) {
    const ret = wasm.find_duplicate_connection(state_val, candidate_val);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Lugar livre para um cartão novo (#230/#251): `card` (`{x, y, w, h}`) traz o ponto desejado e o
 * tamanho; o resultado (`{x, y}`) não encosta em nenhum de `obstacles` (`{x, y, w, h}[]`) e fica,
 * se der, inteiro dentro de `visible` (`{x, y, w, h}` ou `null`). Ver [`layout::find_free_spot`].
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if any argument fails deserialization.
 * @param {any} card_js
 * @param {any} obstacles_js
 * @param {any} visible_js
 * @returns {any}
 */
export function find_free_spot(card_js, obstacles_js, visible_js) {
    const ret = wasm.find_free_spot(card_js, obstacles_js, visible_js);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Destino da FK de `table.column`: `{ kind: 'inferred' | 'ambiguous' | 'unavailable', ... }`.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if serialization fails.
 * @param {string} source
 * @param {string} table
 * @param {string} column
 * @returns {any}
 */
export function fk_target(source, table, column) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(table, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(column, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.fk_target(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Executa a formatação canônica de código do documento DBML.
 * @param {string} source
 * @returns {string}
 */
export function format_dbml(source) {
    let deferred2_0;
    let deferred2_1;
    try {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.format_dbml(ptr0, len0);
        deferred2_0 = ret[0];
        deferred2_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
    }
}

/**
 * Returns `true` when another connection in `group_id` already uses `name` (case-insensitive, trimmed).
 *
 * # Errors
 *
 * Throws `{ code, message }` (`deserialize_error`) if `state_val` cannot be deserialized.
 * @param {any} state_val
 * @param {string} name
 * @param {string | null} [group_id]
 * @param {string | null} [exclude_id]
 * @returns {boolean}
 */
export function has_connection_name_clash(state_val, name, group_id, exclude_id) {
    const ptr0 = passStringToWasm0(name, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    var ptr1 = isLikeNone(group_id) ? 0 : passStringToWasm0(group_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len1 = WASM_VECTOR_LEN;
    var ptr2 = isLikeNone(exclude_id) ? 0 : passStringToWasm0(exclude_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len2 = WASM_VECTOR_LEN;
    const ret = wasm.has_connection_name_clash(state_val, ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0] !== 0;
}

/**
 * Identifies DBML objects that conflict with an import in append mode.
 * @param {string} existing
 * @param {string} incoming
 * @returns {string[]}
 */
export function import_conflicts(existing, incoming) {
    const ptr0 = passStringToWasm0(existing, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(incoming, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.import_conflicts(ptr0, len0, ptr1, len1);
    var v3 = getArrayJsValueFromWasm0(ret[0], ret[1]);
    wasm.__wbindgen_free(ret[0], ret[1] * 4, 4);
    return v3;
}

/**
 * Imports SQL DDL written for `dialect` (`postgres`, `mysql`, `sqlite`) into DBML.
 *
 * Returns `{ dbml, warnings: [{ line, column, message }] }`. Unsupported or malformed
 * statements never fail the call; they are reported in `warnings`.
 *
 * # Errors
 *
 * Returns an error if `dialect` is not recognized or serialization fails.
 * @param {string} sql
 * @param {string} dialect
 * @returns {any}
 */
export function import_sql_ddl(sql, dialect) {
    const ptr0 = passStringToWasm0(sql, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(dialect, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.import_sql_ddl(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Like [`import_sql_ddl`], for the Insert mode: foreign keys may also reference the tables of
 * `existing` (the DBML of the open document), which are never emitted.
 *
 * # Errors
 *
 * Returns an error if `dialect` is not recognized or serialization fails.
 * @param {string} sql
 * @param {string} dialect
 * @param {string} existing
 * @returns {any}
 */
export function import_sql_ddl_into(sql, dialect, existing) {
    const ptr0 = passStringToWasm0(sql, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(dialect, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(existing, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.import_sql_ddl_into(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Instala o hook de pânico para imprimir a mensagem e localização no `console.error`
 * em vez de falhar silenciosamente com `RuntimeError: unreachable` (#76).
 */
export function install_panic_hook() {
    wasm.install_panic_hook();
}

/**
 * Métricas de geometria: `{card_w, header_h, row_h, group_pad, card_footer_h, row_top_offset,
 * enum_columns, enum_gap_x, enum_base_gap, route_gap, corner_radius}` (px de mundo).
 *
 * # Errors
 *
 * Devolve um erro [`JsValue`] se a serialização JSON falhar.
 * @returns {any}
 */
export function layout_metrics() {
    const ret = wasm.layout_metrics();
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Migrates a legacy VS Code connection string into `{ connection, password }` without storing any
 * password inside `connection`.
 *
 * # Errors
 *
 * Throws `{ code, message }` (`unsupported_dialect`, `invalid_id`, `dialect_mismatch`, or a URL
 * error code). Error messages never contain any password.
 * @param {string} dialect
 * @param {string} connection_string
 * @param {string} id
 * @param {string | null} [name]
 * @returns {any}
 */
export function migrate_legacy_connection(dialect, connection_string, id, name) {
    const ptr0 = passStringToWasm0(dialect, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(connection_string, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    var ptr3 = isLikeNone(name) ? 0 : passStringToWasm0(name, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len3 = WASM_VECTOR_LEN;
    const ret = wasm.migrate_legacy_connection(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Gera o script SQL (up e down) que leva `base` a `head`, com os avisos à parte.
 *
 * Recebe um `MigrationRequest` e devolve um `MigrationResult`.
 *
 * # Errors
 *
 * Lança uma string se um dos lados tiver erros, se o dialeto ou uma dica de renomeação forem
 * inválidos, ou se a serialização falhar.
 * @param {any} request
 * @returns {any}
 */
export function migration_sql(request) {
    const ret = wasm.migration_sql(request);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Analisa o código-fonte DBML e devolve a projeção semântica (`Schema`), diagnósticos e `Enum`s.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 * @param {string} source
 * @returns {any}
 */
export function parse_and_analyze(source) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.parse_and_analyze(ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Lê uma string de conexão (`postgres://user:senha@host:porta/banco?sslmode=...`, `sqlite:caminho`
 * ou um caminho puro) e devolve os campos do formulário "Conectar ao banco".
 *
 * Sucesso: os campos de `IntrospectRequest` (`dialect`, `host`, `port`, `database`, `user`,
 * `password`, `path`, `trust_server_certificate`, `tls`, `schemas`) mais `password_masked`
 * (verdadeiro quando a senha da URL é o marcador `***`; então `password` vem vazio e o campo
 * Senha deve ser mantido). Falha: lança `{ code, message }` com `code` estável
 * (`empty`, `unknown_scheme`, `unsupported_engine`, `malformed`, `missing_host`,
 * `invalid_port`).
 *
 * # Errors
 *
 * Lança o objeto `{ code, message }` descrito acima, ou um erro de serialização.
 * @param {string} url
 * @returns {any}
 */
export function parse_connection_url(url) {
    const ptr0 = passStringToWasm0(url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.parse_connection_url(ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Parses a `connections.json` payload into a [`SavedConnections`] object.
 *
 * # Errors
 *
 * Throws `{ code, message }` (`malformed_json`, `future_version`, or `serialize_error`).
 * @param {string} json
 * @returns {any}
 */
export function parse_saved_connections(json) {
    const ptr0 = passStringToWasm0(json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.parse_saved_connections(ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Queries a paginated slice of `Records` rows for `table` on demand (D6).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 * @param {string} source
 * @param {string} table
 * @param {number} offset
 * @param {number} limit
 * @returns {any}
 */
export function query_records(source, table, offset, limit) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(table, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.query_records(ptr0, len0, ptr1, len1, offset, limit);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Arestas roteadas (`RoutedEdge[]`: `points`, `svg_path`, `auto_path`, rótulos) para o `source`
 * e as posições `{nome: {x, y}}`. Tabelas ausentes usam o auto-layout.
 *
 * # Errors
 *
 * Devolve um erro [`JsValue`] se `positions_js` não for um objeto `{nome: {x, y}}` ou se a
 * serialização falhar.
 * @param {string} source
 * @param {any} positions_js
 * @returns {any}
 */
export function route_edges(source, positions_js) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.route_edges(ptr0, len0, positions_js);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Searches saved connections by name, host, database, SQLite path, or group name (case-insensitive).
 *
 * # Errors
 *
 * Throws `{ code, message }` if `state_val` cannot be deserialized or serialization fails.
 * @param {any} state_val
 * @param {string} query
 * @returns {any}
 */
export function search_saved_connections(state_val, query) {
    const ptr0 = passStringToWasm0(query, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.search_saved_connections(state_val, ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Searches tables, columns (names and types), and enums in `source`.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 * @param {string} source
 * @param {string} query
 * @returns {any}
 */
export function search_schema(source, query) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(query, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.search_schema(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Computes smart-guide and optional grid snapping for a dragged bounding rect (`{x, y, w, h}`)
 * against non-dragged `others` (`{x, y, w, h}[]`).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if any argument fails deserialization.
 * @param {any} moving_js
 * @param {any} others_js
 * @param {any} options_js
 * @returns {any}
 */
export function snap_drag_rect(moving_js, others_js, options_js) {
    const ret = wasm.snap_drag_rect(moving_js, others_js, options_js);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Returns groups and ungrouped connections sorted in natural alphabetical order (ungrouped last).
 *
 * # Errors
 *
 * Throws `{ code, message }` if `state_val` cannot be deserialized or serialization fails.
 * @param {any} state_val
 * @returns {any}
 */
export function sorted_saved_connections_view(state_val) {
    const ret = wasm.sorted_saved_connections_view(state_val);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Suggests a default display name (`user@host/db` or SQLite file name) for a connection candidate.
 *
 * # Errors
 *
 * Throws `{ code, message }` (`deserialize_error`) if `conn_val` is not a valid candidate object.
 * @param {any} conn_val
 * @returns {string}
 */
export function suggest_connection_name(conn_val) {
    let deferred2_0;
    let deferred2_1;
    try {
        const ret = wasm.suggest_connection_name(conn_val);
        var ptr1 = ret[0];
        var len1 = ret[1];
        if (ret[3]) {
            ptr1 = 0; len1 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred2_0 = ptr1;
        deferred2_1 = len1;
        return getStringFromWasm0(ptr1, len1);
    } finally {
        wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
    }
}

/**
 * Sugere um nome único de tabela associativa para um relacionamento N:N entre duas tabelas.
 * @param {string} source
 * @param {string} left_table
 * @param {string} right_table
 * @returns {string}
 */
export function suggest_junction_name(source, left_table, right_table) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(left_table, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(right_table, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.suggest_junction_name(ptr0, len0, ptr1, len1, ptr2, len2);
        deferred4_0 = ret[0];
        deferred4_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Move uma linha para cima ou para baixo (`Alt+Up` / `Alt+Down`) preservando terminadores CRLF/LF.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 * @param {string} source
 * @param {number} line
 * @param {boolean} up
 * @returns {any}
 */
export function swap_dbml_lines(source, line, up) {
    const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.swap_dbml_lines(ptr0, len0, line, up);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Paleta canônica de cores de tabelas/grupos como `string[]` de hex (`#rrggbb`).
 * @returns {string[]}
 */
export function table_colors() {
    const ret = wasm.table_colors();
    var v1 = getArrayJsValueFromWasm0(ret[0], ret[1]);
    wasm.__wbindgen_free(ret[0], ret[1] * 4, 4);
    return v1;
}
function __wbg_get_imports() {
    const import0 = {
        __proto__: null,
        __wbg_Error_30c8987f7c2ed4e2: function(arg0, arg1) {
            const ret = Error(getStringFromWasm0(arg0, arg1));
            return ret;
        },
        __wbg_Number_14af1003b8dd5ead: function(arg0) {
            const ret = Number(arg0);
            return ret;
        },
        __wbg_String_8564e559799eccda: function(arg0, arg1) {
            const ret = String(arg1);
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_bigint_get_as_i64_a2383202b9353e4c: function(arg0, arg1) {
            const v = arg1;
            const ret = typeof(v) === 'bigint' ? v : undefined;
            getDataViewMemory0().setBigInt64(arg0 + 8 * 1, isLikeNone(ret) ? BigInt(0) : ret, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, !isLikeNone(ret), true);
        },
        __wbg___wbindgen_boolean_get_5b446f51afd21013: function(arg0) {
            const v = arg0;
            const ret = typeof(v) === 'boolean' ? v : undefined;
            return isLikeNone(ret) ? 0xFFFFFF : ret ? 1 : 0;
        },
        __wbg___wbindgen_debug_string_4687d8d8c2017d52: function(arg0, arg1) {
            const ret = debugString(arg1);
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_in_92f62ee1427d9e49: function(arg0, arg1) {
            const ret = arg0 in arg1;
            return ret;
        },
        __wbg___wbindgen_is_bigint_b123553bed3bb382: function(arg0) {
            const ret = typeof(arg0) === 'bigint';
            return ret;
        },
        __wbg___wbindgen_is_function_1f9d30630b8b1d3d: function(arg0) {
            const ret = typeof(arg0) === 'function';
            return ret;
        },
        __wbg___wbindgen_is_null_e343b7d08827ba72: function(arg0) {
            const ret = arg0 === null;
            return ret;
        },
        __wbg___wbindgen_is_object_3c45d4f2dde4e749: function(arg0) {
            const val = arg0;
            const ret = typeof(val) === 'object' && val !== null;
            return ret;
        },
        __wbg___wbindgen_is_string_90b56bc79aad6f6c: function(arg0) {
            const ret = typeof(arg0) === 'string';
            return ret;
        },
        __wbg___wbindgen_is_undefined_8865fb403f8fe9d8: function(arg0) {
            const ret = arg0 === undefined;
            return ret;
        },
        __wbg___wbindgen_jsval_eq_02babf21faa37971: function(arg0, arg1) {
            const ret = arg0 === arg1;
            return ret;
        },
        __wbg___wbindgen_jsval_loose_eq_677f21e468d6b461: function(arg0, arg1) {
            const ret = arg0 == arg1;
            return ret;
        },
        __wbg___wbindgen_number_get_2e0e7dee9f701a71: function(arg0, arg1) {
            const obj = arg1;
            const ret = typeof(obj) === 'number' ? obj : undefined;
            getDataViewMemory0().setFloat64(arg0 + 8 * 1, isLikeNone(ret) ? 0 : ret, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, !isLikeNone(ret), true);
        },
        __wbg___wbindgen_string_get_0380ccaa2f57f0d9: function(arg0, arg1) {
            const obj = arg1;
            const ret = typeof(obj) === 'string' ? obj : undefined;
            var ptr1 = isLikeNone(ret) ? 0 : passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            var len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_throw_41e9ee4f547fc59a: function(arg0, arg1) {
            throw new Error(getStringFromWasm0(arg0, arg1));
        },
        __wbg_call_6137034ef55c9d0f: function() { return handleError(function (arg0, arg1) {
            const ret = arg0.call(arg1);
            return ret;
        }, arguments); },
        __wbg_done_b41a1d26cdb37fb6: function(arg0) {
            const ret = arg0.done;
            return ret;
        },
        __wbg_entries_fb6397112b1de25f: function(arg0) {
            const ret = Object.entries(arg0);
            return ret;
        },
        __wbg_error_9e04d5c17b24ebbe: function(arg0, arg1) {
            console.error(getStringFromWasm0(arg0, arg1));
        },
        __wbg_get_658f6698067d9515: function() { return handleError(function (arg0, arg1) {
            const ret = Reflect.get(arg0, arg1);
            return ret;
        }, arguments); },
        __wbg_get_6c896e0571ddae51: function(arg0, arg1) {
            const ret = arg0[arg1 >>> 0];
            return ret;
        },
        __wbg_get_unchecked_288889d017702237: function(arg0, arg1) {
            const ret = arg0[arg1 >>> 0];
            return ret;
        },
        __wbg_get_with_ref_key_6412cf3094599694: function(arg0, arg1) {
            const ret = arg0[arg1];
            return ret;
        },
        __wbg_instanceof_ArrayBuffer_a99f175873e5d9b8: function(arg0) {
            let result;
            try {
                result = arg0 instanceof ArrayBuffer;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Map_b2611749102d7ba3: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Map;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Uint8Array_828cef2aaacafc31: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Uint8Array;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_isArray_e15a2ff68ffdbef2: function(arg0) {
            const ret = Array.isArray(arg0);
            return ret;
        },
        __wbg_isSafeInteger_717808ad6a54bd9e: function(arg0) {
            const ret = Number.isSafeInteger(arg0);
            return ret;
        },
        __wbg_iterator_e3c31c892080e444: function() {
            const ret = Symbol.iterator;
            return ret;
        },
        __wbg_length_7f3c00c40364105e: function(arg0) {
            const ret = arg0.length;
            return ret;
        },
        __wbg_length_d4bdea10311bd9cf: function(arg0) {
            const ret = arg0.length;
            return ret;
        },
        __wbg_new_1dbf7428bba60a42: function(arg0) {
            const ret = new Uint8Array(arg0);
            return ret;
        },
        __wbg_new_28744009d011f847: function() {
            const ret = new Map();
            return ret;
        },
        __wbg_new_617a8cdb8bb1130e: function() {
            const ret = new Object();
            return ret;
        },
        __wbg_new_ee2291f50781bf1d: function() {
            const ret = new Array();
            return ret;
        },
        __wbg_next_33784799010f1bbe: function(arg0) {
            const ret = arg0.next;
            return ret;
        },
        __wbg_next_f4aac29c42af995c: function() { return handleError(function (arg0) {
            const ret = arg0.next();
            return ret;
        }, arguments); },
        __wbg_prototypesetcall_bc27214492979395: function(arg0, arg1, arg2) {
            Uint8Array.prototype.set.call(getArrayU8FromWasm0(arg0, arg1), arg2);
        },
        __wbg_set_6ae97e73113c4f0b: function(arg0, arg1, arg2) {
            const ret = arg0.set(arg1, arg2);
            return ret;
        },
        __wbg_set_6be42768c690e380: function(arg0, arg1, arg2) {
            arg0[arg1] = arg2;
        },
        __wbg_set_bea140a88be9b277: function(arg0, arg1, arg2) {
            arg0[arg1 >>> 0] = arg2;
        },
        __wbg_value_f3c585ee8f5ba40c: function(arg0) {
            const ret = arg0.value;
            return ret;
        },
        __wbindgen_generic_0000000000000001: function(arg0) {
            // Cast intrinsic for `F64 -> Externref`.
            const ret = arg0;
            return ret;
        },
        __wbindgen_generic_0000000000000002: function(arg0) {
            // Cast intrinsic for `I64 -> Externref`.
            const ret = arg0;
            return ret;
        },
        __wbindgen_generic_0000000000000003: function(arg0, arg1) {
            // Cast intrinsic for `Ref(String) -> Externref`.
            const ret = getStringFromWasm0(arg0, arg1);
            return ret;
        },
        __wbindgen_generic_0000000000000004: function(arg0) {
            // Cast intrinsic for `U64 -> Externref`.
            const ret = BigInt.asUintN(64, arg0);
            return ret;
        },
        __wbindgen_init_externref_table: function() {
            const table = wasm.__wbindgen_externrefs;
            const offset = table.grow(4);
            table.set(0, undefined);
            table.set(offset + 0, undefined);
            table.set(offset + 1, null);
            table.set(offset + 2, true);
            table.set(offset + 3, false);
        },
    };
    return {
        __proto__: null,
        "./dbml_wasm_bg.js": import0,
    };
}

const SessionFinalization = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(ptr => wasm.__wbg_session_free(ptr, 1));

function addToExternrefTable0(obj) {
    const idx = wasm.__externref_table_alloc();
    wasm.__wbindgen_externrefs.set(idx, obj);
    return idx;
}

function debugString(val) {
    // primitive types
    const type = typeof val;
    if (type == 'number' || type == 'boolean' || val == null) {
        return  `${val}`;
    }
    if (type == 'string') {
        return `"${val}"`;
    }
    if (type == 'symbol') {
        const description = val.description;
        if (description == null) {
            return 'Symbol';
        } else {
            return `Symbol(${description})`;
        }
    }
    if (type == 'function') {
        const name = val.name;
        if (typeof name == 'string' && name.length > 0) {
            return `Function(${name})`;
        } else {
            return 'Function';
        }
    }
    // objects
    if (Array.isArray(val)) {
        const length = val.length;
        let debug = '[';
        if (length > 0) {
            debug += debugString(val[0]);
        }
        for(let i = 1; i < length; i++) {
            debug += ', ' + debugString(val[i]);
        }
        debug += ']';
        return debug;
    }
    // Test for built-in
    const builtInMatches = /\[object ([^\]]+)\]/.exec(toString.call(val));
    let className;
    if (builtInMatches && builtInMatches.length > 1) {
        className = builtInMatches[1];
    } else {
        // Failed to match the standard '[object ClassName]'
        return toString.call(val);
    }
    if (className == 'Object') {
        // we're a user defined class or Object
        // JSON.stringify avoids problems with cycles, and is generally much
        // easier than looping through ownProperties of `val`.
        try {
            return 'Object(' + JSON.stringify(val) + ')';
        } catch (_) {
            return 'Object';
        }
    }
    // errors
    if (val instanceof Error) {
        return `${val.name}: ${val.message}\n${val.stack}`;
    }
    // TODO we could test for more things here, like `Set`s and `Map`s.
    return className;
}

function getArrayJsValueFromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    const mem = getDataViewMemory0();
    const result = [];
    for (let i = ptr; i < ptr + 4 * len; i += 4) {
        result.push(wasm.__wbindgen_externrefs.get(mem.getUint32(i, true)));
    }
    wasm.__externref_drop_slice(ptr, len);
    return result;
}

function getArrayU8FromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    return getUint8ArrayMemory0().subarray(ptr / 1, ptr / 1 + len);
}

let cachedDataViewMemory0 = null;
function getDataViewMemory0() {
    if (cachedDataViewMemory0 === null || cachedDataViewMemory0.buffer.detached === true || (cachedDataViewMemory0.buffer.detached === undefined && cachedDataViewMemory0.buffer !== wasm.memory.buffer)) {
        cachedDataViewMemory0 = new DataView(wasm.memory.buffer);
    }
    return cachedDataViewMemory0;
}

function getStringFromWasm0(ptr, len) {
    return decodeText(ptr >>> 0, len);
}

let cachedUint8ArrayMemory0 = null;
function getUint8ArrayMemory0() {
    if (cachedUint8ArrayMemory0 === null || cachedUint8ArrayMemory0.byteLength === 0) {
        cachedUint8ArrayMemory0 = new Uint8Array(wasm.memory.buffer);
    }
    return cachedUint8ArrayMemory0;
}

function handleError(f, args) {
    try {
        return f.apply(this, args);
    } catch (e) {
        const idx = addToExternrefTable0(e);
        wasm.__wbindgen_exn_store(idx);
    }
}

function isLikeNone(x) {
    return x === undefined || x === null;
}

function passArrayJsValueToWasm0(array, malloc) {
    const ptr = malloc(array.length * 4, 4) >>> 0;
    for (let i = 0; i < array.length; i++) {
        const add = addToExternrefTable0(array[i]);
        getDataViewMemory0().setUint32(ptr + 4 * i, add, true);
    }
    WASM_VECTOR_LEN = array.length;
    return ptr;
}

function passStringToWasm0(arg, malloc, realloc) {
    if (realloc === undefined) {
        const buf = cachedTextEncoder.encode(arg);
        const ptr = malloc(buf.length, 1) >>> 0;
        getUint8ArrayMemory0().subarray(ptr, ptr + buf.length).set(buf);
        WASM_VECTOR_LEN = buf.length;
        return ptr;
    }

    let len = arg.length;
    let ptr = malloc(len, 1) >>> 0;

    const mem = getUint8ArrayMemory0();

    let offset = 0;

    for (; offset < len; offset++) {
        const code = arg.charCodeAt(offset);
        if (code > 0x7F) break;
        mem[ptr + offset] = code;
    }
    if (offset !== len) {
        if (offset !== 0) {
            arg = arg.slice(offset);
        }
        ptr = realloc(ptr, len, len = offset + arg.length * 3, 1) >>> 0;
        const view = getUint8ArrayMemory0().subarray(ptr + offset, ptr + len);
        const ret = cachedTextEncoder.encodeInto(arg, view);

        offset += ret.written;
        ptr = realloc(ptr, len, offset, 1) >>> 0;
    }

    WASM_VECTOR_LEN = offset;
    return ptr;
}

function takeFromExternrefTable0(idx) {
    const value = wasm.__wbindgen_externrefs.get(idx);
    wasm.__externref_table_dealloc(idx);
    return value;
}

let cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
cachedTextDecoder.decode();
const MAX_SAFARI_DECODE_BYTES = 2146435072;
let numBytesDecoded = 0;
function decodeText(ptr, len) {
    numBytesDecoded += len;
    if (numBytesDecoded >= MAX_SAFARI_DECODE_BYTES) {
        cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
        cachedTextDecoder.decode();
        numBytesDecoded = len;
    }
    return cachedTextDecoder.decode(getUint8ArrayMemory0().subarray(ptr, ptr + len));
}

const cachedTextEncoder = new TextEncoder();

if (!('encodeInto' in cachedTextEncoder)) {
    cachedTextEncoder.encodeInto = function (arg, view) {
        const buf = cachedTextEncoder.encode(arg);
        view.set(buf);
        return {
            read: arg.length,
            written: buf.length
        };
    };
}

let WASM_VECTOR_LEN = 0;

let wasmModule, wasmInstance, wasm;
function __wbg_finalize_init(instance, module) {
    wasmInstance = instance;
    wasm = instance.exports;
    wasmModule = module;
    cachedDataViewMemory0 = null;
    cachedUint8ArrayMemory0 = null;
    wasm.__wbindgen_start();
    return wasm;
}

async function __wbg_load(module, imports) {
    if (typeof Response === 'function' && module instanceof Response) {
        if (!module.ok) {
            throw new Error(`failed to fetch Wasm: ${module.status} ${module.statusText} fetching '${module.url}'`);
        }

        if (typeof WebAssembly.instantiateStreaming === 'function') {
            try {
                return await WebAssembly.instantiateStreaming(module, imports);
            } catch (e) {
                const validResponse = expectedResponseType(module.type);

                if (validResponse && module.headers.get('Content-Type') !== 'application/wasm') {
                    console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n", e);

                } else { throw e; }
            }
        }

        const bytes = await module.arrayBuffer();
        return await WebAssembly.instantiate(bytes, imports);
    } else {
        const instance = await WebAssembly.instantiate(module, imports);

        if (instance instanceof WebAssembly.Instance) {
            return { instance, module };
        } else {
            return instance;
        }
    }

    function expectedResponseType(type) {
        switch (type) {
            case 'basic': case 'cors': case 'default': return true;
        }
        return false;
    }
}

function initSync(module) {
    if (wasm !== undefined) return wasm;


    if (module !== undefined) {
        if (Object.getPrototypeOf(module) === Object.prototype) {
            ({module} = module)
        } else {
            console.warn('using deprecated parameters for `initSync()`; pass a single object instead')
        }
    }

    const imports = __wbg_get_imports();
    if (!(module instanceof WebAssembly.Module)) {
        module = new WebAssembly.Module(module);
    }
    const instance = new WebAssembly.Instance(module, imports);
    return __wbg_finalize_init(instance, module);
}

async function __wbg_init(module_or_path) {
    if (wasm !== undefined) return wasm;


    if (module_or_path !== undefined) {
        if (Object.getPrototypeOf(module_or_path) === Object.prototype) {
            ({module_or_path} = module_or_path)
        } else {
            console.warn('using deprecated parameters for the initialization function; pass a single object instead')
        }
    }

    if (module_or_path === undefined) {
        module_or_path = new URL('dbml_wasm_bg.wasm', import.meta.url);
    }
    const imports = __wbg_get_imports();

    if (typeof module_or_path === 'string' || (typeof Request === 'function' && module_or_path instanceof Request) || (typeof URL === 'function' && module_or_path instanceof URL)) {
        module_or_path = fetch(module_or_path);
    }

    const { instance, module } = await __wbg_load(await module_or_path, imports);

    return __wbg_finalize_init(instance, module);
}

export { initSync, __wbg_init as default };
