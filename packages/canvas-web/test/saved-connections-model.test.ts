import { describe, expect, it } from 'vitest';
import {
  applySavedOp,
  buildMaskedConnectionString,
  computeConnectionsHash,
  findDuplicateConnection,
  hasConnectionNameClash,
  isRemoteConnection,
  isWeakTls,
  needsWeakTlsWarning,
  searchSavedConnections,
  sortedSavedConnectionsView,
  suggestConnectionName,
  WeakTlsAckTracker,
} from '../src/saved-model';
import type { SavedConnection, SavedConnections } from '../src/saved-types';
import { OwnWriteHashTracker, SerialMutationQueue } from '../src/workbench/connections-queue';

function makeConn(overrides: Partial<SavedConnection> = {}): SavedConnection {
  return {
    id: 'conn-1',
    name: 'Prod DB',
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
  };
}

describe('weak TLS detection and ack tracker (ticket 14)', () => {
  it('excludes sqlite, unix sockets, empty hosts, and loopback addresses from remote', () => {
    expect(isRemoteConnection('sqlite', 'db.example.com')).toBe(false);
    expect(isRemoteConnection('postgres', '/var/run/postgresql')).toBe(false);
    expect(isRemoteConnection('mysql', '  /tmp/mysql.sock ')).toBe(false);
    expect(isRemoteConnection('postgres', '')).toBe(false);
    expect(isRemoteConnection('postgres', 'localhost')).toBe(false);
    expect(isRemoteConnection('postgres', 'LOCALHOST')).toBe(false);
    expect(isRemoteConnection('postgres', '127.0.0.1')).toBe(false);
    expect(isRemoteConnection('postgres', '127.0.1.1')).toBe(false);
    expect(isRemoteConnection('postgres', '::1')).toBe(false);
    expect(isRemoteConnection('postgres', '[::1]')).toBe(false);

    expect(isRemoteConnection('postgres', 'db.example.com')).toBe(true);
    expect(isRemoteConnection('mysql', '10.0.0.12')).toBe(true);
    expect(isRemoteConnection('sqlserver', '2001:db8::1')).toBe(true);
  });

  it('detects weak TLS modes according to policy', () => {
    expect(isWeakTls('sqlite', 'disable', true)).toBe(false);
    expect(isWeakTls('postgres', 'disable', false)).toBe(true);
    expect(isWeakTls('postgres', 'require', false)).toBe(true);
    expect(isWeakTls('postgres', 'auto', false)).toBe(false);
    expect(isWeakTls('postgres', 'verify', false)).toBe(false);
    expect(isWeakTls('sqlserver', 'auto', true)).toBe(true);
    expect(isWeakTls('sqlserver', 'verify', true)).toBe(true);
    expect(isWeakTls('sqlserver', 'auto', false)).toBe(false);
  });

  it('requires warning only for remote + weak TLS and invalidates ack on rev bump', () => {
    const tracker = new WeakTlsAckTracker();
    const remoteWeak = makeConn({ tls: 'require', rev: 1 });
    const localWeak = makeConn({ id: 'c2', host: '127.0.0.1', tls: 'disable', rev: 1 });
    const remoteAuto = makeConn({ id: 'c3', tls: 'auto', rev: 1 });

    expect(needsWeakTlsWarning(remoteWeak)).toBe(true);
    expect(needsWeakTlsWarning(localWeak)).toBe(false);
    expect(needsWeakTlsWarning(remoteAuto)).toBe(false);

    expect(tracker.needsConfirmation(remoteWeak)).toBe(true);
    tracker.acknowledge(remoteWeak.id, remoteWeak.rev);
    expect(tracker.needsConfirmation(remoteWeak)).toBe(false);

    const bumped = { ...remoteWeak, rev: 2 };
    expect(tracker.isAcknowledged(bumped.id, bumped.rev)).toBe(false);
    expect(tracker.needsConfirmation(bumped)).toBe(true);

    tracker.retainConnections([bumped]);
    expect(tracker.size).toBe(0);
  });
});

describe('pure saved model helpers', () => {
  it('suggests names, sorts naturally, searches, and detects duplicates/clashes', () => {
    expect(
      suggestConnectionName(undefined, {
        dialect: 'postgres',
        user: 'alice',
        host: 'db.local',
        database: 'orders',
      })
    ).toBe('alice@db.local/orders');
    expect(
      suggestConnectionName(undefined, {
        dialect: 'sqlite',
        path: '/var/data/analytics.db',
      })
    ).toBe('analytics.db');

    const state: SavedConnections = {
      version: 1,
      groups: [
        { id: 'g2', name: 'Staging', collapsed: false, rev: 1 },
        { id: 'g1', name: 'Prod', collapsed: false, rev: 1 },
      ],
      connections: [
        makeConn({ id: 'c10', name: 'db-10', group: 'g1', host: 'pg10.prod' }),
        makeConn({ id: 'c2', name: 'db-2', group: 'g1', host: 'pg2.prod' }),
        makeConn({ id: 'cu', name: 'Local', group: null, host: '127.0.0.1', database: 'dev' }),
      ],
    };

    const view = sortedSavedConnectionsView(undefined, state);
    expect(view.groups.map((g) => g.group.name)).toEqual(['Prod', 'Staging']);
    expect(view.groups[0].connections.map((c) => c.name)).toEqual(['db-2', 'db-10']);
    expect(view.ungrouped.map((c) => c.name)).toEqual(['Local']);

    expect(searchSavedConnections(undefined, state, 'prod').map((c) => c.id)).toEqual(['c2', 'c10']);
    expect(searchSavedConnections(undefined, state, 'dev').map((c) => c.id)).toEqual(['cu']);

    expect(
      findDuplicateConnection(undefined, state, {
        dialect: 'postgres',
        host: 'PG2.PROD',
        port: null,
        database: 'app',
        user: 'reader',
      })?.id
    ).toBe('c2');
    expect(hasConnectionNameClash(undefined, state, ' DB-2 ', 'g1')).toBe(true);
    expect(hasConnectionNameClash(undefined, state, 'db-2', 'g1', 'c2')).toBe(false);
    expect(hasConnectionNameClash(undefined, state, 'db-2', 'g2')).toBe(false);
  });

  it('builds masked connection strings without exposing passwords and applies ops with inverses', () => {
    const conn = makeConn({ tls: 'require', password_saved: true });
    expect(buildMaskedConnectionString(conn)).toBe('postgres://reader:***@db.prod.internal:5432/app?sslmode=require');

    const initial: SavedConnections = { version: 1, groups: [], connections: [] };
    const added = applySavedOp(undefined, initial, {
      op: 'add_connection',
      connection: { ...conn, rev: 0 },
    });
    expect(added.applied.status).toBe('applied');
    expect(added.state.connections[0].rev).toBe(1);
    if (added.applied.status === 'applied') {
      const undone = applySavedOp(undefined, added.state, added.applied.inverse);
      expect(undone.state.connections).toHaveLength(0);
    }
  });
});

describe('serial queue and echo hash tracker (ticket 20)', () => {
  it('runs enqueued operations strictly in order with monotonic generations', async () => {
    const queue = new SerialMutationQueue();
    const order: string[] = [];

    const p1 = queue.enqueue(async (gen) => {
      await new Promise((r) => setTimeout(r, 25));
      order.push(`op1:${gen}`);
      return gen;
    });
    const p2 = queue.enqueue(async (gen) => {
      order.push(`op2:${gen}`);
      return gen;
    });

    const [g1, g2] = await Promise.all([p1, p2]);
    expect(order).toEqual(['op1:1', 'op2:2']);
    expect(g1).toBe(1);
    expect(g2).toBe(2);
    expect(queue.lastAppliedGeneration).toBe(2);
  });

  it('computes deterministic state hashes and tracks recent own writes', () => {
    const s1: SavedConnections = { version: 1, groups: [], connections: [makeConn()] };
    const s2: SavedConnections = { version: 1, groups: [], connections: [makeConn({ name: 'Renamed' })] };
    const h1 = computeConnectionsHash(s1);
    const h2 = computeConnectionsHash(s2);
    expect(h1).toBe(computeConnectionsHash(s1));
    expect(h1).not.toBe(h2);

    const tracker = new OwnWriteHashTracker();
    tracker.record(h1);
    expect(tracker.has(h1)).toBe(true);
    expect(tracker.has(h2)).toBe(false);
  });
});
