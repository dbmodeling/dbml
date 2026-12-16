//! Auto-layout em camadas (Sugiyama simplificado) e em clusters (`TableGroup`).

use std::collections::HashMap;

use crate::{CARD_W, GROUP_PAD, Pos, Size, Spacing, card_h};

/// Espaçamento horizontal entre camadas do layout canônico do diagrama.
const DIAGRAM_GAP_X: f32 = 104.0;
/// Espaçamento vertical entre tabelas do layout canônico do diagrama.
const DIAGRAM_GAP_Y: f32 = 40.0;
/// Largura de linha por raiz quadrada do número de tabelas, ao quebrar grupos em linhas.
const DIAGRAM_ROW_PER_SQRT: f32 = 760.0;
/// Largura mínima de linha ao quebrar grupos em linhas.
const DIAGRAM_ROW_MIN: f32 = 1650.0;

/// Tamanhos, espaçamento e largura de linha canônicos do auto-layout do diagrama.
pub(crate) fn diagram_params(table_col_counts: &[usize]) -> (Vec<Size>, Spacing, f32) {
    let sizes = table_col_counts
        .iter()
        .map(|&cols| Size {
            w: CARD_W,
            h: card_h(cols),
        })
        .collect();
    let sp = Spacing {
        gap_x: DIAGRAM_GAP_X,
        gap_y: DIAGRAM_GAP_Y,
        margin: 0.0,
    };
    let row = ((table_col_counts.len() as f32).sqrt() * DIAGRAM_ROW_PER_SQRT).max(DIAGRAM_ROW_MIN);
    (sizes, sp, row)
}

/// Computes diagram positions for `table_col_counts` using canonical card dimensions,
/// `edges`, and optional `clusters` (`TableGroup` indices + ungrouped tail cluster).
#[must_use]
pub fn compute_diagram_positions(
    table_col_counts: &[usize],
    edges: &[(usize, usize)],
    clusters: Option<&[Vec<usize>]>,
) -> Vec<Pos> {
    let (sizes, sp, row) = diagram_params(table_col_counts);
    if let Some(clusters) = clusters {
        clustered(&sizes, edges, clusters, &sp, GROUP_PAD, row)
    } else {
        layered(&sizes, edges, &sp)
    }
}

/// Computes layered positions for nodes of `sizes` connected by `edges`.
///
/// Each edge `(source, target)` places `target` (the referenced table) in a layer
/// to the left of `source`. Returns one [`Pos`] per node in `sizes`.
#[must_use]
pub fn layered(sizes: &[Size], edges: &[(usize, usize)], sp: &Spacing) -> Vec<Pos> {
    let n = sizes.len();
    let layer = layers(n, edges);
    let depth = layer.iter().copied().max().map_or(0, |m| m + 1);
    let mut cols: Vec<Vec<usize>> = vec![Vec::new(); depth];
    for (i, &l) in layer.iter().enumerate() {
        cols[l].push(i);
    }

    // vizinhos de cada nó, uma vez só: varrer `edges` por nó seria O(nós x arestas)
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b) in edges {
        if a < n && b < n {
            neighbors[a].push(b);
            if a != b {
                neighbors[b].push(a);
            }
        }
    }

    // baricentro: 2 varreduras (esq→dir pelos vizinhos à esquerda, depois dir→esq)
    let mut order = vec![0f32; n];
    for col in &cols {
        for (r, &i) in col.iter().enumerate() {
            order[i] = r as f32;
        }
    }
    for pass in 0..4 {
        let range: Vec<usize> = if pass % 2 == 0 {
            (1..depth).collect()
        } else {
            (0..depth.saturating_sub(1)).rev().collect()
        };
        for c in range {
            let mut keyed: Vec<(f32, usize)> = cols[c]
                .iter()
                .map(|&i| {
                    let (sum, count) = neighbors[i]
                        .iter()
                        .copied()
                        .filter(|&o| {
                            (pass % 2 == 0 && layer[o] + 1 == c)
                                || (pass % 2 == 1 && layer[o] == c + 1)
                        })
                        .map(|o| order[o])
                        .fold((0.0_f32, 0_usize), |(acc, cnt), v| (acc + v, cnt + 1));
                    let bary = if count == 0 {
                        order[i]
                    } else {
                        sum / count as f32
                    };
                    (bary, i)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            cols[c] = keyed.iter().map(|k| k.1).collect();
            for (r, &i) in cols[c].iter().enumerate() {
                order[i] = r as f32;
            }
        }
    }

    let mut out = vec![Pos { x: 0., y: 0. }; n];
    let mut x = sp.margin;
    for col in &cols {
        let mut y = sp.margin;
        let mut w: f32 = 0.;
        for &i in col {
            out[i] = Pos { x, y };
            y += sizes[i].h + sp.gap_y;
            w = w.max(sizes[i].w);
        }
        x += w + sp.gap_x;
    }
    out
}

/// Camada de cada nó = maior distância até uma tabela sem dependências (arestas
/// de retorno de ciclos são ignoradas via DFS).
///
/// A DFS usa pilha explícita: a profundidade segue a cadeia de FKs e a pilha do Wasm é
/// pequena, então recursão proporcional ao schema abortaria o módulo.
pub(crate) fn layers(n: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    // dependências: a -> b significa "a referencia b"; b fica antes
    let mut deps: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b) in edges {
        if a != b && a < n && b < n && !deps[a].contains(&b) {
            deps[a].push(b);
        }
    }
    let mut state = vec![0u8; n]; // 0 novo, 1 na pilha, 2 pronto
    let mut layer = vec![0usize; n];
    // Quadro: (nó, próxima dependência a visitar, camada acumulada).
    let mut stack: Vec<(usize, usize, usize)> = Vec::new();
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        stack.push((root, 0, 0));
        while let Some(frame) = stack.last_mut() {
            let (i, next, _) = *frame;
            if let Some(&d) = deps[i].get(next) {
                frame.1 += 1;
                match state[d] {
                    0 => {
                        state[d] = 1;
                        stack.push((d, 0, 0));
                    }
                    2 => frame.2 = frame.2.max(layer[d] + 1),
                    _ => {} // aresta de retorno (ciclo): ignorada
                }
            } else {
                layer[i] = frame.2;
                state[i] = 2;
                stack.pop();
                if let Some(parent) = stack.last_mut() {
                    parent.2 = parent.2.max(layer[i] + 1);
                }
            }
        }
    }
    layer
}

/// Computes clustered layered layout for grouped tables, wrapping groups into rows
/// up to `row_width` with internal group padding `pad`.
#[must_use]
pub fn clustered(
    sizes: &[Size],
    edges: &[(usize, usize)],
    clusters: &[Vec<usize>],
    sp: &Spacing,
    pad: f32,
    row_width: f32,
) -> Vec<Pos> {
    let mut out = vec![Pos { x: 0., y: 0. }; sizes.len()];
    let (mut x, mut y, mut row_h) = (sp.margin, sp.margin, 0f32);
    for members in clusters.iter().filter(|m| !m.is_empty()) {
        let local: HashMap<usize, usize> =
            members.iter().enumerate().map(|(i, &g)| (g, i)).collect();
        let sub_sizes: Vec<Size> = members.iter().map(|&i| sizes[i]).collect();
        let sub_edges: Vec<(usize, usize)> = edges
            .iter()
            .filter_map(|(a, b)| Some((*local.get(a)?, *local.get(b)?)))
            .collect();
        let inner = Spacing { margin: 0., ..*sp };
        let pos = layered(&sub_sizes, &sub_edges, &inner);
        let w = pos
            .iter()
            .zip(&sub_sizes)
            .map(|(p, s)| p.x + s.w)
            .fold(0., f32::max)
            + 2. * pad;
        let h = pos
            .iter()
            .zip(&sub_sizes)
            .map(|(p, s)| p.y + s.h)
            .fold(0., f32::max)
            + 2. * pad;
        if x > sp.margin && x + w > row_width {
            x = sp.margin;
            y += row_h + sp.gap_y * 2.;
            row_h = 0.;
        }
        for (k, &g) in members.iter().enumerate() {
            out[g] = Pos {
                x: x + pad + pos[k].x,
                y: y + pad + pos[k].y,
            };
        }
        x += w + sp.gap_x;
        row_h = row_h.max(h);
    }
    out
}
