import { describe, it, expect } from 'vitest';
import { exportToMermaid, exportToSvg } from '../src/export';
import { Schema, SceneGeometry } from '../src/types';

describe('Diagram Export', () => {
  const schema: Schema = {
    tables: [
      {
        name: 'users',
        columns: [
          { name: 'id', ty: 'int', pk: true, not_null: true, unique: false },
          { name: 'email', ty: 'varchar', pk: false, not_null: true, unique: true },
        ],
      },
      {
        name: 'posts',
        columns: [
          { name: 'id', ty: 'int', pk: true, not_null: true, unique: false },
          { name: 'user_id', ty: 'int', pk: false, not_null: true, unique: false },
        ],
      },
    ],
    refs: [
      {
        from: { table: 'posts', column: 'user_id' },
        to: { table: 'users', column: 'id' },
        kind: 'ManyToOne',
      },
    ],
    groups: [],
  };

  const positions = {
    users: { x: 50, y: 50 },
    posts: { x: 350, y: 50 },
  };

  it('should export to Mermaid erDiagram with valid syntax and cardinality', () => {
    const mermaid = exportToMermaid(schema);

    expect(mermaid).toContain('erDiagram');
    expect(mermaid).toContain('users {');
    expect(mermaid).toContain('int id PK');
    expect(mermaid).toContain('varchar email UK');
    expect(mermaid).toContain('posts {');
    expect(mermaid).toContain('posts }o--|| users : "user_id to id"');
  });

  it('should export to SVG containing vector nodes and edges', () => {
    const svg = exportToSvg(schema, positions);

    expect(svg).toContain('<svg');
    expect(svg).toContain('</svg>');
    expect(svg).toContain('users');
    expect(svg).toContain('posts');
    expect(svg).toContain('path d="M');
    expect(svg).toContain('class="table-box"');
  });

  it('preserves the canvas grid, moved group, schema labels and enum cards', () => {
    const accented = { ...schema.tables[0], schema: 'auth', color: '#589aed' };
    const svg = exportToSvg(
      { ...schema, tables: [accented], refs: [] },
      { 'auth.users': { x: 200, y: 100 }, 'enum:status': { x: 600, y: 100 } },
      {
        groups: [{ name: 'Identity', tables: ['auth.users'], x: 0, y: 0, w: 10, h: 10, color: '#589aed', count: 1 }],
        tables: [{ name: 'auth.users', x: 0, y: 0, w: 260, h: 112, tint: '#589aed', fk_columns: [] }],
        enums: [{ name: 'status', x: 0, y: 0, w: 220, h: 78, values: ['Active'], referenced_by: ['auth.users'] }],
        edges: [],
        positions: {},
      },
      'light',
      {},
      { zoom: 0.5, selection: ['auth.users'] }
    );

    expect(svg).toContain('id="dot-grid" width="48"');
    expect(svg).toContain('@font-face');
    expect(svg).toContain('x="176.5" y="68.5" width="307"');
    expect(svg).toContain('>auth</text>');
    expect(svg).toContain('transform="translate(600 100)"');
    expect(svg).toContain('>Active</text>');
    expect(svg).toContain('class="column-badge middle" text-anchor="end" fill="#6b6e75">UQ</text>');
  });

  describe('grupos recolhidos (#196)', () => {
    const grouped: Schema = {
      ...schema,
      groups: [{ name: 'Núcleo', tables: ['users', 'posts'], color: '#4ab074' }],
    };
    const sceneOf = (extra: Partial<SceneGeometry>): SceneGeometry => ({
      positions: {},
      tables: [
        { name: 'users', x: 50, y: 50, w: 260, h: 120, fk_columns: [], collapsed_in: 'Núcleo' },
        { name: 'posts', x: 350, y: 50, w: 260, h: 120, fk_columns: [], collapsed_in: 'Núcleo' },
      ],
      groups: [],
      edges: [],
      ...extra,
    });
    const block = { group: 'Núcleo', x: 50, y: 50, w: 260, h: 96, color: '#4ab074', count: 2, tables: ['users', 'posts'] };
    const link = (count: number) => ({
      kind: 'relation' as const,
      from: { kind: 'table' as const, name: 'outside' },
      to: { kind: 'group_block' as const, name: 'Núcleo' },
      count, ax: 700, ay: 70, bx: 310, by: 98, sa: -1, sb: 1,
      points: [{ x: 700, y: 70 }, { x: 310, y: 98 }],
      svg_path: 'M 700.00 70.00 L 310.00 98.00',
      label_pos: { x: 505, y: 84 },
    });

    it('desenha o bloco no lugar das tabelas escondidas e não desenha a moldura', () => {
      const svg = exportToSvg(grouped, positions, sceneOf({ blocks: [block] }));
      expect(svg).toContain('>Núcleo</text>');
      expect(svg).toContain('>2 tabelas</text>');
      expect(svg).toContain('transform="translate(50 50)"');
      expect(svg).not.toContain('class="header-title middle"');
      expect(svg).not.toContain('class="group-label middle"');
    });

    it('mostra o contador da ligação agrupada só a partir de duas relações', () => {
      const many = exportToSvg(grouped, positions, sceneOf({ blocks: [block], grouped_links: [link(3)] }));
      expect(many).toContain('M 700.00 70.00 L 310.00 98.00');
      expect(many).toContain('class="link-counter" text-anchor="middle"');
      expect(many).toContain('>3</text>');
      const single = exportToSvg(grouped, positions, sceneOf({ blocks: [block], grouped_links: [link(1)] }));
      expect(single).toContain('M 700.00 70.00 L 310.00 98.00');
      expect(single).not.toContain('class="link-counter" text-anchor="middle"');
    });

    it('usa o singular com uma tabela', () => {
      const svg = exportToSvg(grouped, positions, sceneOf({ blocks: [{ ...block, count: 1, tables: ['users'] }] }));
      expect(svg).toContain('>1 tabela</text>');
    });

    it('sem blocos o SVG é o mesmo, com ou sem os campos novos', () => {
      const visible: SceneGeometry = {
        positions: {},
        tables: [
          { name: 'users', x: 50, y: 50, w: 260, h: 120, fk_columns: [] },
          { name: 'posts', x: 350, y: 50, w: 260, h: 120, fk_columns: [] },
        ],
        groups: [],
        edges: [],
      };
      expect(exportToSvg(schema, positions, { ...visible, blocks: [], grouped_links: [] }))
        .toBe(exportToSvg(schema, positions, visible));
    });
  });
});
