import * as fs from 'node:fs/promises';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, expect, it } from 'vitest';
import { formatSchemaContextPrefix, isProtectedSidecarPath } from './acpHost.js';
import { resolveGuardedWorkspacePath } from './acpHost.node.js';
import { parseWebviewMessage } from './messages.js';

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

  it('validates acp_command messages from webview', () => {
    const valid = parseWebviewMessage({
      command: 'acp_command',
      payload: { type: 'disconnect' },
    });
    expect(valid.ok).toBe(true);

    const invalid = parseWebviewMessage({
      command: 'acp_command',
      payload: { missingType: true },
    });
    expect(invalid.ok).toBe(false);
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
});
