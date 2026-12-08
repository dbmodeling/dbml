import { describe, expect, it } from 'vitest';
import { INSPECTOR_METRICS, INSPECTOR_TEXT, SQL_TYPES, TYPE_OPTION_KIND } from './inspector-constants.js';
import { INSPECTOR_TEXT_EN } from './inspector-i18n.js';
import { buildTypeOptions, isValidIdentifier, usedColumnTypes } from './inspector-types.js';

const values = (opts: ReturnType<typeof buildTypeOptions>) => opts.map((o) => o.value);

describe('buildTypeOptions (busca de tipos do Properties)', () => {
  it('sem consulta lista os tipos SQL, depois os enums e os tipos já usados', () => {
    const opts = buildTypeOptions({ query: '', enums: ['order_status'], used: ['numeric'], text: INSPECTOR_TEXT, limit: 100 });
    expect(values(opts).slice(0, SQL_TYPES.length)).toEqual(SQL_TYPES.map((t) => t.value));
    expect(values(opts).slice(SQL_TYPES.length)).toEqual(['order_status', 'numeric']);
    expect(opts.find((o) => o.value === 'order_status')?.kind).toBe(TYPE_OPTION_KIND.ENUM);
    expect(opts.find((o) => o.value === 'numeric')?.kind).toBe(TYPE_OPTION_KIND.USED);
  });

  it('filtra sem diferenciar caixa e põe quem começa com a consulta antes de quem só contém', () => {
    const opts = buildTypeOptions({ query: 'INT', enums: [], used: [], text: INSPECTOR_TEXT, limit: 100 });
    expect(values(opts)).toEqual(['int', 'bigint', 'smallint']);
    const prefixFirst = buildTypeOptions({ query: 'time', enums: [], used: [], text: INSPECTOR_TEXT, limit: 100 });
    expect(values(prefixFirst)[0]).toBe('timestamp');
    expect(values(prefixFirst)).toContain('timestamptz');
  });

  it('enum do esquema aparece na busca com a descrição de enumeração', () => {
    const opts = buildTypeOptions({ query: 'status', enums: ['order_status', 'kind'], used: [], text: INSPECTOR_TEXT_EN, limit: 100 });
    expect(values(opts)).toEqual(['order_status']);
    expect(opts[0].description).toBe(INSPECTOR_TEXT_EN.TYPE_KIND_ENUM);
  });

  it('não repete um tipo já oferecido (nem com outra caixa) e respeita o limite', () => {
    const opts = buildTypeOptions({ query: '', enums: [], used: ['INT', 'int', 'numeric'], text: INSPECTOR_TEXT, limit: SQL_TYPES.length });
    expect(opts).toHaveLength(SQL_TYPES.length);
    const all = buildTypeOptions({ query: '', enums: [], used: ['INT', 'numeric'], text: INSPECTOR_TEXT, limit: 100 });
    expect(values(all).filter((v) => v.toLowerCase() === 'int')).toHaveLength(1);
  });

  it('a descrição dos tipos SQL sai no idioma pedido', () => {
    const pt = buildTypeOptions({ query: 'uuid', enums: [], used: [], text: INSPECTOR_TEXT, limit: 5 });
    const en = buildTypeOptions({ query: 'uuid', enums: [], used: [], text: INSPECTOR_TEXT_EN, limit: 5 });
    expect(pt[0].description).toBe(INSPECTOR_TEXT.TYPE_DESC_UUID);
    expect(en[0].description).toBe(INSPECTOR_TEXT_EN.TYPE_DESC_UUID);
    expect(pt[0].description).not.toBe(en[0].description);
  });

  it('o limite padrão vem das constantes', () => {
    const opts = buildTypeOptions({ query: '', enums: [], used: [], text: INSPECTOR_TEXT });
    expect(opts.length).toBeLessThanOrEqual(INSPECTOR_METRICS.TYPE_OPTIONS_MAX);
  });
});

describe('usedColumnTypes', () => {
  it('junta os tipos das colunas sem repetir', () => {
    const used = usedColumnTypes([
      { name: 'a', columns: [{ name: 'x', ty: 'int' }, { name: 'y', ty: 'numeric(10,2)' }] },
      { name: 'b', columns: [{ name: 'x', ty: 'int' }] },
    ] as never);
    expect(used).toEqual(['int', 'numeric(10,2)']);
  });
});

describe('isValidIdentifier', () => {
  it('aceita letras, números e _ e recusa o resto', () => {
    expect(isValidIdentifier('user_id2')).toBe(true);
    expect(isValidIdentifier('')).toBe(false);
    expect(isValidIdentifier('a b')).toBe(false);
    expect(isValidIdentifier('a-b')).toBe(false);
    expect(isValidIdentifier('coluna_ç')).toBe(true);
  });
});
