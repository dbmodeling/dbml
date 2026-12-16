//! Auto-layout com grupos recolhidos e deslocamento do grupo (#196, D4, D7 e D8).
//!
//! Funções puras: o grupo recolhido entra no auto-layout como um nó do tamanho do bloco e, depois,
//! as tabelas escondidas andam juntas pelo deslocamento que o bloco recebeu, o que preserva o
//! arranjo interno. Recolher ou expandir em si nunca move tabelas (D8): só o auto-layout e o
//! arrasto do bloco alteram posições.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use schema::Schema;

use crate::layered::diagram_params;
use crate::{GROUP_BLOCK_H, GROUP_BLOCK_W, GROUP_PAD, Pos, Size, Spacing, clustered};

/// Estado de recolhimento dos clusters, para [`clustered_collapsed`].
#[derive(Debug, Clone, Copy)]
pub struct CollapsedClusters<'a> {
    /// Um flag por cluster (mesma ordem de `clusters`); falta de flag conta como expandido.
    pub collapsed: &'a [bool],
    /// Posição atual de cada tabela (mesma indexação de `sizes`). O arranjo interno dos grupos
    /// recolhidos sai daqui, e o canto superior esquerdo da caixa deles é a âncora do bloco.
    pub current: &'a [Pos],
}

/// Desloca todas as tabelas de `group` por `(dx, dy)` em `positions` (arrasto do bloco, D4).
///
/// `positions` é indexado pelo nome qualificado da tabela. Tabelas do grupo sem posição são
/// ignoradas, assim como grupo inexistente; as demais tabelas não se movem.
pub fn translate_group<S: BuildHasher>(
    schema: &Schema,
    positions: &mut HashMap<String, Pos, S>,
    group: &str,
    dx: f32,
    dy: f32,
) {
    translate_members(schema, positions, group, dx, dy, |_| true);
}

/// Como [`translate_group`] para o arrasto de um bloco recolhido: pula as tabelas cujo nó visível
/// é o bloco de OUTRO grupo recolhido (tabela em dois grupos recolhidos fica com o primeiro, na
/// ordem do schema, igual a `visible_graph`), para o arrasto não puxar a tabela de outro bloco.
pub fn translate_collapsed_group<S: BuildHasher, C: BuildHasher>(
    schema: &Schema,
    positions: &mut HashMap<String, Pos, S>,
    group: &str,
    dx: f32,
    dy: f32,
    collapsed: &HashSet<String, C>,
) {
    // dono de cada tabela posicionada: o primeiro grupo recolhido que a contém
    let mut owner: HashMap<String, &str> = HashMap::new();
    for g in schema.groups.iter().filter(|g| collapsed.contains(&g.name)) {
        for qualified in g
            .tables
            .iter()
            .filter_map(|name| schema.table(name).map(schema::Table::qualified_name))
            .filter(|qualified| positions.contains_key(qualified))
        {
            owner.entry(qualified).or_insert(g.name.as_str());
        }
    }
    translate_members(schema, positions, group, dx, dy, |qualified| {
        owner.get(qualified).is_none_or(|&o| o == group)
    });
}

/// Desloca as tabelas de `group` aceitas por `keep` (recebe o nome qualificado).
fn translate_members<S: BuildHasher>(
    schema: &Schema,
    positions: &mut HashMap<String, Pos, S>,
    group: &str,
    dx: f32,
    dy: f32,
    keep: impl Fn(&str) -> bool,
) {
    let Some(group) = schema.groups.iter().find(|g| g.name == group) else {
        return;
    };
    // conjunto: o mesmo nome repetido no grupo não pode ser deslocado duas vezes
    let members: HashSet<String> = group
        .tables
        .iter()
        .filter_map(|name| schema.table(name).map(schema::Table::qualified_name))
        .filter(|qualified| keep(qualified))
        .collect();
    for name in members {
        if let Some(pos) = positions.get_mut(&name) {
            pos.x += dx;
            pos.y += dy;
        }
    }
}

/// Variante de [`clustered`] em que cada cluster recolhido vira um nó do tamanho do bloco.
///
/// O bloco entra no layout como um único nó (arestas internas ao grupo somem; arestas para fora
/// passam a ligar o bloco). Depois, as tabelas escondidas são deslocadas em conjunto pelo
/// mesmo delta que o bloco recebeu em relação à sua âncora atual, preservando o arranjo interno
/// (D7). Sem nenhum cluster recolhido, o resultado é idêntico ao de [`clustered`].
///
/// Uma tabela em mais de um cluster recolhido fica com o primeiro, e tabelas de um cluster
/// recolhido não participam de clusters expandidos (mesma regra de `visible_graph`).
#[must_use]
pub fn clustered_collapsed(
    sizes: &[Size],
    edges: &[(usize, usize)],
    clusters: &[Vec<usize>],
    state: &CollapsedClusters<'_>,
    sp: &Spacing,
    pad: f32,
    row_width: f32,
) -> Vec<Pos> {
    let is_collapsed = |c: usize| state.collapsed.get(c).copied().unwrap_or(false);
    if !(0..clusters.len()).any(is_collapsed) {
        return clustered(sizes, edges, clusters, sp, pad, row_width);
    }

    // dono de cada tabela escondida: o primeiro cluster recolhido que a contém
    let mut owner: HashMap<usize, usize> = HashMap::new();
    for (c, members) in clusters
        .iter()
        .enumerate()
        .filter(|(c, _)| is_collapsed(*c))
    {
        for &t in members.iter().filter(|&&t| t < sizes.len()) {
            owner.entry(t).or_insert(c);
        }
    }

    // problema reduzido: tabelas visíveis mantêm a ordem; cada bloco ganha um índice novo
    let mut reduced_of: Vec<Option<usize>> = vec![None; sizes.len()];
    let mut reduced_sizes: Vec<Size> = Vec::new();
    for (t, size) in sizes
        .iter()
        .enumerate()
        .filter(|(t, _)| !owner.contains_key(t))
    {
        reduced_of[t] = Some(reduced_sizes.len());
        reduced_sizes.push(*size);
    }
    let mut blocks: Vec<(usize, usize)> = Vec::new(); // (cluster, índice reduzido do bloco)
    let mut reduced_clusters: Vec<Vec<usize>> = Vec::with_capacity(clusters.len());
    for (c, members) in clusters.iter().enumerate() {
        if is_collapsed(c) {
            if !owner.values().any(|&o| o == c) {
                continue; // cluster vazio ou sem tabela própria: não gera bloco (D12)
            }
            let id = reduced_sizes.len();
            reduced_sizes.push(Size {
                w: GROUP_BLOCK_W,
                h: GROUP_BLOCK_H,
            });
            blocks.push((c, id));
            reduced_clusters.push(vec![id]);
        } else {
            reduced_clusters.push(members.iter().filter_map(|&t| reduced_of[t]).collect());
        }
    }
    for &(c, id) in &blocks {
        for (&t, _) in owner.iter().filter(|(_, o)| **o == c) {
            reduced_of[t] = Some(id);
        }
    }
    let reduced_edges: Vec<(usize, usize)> = edges
        .iter()
        .filter_map(|&(a, b)| {
            let (ra, rb) = (*reduced_of.get(a)?, *reduced_of.get(b)?);
            let (ra, rb) = (ra?, rb?);
            (ra != rb).then_some((ra, rb))
        })
        .collect();
    let placed = clustered(
        &reduced_sizes,
        &reduced_edges,
        &reduced_clusters,
        sp,
        pad,
        row_width,
    );

    let mut out = vec![Pos { x: 0., y: 0. }; sizes.len()];
    for (t, slot) in out.iter_mut().enumerate() {
        if let (Some(r), false) = (reduced_of[t], owner.contains_key(&t)) {
            *slot = placed[r];
        }
    }
    for &(c, id) in &blocks {
        let members: Vec<usize> = owner
            .iter()
            .filter(|(_, o)| **o == c)
            .map(|(&t, _)| t)
            .collect();
        let current = |t: usize| {
            state
                .current
                .get(t)
                .copied()
                .unwrap_or(Pos { x: 0., y: 0. })
        };
        let anchor = Pos {
            x: members
                .iter()
                .map(|&t| current(t).x)
                .fold(f32::MAX, f32::min),
            y: members
                .iter()
                .map(|&t| current(t).y)
                .fold(f32::MAX, f32::min),
        };
        let (dx, dy) = (placed[id].x - anchor.x, placed[id].y - anchor.y);
        for t in members {
            let p = current(t);
            out[t] = Pos {
                x: p.x + dx,
                y: p.y + dy,
            };
        }
    }
    out
}

/// Versão de [`crate::compute_diagram_positions`] com clusters recolhidos: mesmas dimensões
/// canônicas, mas cada cluster recolhido entra como um nó do tamanho do bloco.
#[must_use]
pub fn compute_diagram_positions_collapsed(
    table_col_counts: &[usize],
    edges: &[(usize, usize)],
    clusters: &[Vec<usize>],
    state: &CollapsedClusters<'_>,
) -> Vec<Pos> {
    let (sizes, sp, row) = diagram_params(table_col_counts);
    clustered_collapsed(&sizes, edges, clusters, state, &sp, GROUP_PAD, row)
}

#[cfg(test)]
mod tests {
    use schema::{Group, Table};

    use super::*;
    use crate::{CARD_W, Rect, VisibleNode, visible_graph};

    /// Deslocamento horizontal do arrasto do bloco nos testes (px de mundo).
    const DRAG_DX: f32 = 200.0;
    /// Deslocamento vertical do arrasto do bloco nos testes (px de mundo).
    const DRAG_DY: f32 = -35.0;
    /// Altura de cartão usada nos testes.
    const CARD_H: f32 = 120.0;
    /// Espaçamento do layout de teste.
    const SP: Spacing = Spacing {
        gap_x: 104.0,
        gap_y: 40.0,
        margin: 0.0,
    };
    /// Padding de grupo do layout de teste.
    const PAD: f32 = 32.0;
    /// Largura de linha larga o bastante para nunca quebrar.
    const ROW: f32 = 100_000.0;

    fn schema_of(tables: &[&str], groups: &[(&str, &[&str])]) -> Schema {
        Schema {
            tables: tables
                .iter()
                .map(|n| Table {
                    name: (*n).to_owned(),
                    ..Table::default()
                })
                .collect(),
            groups: groups
                .iter()
                .map(|(name, members)| Group {
                    name: (*name).to_owned(),
                    tables: members.iter().map(|t| (*t).to_owned()).collect(),
                    ..Group::default()
                })
                .collect(),
            ..Schema::default()
        }
    }

    fn pos(x: f32, y: f32) -> Pos {
        Pos { x, y }
    }

    fn sizes(n: usize) -> Vec<Size> {
        vec![
            Size {
                w: CARD_W,
                h: CARD_H
            };
            n
        ]
    }

    #[test]
    fn bloco_arrastado_move_todas_as_tabelas_com_o_mesmo_delta() {
        let s = schema_of(&["a", "b", "c", "x"], &[("G", &["a", "b", "c"])]);
        let mut positions: HashMap<String, Pos> = HashMap::from([
            ("a".to_owned(), pos(10.0, 20.0)),
            ("b".to_owned(), pos(300.0, 80.0)),
            ("c".to_owned(), pos(10.0, 260.0)),
            ("x".to_owned(), pos(900.0, 900.0)),
        ]);
        let before = positions.clone();
        translate_group(&s, &mut positions, "G", DRAG_DX, DRAG_DY);
        for name in ["a", "b", "c"] {
            assert_eq!(positions[name].x, before[name].x + DRAG_DX, "{name}");
            assert_eq!(positions[name].y, before[name].y + DRAG_DY, "{name}");
        }
        // arranjo interno idêntico: diferenças entre tabelas do grupo não mudam
        assert_eq!(
            positions["b"].x - positions["a"].x,
            before["b"].x - before["a"].x
        );
        assert_eq!(
            positions["c"].y - positions["a"].y,
            before["c"].y - before["a"].y
        );
        // fora do grupo, nada se move
        assert_eq!(positions["x"], before["x"]);
    }

    #[test]
    fn translate_group_ignora_grupo_inexistente_e_tabela_sem_posicao() {
        let s = schema_of(&["a", "b"], &[("G", &["a", "b"])]);
        let mut positions: HashMap<String, Pos> = HashMap::from([("a".to_owned(), pos(1.0, 2.0))]);
        translate_group(&s, &mut positions, "Fantasma", DRAG_DX, DRAG_DY);
        assert_eq!(positions["a"], pos(1.0, 2.0));
        translate_group(&s, &mut positions, "G", DRAG_DX, DRAG_DY);
        assert_eq!(positions.len(), 1);
        assert_eq!(positions["a"], pos(1.0 + DRAG_DX, 2.0 + DRAG_DY));
    }

    #[test]
    fn translate_group_nao_desloca_duas_vezes_nome_repetido() {
        let s = schema_of(&["a"], &[("G", &["a", "a"])]);
        let mut positions: HashMap<String, Pos> = HashMap::from([("a".to_owned(), pos(0.0, 0.0))]);
        translate_group(&s, &mut positions, "G", DRAG_DX, DRAG_DY);
        assert_eq!(positions["a"], pos(DRAG_DX, DRAG_DY));
    }

    #[test]
    fn translate_collapsed_group_nao_move_tabela_que_pertence_a_outro_bloco() {
        // `t` está em G1 e G2, ambos recolhidos: o bloco visível dela é o de G1 (primeiro no schema)
        let s = schema_of(
            &["t", "u", "v"],
            &[("G1", &["t", "u"]), ("G2", &["t", "v"])],
        );
        let positions: HashMap<String, Pos> = HashMap::from([
            ("t".to_owned(), pos(10.0, 20.0)),
            ("u".to_owned(), pos(300.0, 80.0)),
            ("v".to_owned(), pos(600.0, 90.0)),
        ]);
        let collapsed = HashSet::from(["G1".to_owned(), "G2".to_owned()]);

        let mut moved = positions.clone();
        translate_collapsed_group(&s, &mut moved, "G2", DRAG_DX, DRAG_DY, &collapsed);
        assert_eq!(moved["t"], positions["t"], "t pertence ao bloco de G1");
        assert_eq!(moved["u"], positions["u"]);
        assert_eq!(moved["v"], pos(600.0 + DRAG_DX, 90.0 + DRAG_DY));

        let mut moved = positions.clone();
        translate_collapsed_group(&s, &mut moved, "G1", DRAG_DX, DRAG_DY, &collapsed);
        assert_eq!(moved["t"], pos(10.0 + DRAG_DX, 20.0 + DRAG_DY));
        assert_eq!(moved["u"], pos(300.0 + DRAG_DX, 80.0 + DRAG_DY));
        assert_eq!(moved["v"], positions["v"]);
    }

    #[test]
    fn translate_collapsed_group_sem_outros_recolhidos_equivale_a_translate_group() {
        let s = schema_of(
            &["t", "u", "v"],
            &[("G1", &["t", "u"]), ("G2", &["t", "v"])],
        );
        let positions: HashMap<String, Pos> = HashMap::from([
            ("t".to_owned(), pos(10.0, 20.0)),
            ("u".to_owned(), pos(300.0, 80.0)),
            ("v".to_owned(), pos(600.0, 90.0)),
        ]);
        // só G2 recolhido: `t` fica com G2 (G1 expandido não a esconde)
        let mut a = positions.clone();
        let mut b = positions;
        translate_collapsed_group(
            &s,
            &mut a,
            "G2",
            DRAG_DX,
            DRAG_DY,
            &HashSet::from(["G2".to_owned()]),
        );
        translate_group(&s, &mut b, "G2", DRAG_DX, DRAG_DY);
        assert_eq!(a, b);
    }

    /// Tamanhos, arestas, clusters e posições atuais de um cenário de teste.
    type Scenario = (Vec<Size>, Vec<(usize, usize)>, Vec<Vec<usize>>, Vec<Pos>);

    /// Cenário: `x` referencia `a` (do grupo recolhido {a, b, c}); `a`, `b`, `c` com arranjo livre.
    fn scenario() -> Scenario {
        // índices: 0 a, 1 b, 2 c, 3 x
        let current = vec![
            pos(1000.0, 500.0),
            pos(1400.0, 560.0),
            pos(1000.0, 800.0),
            pos(0.0, 0.0),
        ];
        (
            sizes(4),
            vec![(3, 0), (0, 1)],
            vec![vec![0, 1, 2], vec![3]],
            current,
        )
    }

    #[test]
    fn auto_layout_com_grupo_recolhido_preserva_posicoes_relativas_internas() {
        let (sz, edges, clusters, current) = scenario();
        let collapsed = [true, false];
        let out = clustered_collapsed(
            &sz,
            &edges,
            &clusters,
            &CollapsedClusters {
                collapsed: &collapsed,
                current: &current,
            },
            &SP,
            PAD,
            ROW,
        );
        for t in [1, 2] {
            assert_eq!(out[t].x - out[0].x, current[t].x - current[0].x, "t{t} x");
            assert_eq!(out[t].y - out[0].y, current[t].y - current[0].y, "t{t} y");
        }
        // o canto superior esquerdo da caixa do grupo é onde o bloco foi colocado no layout reduzido
        let reduced_sizes = [
            sz[3],
            Size {
                w: GROUP_BLOCK_W,
                h: GROUP_BLOCK_H,
            },
        ];
        let block = clustered(
            &reduced_sizes,
            &[(0, 1)],
            &[vec![1], vec![0]],
            &SP,
            PAD,
            ROW,
        );
        // `x` fica onde o layout reduzido o põe; o bloco ocupa a posição do grupo
        assert_eq!(out[3], block[0]);
        let min_x = out.iter().take(3).map(|p| p.x).fold(f32::MAX, f32::min);
        let min_y = out.iter().take(3).map(|p| p.y).fold(f32::MAX, f32::min);
        assert_eq!((min_x, min_y), (block[1].x, block[1].y));
    }

    #[test]
    fn sem_recolhidos_resultado_identico_ao_clustered() {
        let (sz, edges, clusters, current) = scenario();
        let expected = clustered(&sz, &edges, &clusters, &SP, PAD, ROW);
        for flags in [&[][..], &[false, false][..]] {
            let out = clustered_collapsed(
                &sz,
                &edges,
                &clusters,
                &CollapsedClusters {
                    collapsed: flags,
                    current: &current,
                },
                &SP,
                PAD,
                ROW,
            );
            assert_eq!(out, expected);
        }
    }

    #[test]
    fn cluster_recolhido_vazio_nao_gera_bloco() {
        let sz = sizes(2);
        let clusters = vec![vec![], vec![0, 1]];
        let current = vec![pos(0.0, 0.0), pos(300.0, 0.0)];
        let out = clustered_collapsed(
            &sz,
            &[],
            &clusters,
            &CollapsedClusters {
                collapsed: &[true, false],
                current: &current,
            },
            &SP,
            PAD,
            ROW,
        );
        assert_eq!(out, clustered(&sz, &[], &clusters, &SP, PAD, ROW));
    }

    #[test]
    fn recolher_ou_expandir_nao_altera_posicoes() {
        // D8: o grafo visível é só leitura; as posições de entrada não mudam
        let s = schema_of(&["a", "b", "x"], &[("G", &["a", "b"])]);
        let rects: HashMap<String, Rect> = HashMap::from([
            (
                "a".to_owned(),
                Rect {
                    x: 40.0,
                    y: 70.0,
                    w: CARD_W,
                    h: CARD_H,
                },
            ),
            (
                "b".to_owned(),
                Rect {
                    x: 400.0,
                    y: 10.0,
                    w: CARD_W,
                    h: CARD_H,
                },
            ),
            (
                "x".to_owned(),
                Rect {
                    x: 900.0,
                    y: 90.0,
                    w: CARD_W,
                    h: CARD_H,
                },
            ),
        ]);
        let before = rects.clone();
        let collapsed = HashSet::from(["G".to_owned()]);
        let hidden = visible_graph(&s, &rects, &collapsed);
        let shown = visible_graph(&s, &rects, &HashSet::new());
        assert_eq!(rects, before);
        // expandido: cada tabela volta exatamente onde estava
        for node in &shown.nodes {
            let VisibleNode::Table { name, rect } = node else {
                panic!("expandido não tem bloco");
            };
            assert_eq!(*rect, before[name]);
        }
        // recolhido: o bloco ancora no canto superior esquerdo, sem mover ninguém
        let block = hidden
            .nodes
            .iter()
            .find_map(|n| match n {
                VisibleNode::GroupBlock { rect, .. } => Some(*rect),
                VisibleNode::Table { .. } => None,
            })
            .expect("bloco de G");
        assert_eq!((block.x, block.y), (40.0, 10.0));
        // alternar de volta reproduz o mesmo grafo
        assert_eq!(visible_graph(&s, &rects, &HashSet::new()), shown);
    }

    #[test]
    fn compute_diagram_sem_recolhidos_equivale_ao_atual() {
        let counts = [3, 2, 5, 1];
        let edges = [(1, 0), (2, 0), (3, 2)];
        let clusters = vec![vec![0, 1], vec![2, 3]];
        let current = vec![pos(0.0, 0.0); counts.len()];
        let out = compute_diagram_positions_collapsed(
            &counts,
            &edges,
            &clusters,
            &CollapsedClusters {
                collapsed: &[false, false],
                current: &current,
            },
        );
        assert_eq!(
            out,
            crate::compute_diagram_positions(&counts, &edges, Some(&clusters))
        );
    }
}
