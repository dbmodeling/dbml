/**
 * DOM mínimo para testar o renderer sem jsdom/happy-dom (a extensão não tem essas dependências).
 * Cobre só o que `SceneRenderer`, `ViewportController` e `DiagramApp` usam.
 */

type Listener = (event: any) => void;

export class FakeElement {
  readonly attrs: Record<string, string> = {};
  readonly style: Record<string, string> = {};
  readonly listeners = new Map<string, Listener[]>();
  children: FakeElement[] = [];
  parent: FakeElement | undefined;
  private text = '';
  clientWidth = 0;
  clientHeight = 0;
  capturedPointers = new Set<number>();

  constructor(
    readonly tag: string,
    readonly ownerDocument: FakeDocument
  ) {}

  /** Como `Element.tagName`/`attributes`: o serializador do export lê por aqui. */
  get tagName(): string {
    return this.tag;
  }
  get attributes(): Array<{ name: string; value: string }> {
    return Object.entries(this.attrs).map(([name, value]) => ({ name, value }));
  }
  get parentNode(): FakeElement | null {
    return this.parent ?? null;
  }
  setAttribute(name: string, value: string | number): void {
    this.attrs[name] = String(value);
  }
  getAttribute(name: string): string | null {
    return name in this.attrs ? this.attrs[name] : null;
  }
  removeAttribute(name: string): void {
    delete this.attrs[name];
  }
  appendChild(child: FakeElement): FakeElement {
    child.parent = this;
    this.children.push(child);
    return child;
  }
  append(...nodes: FakeElement[]): void {
    nodes.forEach((n) => this.appendChild(n));
  }
  prepend(child: FakeElement): void {
    child.parent = this;
    this.children.unshift(child);
  }
  remove(): void {
    if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this);
    this.parent = undefined;
  }
  replaceChildren(...nodes: FakeElement[]): void {
    this.children = [];
    this.append(...nodes);
  }
  get classList(): { add(c: string): void; remove(c: string): void; toggle(c: string, on?: boolean): void; contains(c: string): boolean } {
    const read = () => (this.attrs.class ?? '').split(/\s+/).filter(Boolean);
    const write = (list: string[]) => this.setAttribute('class', [...new Set(list)].join(' '));
    return {
      add: (c) => write([...read(), c]),
      remove: (c) => write(read().filter((x) => x !== c)),
      toggle: (c, on) => write(on ?? !read().includes(c) ? [...read(), c] : read().filter((x) => x !== c)),
      contains: (c) => read().includes(c),
    };
  }
  get textContent(): string {
    return this.text + this.children.map((c) => c.textContent).join('');
  }
  set textContent(value: string) {
    this.children = [];
    this.text = value;
  }
  focus(): void {
    this.ownerDocument.activeElement = this;
  }
  contains(other: FakeElement | null): boolean {
    for (let n: FakeElement | undefined = other ?? undefined; n; n = n.parent) if (n === this) return true;
    return false;
  }
  addEventListener(type: string, listener: Listener): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }
  dispatch(type: string, event: Record<string, unknown> = {}): { defaultPrevented: boolean } {
    const state = { defaultPrevented: false };
    const full = { type, target: this, preventDefault: () => (state.defaultPrevented = true), ...event };
    for (const l of this.listeners.get(type) ?? []) l(full);
    return state;
  }
  getBoundingClientRect(): { left: number; top: number; width: number; height: number } {
    return { left: 0, top: 0, width: this.clientWidth, height: this.clientHeight };
  }
  setPointerCapture(id: number): void {
    this.capturedPointers.add(id);
  }
  releasePointerCapture(id: number): void {
    this.capturedPointers.delete(id);
  }
  hasPointerCapture(id: number): boolean {
    return this.capturedPointers.has(id);
  }

  /** Percorre a subárvore (inclui o próprio nó). */
  walk(visit: (el: FakeElement) => void): void {
    visit(this);
    this.children.forEach((c) => c.walk(visit));
  }
  findAll(predicate: (el: FakeElement) => boolean): FakeElement[] {
    const out: FakeElement[] = [];
    this.walk((el) => {
      if (predicate(el)) out.push(el);
    });
    return out;
  }
  byClass(cls: string): FakeElement[] {
    return this.findAll((el) => (el.attrs.class ?? '').split(/\s+/).includes(cls));
  }
}

export class FakeDocument {
  activeElement: FakeElement | null = null;
  /** `<html>`: só o idioma, que o Properties usa para escolher os textos. */
  documentElement = { lang: '' };
  createElementNS(_ns: string, tag: string): FakeElement {
    return new FakeElement(tag, this);
  }
  createElement(tag: string): FakeElement {
    return new FakeElement(tag, this);
  }
}

/** Raiz do app com medidas, como o `#app` do webview. */
export function fakeRoot(width = 1000, height = 600): FakeElement {
  const doc = new FakeDocument();
  const root = doc.createElement('div');
  root.clientWidth = width;
  root.clientHeight = height;
  return root;
}
