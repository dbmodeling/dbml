import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';
import { GROUP_EXPORT_CODE, GROUP_EXPORT_IMAGE, SHORTCUT_HINTS } from '../src/actions';
import { translations } from '../src/i18n';

/** Pasta de código-fonte varrida e arquivo que guarda a própria tabela de tradução. */
const SRC_DIR = join(__dirname, '..', 'src');
const I18N_FILE = 'i18n.ts';
/** Funções de tradução: `t` e o alias `translate`, sem ponto antes (ignora `x.t(`). */
const CALL_RE = /(?<![\w.$])(?:t|translate)\(/g;
/** Rótulos do catálogo de ações: `e(tecla, [teclas], 'Id', grupo, 'rótulo')`. */
const ACTION_ENTRY_RE = /\be\(\s*'[^']*',\s*\[[^\]]*\],\s*'\w+',\s*('[^']*'|\w+),\s*'((?:[^'\\]|\\.)*)'\s*\)/g;
const ACTIONS_FILE = 'actions.ts';
/** Textos em português reconhecidos por acento ou palavra comum, para ignorar chaves que são identificadores. */
const NO_TRANSLATION_NEEDED = /^[^a-zA-ZÀ-ÿ]*$/;

const english = new Set(translations.map(([key]) => key));

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sourceFiles(path);
    return path.endsWith('.ts') ? [path] : [];
  });
}

/** Lê o primeiro argumento da chamada que começa em `start` (logo após o parêntese). */
function firstArgument(text: string, start: number): string {
  let depth = 0;
  let quote = '';
  for (let i = start; i < text.length; i++) {
    const ch = text[i];
    if (quote) {
      if (ch === '\\') i++;
      else if (ch === quote) quote = '';
      continue;
    }
    if (ch === '"' || ch === "'" || ch === '`') quote = ch;
    else if (ch === '(' || ch === '[' || ch === '{') depth++;
    else if (ch === ')' || ch === ']' || ch === '}') {
      if (depth === 0) return text.slice(start, i);
      depth--;
    } else if (ch === ',' && depth === 0) return text.slice(start, i);
  }
  return text.slice(start);
}

/** Literais de string do argumento (sem interpolação `${}`), com escapes resolvidos. */
function literals(arg: string): string[] {
  const out: string[] = [];
  const re = /"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`((?:[^`\\$]|\\.)*)`/g;
  for (const m of arg.matchAll(re)) {
    const raw = m[1] ?? m[2] ?? m[3];
    out.push(raw.replace(/\\(.)/g, '$1'));
  }
  return out;
}

function missingKeys(): string[] {
  const missing: string[] = [];
  for (const file of sourceFiles(SRC_DIR)) {
    const name = relative(SRC_DIR, file);
    if (name === I18N_FILE) continue;
    const text = readFileSync(file, 'utf8');
    const keys: string[] = [];
    for (const m of text.matchAll(CALL_RE)) keys.push(...literals(firstArgument(text, m.index! + m[0].length)));
    if (name === ACTIONS_FILE) {
      const groups: Record<string, string> = { GROUP_EXPORT_CODE, GROUP_EXPORT_IMAGE };
      for (const m of text.matchAll(ACTION_ENTRY_RE)) {
        keys.push(m[2].replace(/\\(.)/g, '$1'));
        keys.push(...(m[1].startsWith("'") ? literals(m[1]) : [groups[m[1]]].filter(Boolean)));
      }
    }
    for (const key of keys) {
      if (!NO_TRANSLATION_NEEDED.test(key) && !english.has(key)) missing.push(`${name}: ${key}`);
    }
  }
  return [...new Set(missing)].sort();
}

describe('cobertura de i18n (inglês)', () => {
  it('todo t("...") e rótulo de comando do código-fonte tem tradução em inglês', () => {
    expect(missingKeys()).toEqual([]);
  });

  it('dicas de atalho têm tradução em inglês', () => {
    const keys = SHORTCUT_HINTS.flatMap((hint) => [hint.group, hint.label]);
    expect(keys.filter((key) => !english.has(key))).toEqual([]);
  });
});
