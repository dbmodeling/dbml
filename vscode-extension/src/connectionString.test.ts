import { describe, expect, it } from 'vitest';
import { REDACTED, SQL_DIALECT, TLS_MODE, TLS_QUERY_PARAM } from './constants.js';
import { parseConnectionString, redactSecrets, sqliteRequest } from './connectionString.js';
import { buildUrl } from './introspect.js';

describe('parseConnectionString', () => {
  it('lê usuário, senha, host, porta e banco (com escapes de URL)', () => {
    expect(parseConnectionString(SQL_DIALECT.POSTGRES, 'postgres://ana%40corp:p%2Fw%3A1@db.local:6543/vendas%202026')).toEqual({
      dialect: 'postgres',
      host: 'db.local',
      port: 6543,
      database: 'vendas 2026',
      user: 'ana@corp',
      password: 'p/w:1',
      path: '',
      trust_server_certificate: false,
      schemas: [],
    });
  });

  it('aceita o apelido postgresql:// e porta omitida (a CLI usa a padrão)', () => {
    const req = parseConnectionString(SQL_DIALECT.POSTGRES, 'postgresql://u:p@h/db');
    expect(req.port).toBeNull();
    expect(req.host).toBe('h');
  });

  it('rejeita esquema de outro banco e texto que não é URL, sem repetir o texto', () => {
    for (const text of ['mysql://u:p@h/db', 'lixo', '']) {
      expect(() => parseConnectionString(SQL_DIALECT.POSTGRES, text)).toThrow(/connection string|postgres/);
    }
    expect(() => parseConnectionString(SQL_DIALECT.POSTGRES, 'mysql://u:segredo@h/db')).not.toThrow(/segredo/);
  });

  it('reconhece o modo TLS que buildUrl gera (ida e volta)', () => {
    const req = parseConnectionString(SQL_DIALECT.MYSQL, `mysql://u:p@h:3306/db?${TLS_QUERY_PARAM.MYSQL_REQUIRE}`);
    expect(req.tls).toBe(TLS_MODE.REQUIRE);
    expect(buildUrl(req)).toBe(`mysql://u@h:3306/db?${TLS_QUERY_PARAM.MYSQL_REQUIRE}`);
  });

  it('SQL Server: trustServerCertificate vira o campo próprio', () => {
    const req = parseConnectionString(SQL_DIALECT.SQLSERVER, `sqlserver://sa:p@h:1433/db?${TLS_QUERY_PARAM.SQLSERVER_TRUST_CERT}`);
    expect(req.trust_server_certificate).toBe(true);
    expect(req.tls).toBeUndefined();
  });

  it('a senha fica fora da URL que a CLI recebe (vai pelo stdin)', () => {
    const req = parseConnectionString(SQL_DIALECT.POSTGRES, 'postgres://u:segredo@h:5432/db');
    expect(buildUrl(req)).not.toContain('segredo');
  });
});

describe('sqliteRequest', () => {
  it('só tem o caminho do arquivo', () => {
    expect(sqliteRequest('/data/app.db')).toMatchObject({ dialect: 'sqlite', path: '/data/app.db', password: '', user: '' });
  });
});

describe('redactSecrets', () => {
  it('troca cada segredo (todas as ocorrências) e ignora vazios', () => {
    expect(redactSecrets('a segredo b segredo c', ['segredo', ''])).toBe(`a ${REDACTED} b ${REDACTED} c`);
    expect(redactSecrets('nada', [''])).toBe('nada');
  });
});
