import { describe, expect, it } from 'vitest';
import type { SavedConnection } from '../shared/saved-types.js';
import { isLoopbackHost, isRemoteConnection, isWeakTls, needsWeakTlsWarning, WeakTlsAckTracker } from './weakTls.js';

const makeConn = (overrides: Partial<SavedConnection> = {}): SavedConnection => ({
  id: 'c1',
  name: 'Test',
  group: null,
  dialect: 'postgres',
  host: 'db.prod.internal',
  port: 5432,
  database: 'app',
  user: 'reader',
  path: '',
  schemas: [],
  tls: 'auto',
  trust_server_certificate: false,
  password_saved: true,
  rev: 1,
  ...overrides,
});

describe('weakTls (ticket 14)', () => {
  it('identifica hosts loopback, sockets Unix e SQLite como não remotos', () => {
    for (const host of ['', 'localhost', 'LOCALHOST', '127.0.0.1', '127.9.9.9', '::1', '[::1]', '/var/run/postgresql']) {
      expect(isRemoteConnection('postgres', host), host).toBe(false);
    }
    expect(isRemoteConnection('sqlite', 'db.example.com')).toBe(false);
    expect(isLoopbackHost('db.example.com')).toBe(false);
    expect(isRemoteConnection('postgres', 'db.example.com')).toBe(true);
    expect(isRemoteConnection('mysql', '10.0.0.12')).toBe(true);
    expect(isRemoteConnection('sqlserver', '2001:db8::1')).toBe(true);
  });

  it('classifica disable, require e trust_server_certificate do SQL Server como TLS fraco', () => {
    expect(isWeakTls('sqlite', 'disable', true)).toBe(false);
    expect(isWeakTls('postgres', 'disable', false)).toBe(true);
    expect(isWeakTls('postgres', 'require', false)).toBe(true);
    expect(isWeakTls('postgres', 'auto', false)).toBe(false);
    expect(isWeakTls('postgres', 'verify', false)).toBe(false);
    expect(isWeakTls('mysql', 'require', false)).toBe(true);
    expect(isWeakTls('sqlserver', 'auto', true)).toBe(true);
    expect(isWeakTls('sqlserver', 'verify', true)).toBe(true);
    expect(isWeakTls('sqlserver', 'auto', false)).toBe(false);
  });

  it('combina host remoto + TLS fraco em needsWeakTlsWarning', () => {
    expect(needsWeakTlsWarning(makeConn({ host: 'db.prod.internal', tls: 'disable' }))).toBe(true);
    expect(needsWeakTlsWarning(makeConn({ host: 'db.prod.internal', tls: 'auto' }))).toBe(false);
    expect(needsWeakTlsWarning(makeConn({ host: '127.0.0.1', tls: 'disable' }))).toBe(false);
    expect(needsWeakTlsWarning(makeConn({ dialect: 'sqlserver', host: 'sql.prod.internal', tls: 'auto', trust_server_certificate: true }))).toBe(true);
  });

  it('WeakTlsAckTracker lembra por (id, rev) e invalida quando rev muda', () => {
    const tracker = new WeakTlsAckTracker();
    const v1 = makeConn({ id: 'c1', tls: 'require', rev: 1 });
    expect(tracker.needsConfirmation(v1)).toBe(true);

    tracker.acknowledge(v1.id, v1.rev);
    expect(tracker.isAcknowledged(v1.id, 1)).toBe(true);
    expect(tracker.needsConfirmation(v1)).toBe(false);

    const v2 = { ...v1, rev: 2 };
    expect(tracker.isAcknowledged(v2.id, 2)).toBe(false);
    expect(tracker.needsConfirmation(v2)).toBe(true);

    tracker.retainConnections([v2]);
    expect(tracker.isAcknowledged('c1', 1)).toBe(false);
  });
});
