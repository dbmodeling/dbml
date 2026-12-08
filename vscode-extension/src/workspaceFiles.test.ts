import { beforeEach, describe, expect, it } from 'vitest';
import type * as vscode from 'vscode';
import { WORKBENCH_TEXT } from './constants.js';
import { mockState, resetMock, Uri } from './test/vscode-mock.js';
import { pickDbmlFile } from './workspaceFiles.js';

const A = Uri.file('/work/billing/shop.dbml') as unknown as vscode.Uri;
const B = Uri.file('/work/crm.dbml') as unknown as vscode.Uri;

beforeEach(() => resetMock());

describe('pickDbmlFile (substitui a view Files)', () => {
  it('sem arquivos devolve undefined, sem perguntar', async () => {
    expect(await pickDbmlFile([])).toBeUndefined();
    expect(mockState.quickPickCalls).toEqual([]);
  });

  it('com um único arquivo abre direto, sem QuickPick', async () => {
    expect(await pickDbmlFile([A])).toBe(A);
    expect(mockState.quickPickCalls).toEqual([]);
  });

  it('com vários arquivos lista por caminho (ordenado) e devolve o escolhido', async () => {
    mockState.quickPickChoose = (items) => items[1];
    expect(await pickDbmlFile([B, A])).toBe(B);
    const call = mockState.quickPickCalls[0];
    expect(call.items.map((i: { label: string }) => i.label)).toEqual(['shop.dbml', 'crm.dbml']);
    expect(call.options).toMatchObject({ placeHolder: WORKBENCH_TEXT.PICK_FILE_PLACEHOLDER });
  });

  it('cancelar a escolha devolve undefined', async () => {
    expect(await pickDbmlFile([A, B])).toBeUndefined();
  });
});
