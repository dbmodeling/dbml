/** Helpers de DOM compartilhados pelos blocos do Properties. */

export function createEl<K extends keyof HTMLElementTagNameMap>(
  doc: Document,
  tag: K,
  cls?: string,
  text?: string
): HTMLElementTagNameMap[K] {
  const el = doc.createElement(tag);
  if (cls) el.setAttribute('class', cls);
  if (text !== undefined) el.textContent = text;
  return el;
}
