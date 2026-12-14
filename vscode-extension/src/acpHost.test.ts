import * as fs from 'node:fs/promises';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, expect, it } from 'vitest';
import { formatSchemaContextPrefix, isProtectedSidecarPath } from './acpHost.js';
import { isOnPath, resolveGuardedWorkspacePath } from './acpHost.node.js';

describe('VS Code ACP host guardrails & message validation', () => {
  it('allows valid dbml files inside workspace and blocks traversal and layout sidecars', async () => {
    const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'dbm-acp-test-'));
    try {
      const dbml = path.join(dir, 'schema.dbml');
      await fs.writeFile(dbml, 'Table users { id int [pk] }\n', 'utf8');

      const ok = await resolveGuardedWorkspacePath(dir, 'schema.dbml');
      expect(ok).toBe(await fs.realpath(dbml));

      await expect(resolveGuardedWorkspacePath(dir, '../escape.dbml')).rejects.toThrow(/outside/i);
      await expect(resolveGuardedWorkspacePath(dir, 'schema.dbml.layout.json')).rejects.toThrow(
        /sidecar/i
      );
      expect(isProtectedSidecarPath('app.dbml.layout.json')).toBe(true);
    } finally {
      await fs.rm(dir, { recursive: true, force: true });
    }
  });

  it('formats schema context prefix', () => {
    const prefix = formatSchemaContextPrefix({
      dbmlPath: 'schema.dbml',
      selectedTable: 'users',
      diagnostics: [{ severity: 'error', message: 'Duplicate column', line: 5 }],
    });
    expect(prefix).toContain('Active DBML file: schema.dbml');
    expect(prefix).toContain('Selected table: users');
    expect(prefix).toContain('[error] line 5: Duplicate column');
  });

  it('finds an executable only in the given PATH', async () => {
    const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'dbm-acp-path-'));
    try {
      const file = process.platform === 'win32' ? 'pi.cmd' : 'pi';
      await fs.writeFile(path.join(dir, file), '', 'utf8');
      expect(await isOnPath('pi', dir)).toBe(true);
      expect(await isOnPath('pi', '')).toBe(false);
      expect(await isOnPath('missing', dir)).toBe(false);
    } finally {
      await fs.rm(dir, { recursive: true, force: true });
    }
  });
});
