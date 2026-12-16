//! Auto-layout, chaves/medidas de enum, roteamento das relações, edição de arestas e hit-testing.

use crate::glass::{TABLE_COLORS, hex};
use diagram_export::{EdgeStyle, EdgeStyles};
use gpui_kit::*;
use schema::Schema;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use layout::{CARD_W, HEADER_H, ROW_H, card_h};

use super::basic_edit::slot_offset_y;
use super::{Curve, Diagram, DiagramEvent, RefGeom, RefPair};

impl Diagram {
    /// Fim de arrasto; o retângulo de seleção seleciona as tabelas que ele toca.
    /// Coluna sob o ponto (mundo), para soltar uma relação.
    pub(super) fn column_at(&self, p: (f32, f32)) -> Option<(String, String)> {
        self.drawn_schema().tables.iter().find_map(|t| {
            let qname = t.qualified_name();
            let &(x, y) = self.pos.get(&qname)?;
            if self.is_hidden(&qname) {
                return None;
            }
            let inside =
                p.0 >= x && p.0 <= x + CARD_W && p.1 >= y && p.1 <= y + card_h(t.columns.len());
            let row = ((p.1 - y - HEADER_H - 4.) / ROW_H).floor();
            (inside && row >= 0.)
                .then(|| t.columns.get(row as usize))
                .flatten()
                .map(|c| (qname, c.name.clone()))
        })
    }

    /// Tabela sob o ponto (mundo), para soltar uma relação em qualquer parte do cartão.
    pub(super) fn table_at(&self, p: (f32, f32)) -> Option<(String, String)> {
        self.drawn_schema().tables.iter().find_map(|t| {
            let qname = t.qualified_name();
            let &(x, y) = self.pos.get(&qname)?;
            if self.is_hidden(&qname) {
                return None;
            }
            let inside =
                p.0 >= x && p.0 <= x + CARD_W && p.1 >= y && p.1 <= y + card_h(t.columns.len());
            if !inside {
                return None;
            }
            let pk_col = t
                .columns
                .iter()
                .chain(&t.hidden_columns)
                .find(|c| c.pk)
                .or_else(|| t.columns.first().or(t.hidden_columns.first()))
                .map_or_else(|| "id".to_string(), |c| c.name.clone());
            Some((qname, pk_col))
        })
    }

    /// Geometria de uma relação: (tabela origem, tabela destino, chave do sidecar, curva já com o
    /// estilo, curva automática, trechos desenhados), em mundo. Sem estilo, os trechos desviam dos
    /// outros cartões. `None` se faltar tabela ou coluna.
    pub(super) fn compute_ref_geom(&self, r: &schema::Ref) -> Option<RefGeom> {
        let schema = self.drawn_schema();
        let ft = schema.table(&r.from.qualified_table())?;
        let tt = schema.table(&r.to.qualified_table())?;
        let from_slot = ft.column_slot(&r.from.column)?;
        let to_slot = tt.column_slot(&r.to.column)?;
        let (source_key, target_key) = (ft.qualified_name(), tt.qualified_name());
        // ponta escondida em um bloco: a relação entra na ligação agrupada do bloco
        if self.is_hidden(&source_key) || self.is_hidden(&target_key) {
            return None;
        }
        let (ax, ay) = *self.pos.get(&source_key)?;
        let (bx, by) = *self.pos.get(&target_key)?;
        let ay = ay + slot_offset_y(from_slot);
        let by = by + slot_offset_y(to_slot);
        let auto = diagram_export::relation_curve(ax, ay, bx, by);
        let key = diagram_export::edge_key(&source_key, &r.from, &target_key, &r.to);
        let style = self.edges.get(&key);
        let curve = diagram_export::styled_curve(auto, style);
        let segs = if style.is_some() {
            vec![curve]
        } else {
            let ends = [
                layout::NodeId::Table(source_key.clone()),
                layout::NodeId::Table(target_key.clone()),
            ];
            let obstacles: Vec<layout::Rect> = self
                .visible_rects()
                .into_iter()
                .filter(|(id, _)| !ends.contains(id))
                .map(|(_, rect)| rect)
                .collect();
            diagram_export::relation_segments(ax, ay, bx, by, &obstacles)
        };
        Some((source_key, target_key, key, curve, auto, segs))
    }

    /// Impressão digital do que as rotas dependem: relações (`schema_rev`), posição e altura de
    /// cada cartão, e estilos de relação. Custa O(tabelas + estilos), sem rotear nada.
    pub(super) fn route_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.schema_rev.hash(&mut h);
        for t in &self.drawn_schema().tables {
            t.columns.len().hash(&mut h);
            if let Some(&(x, y)) = self.pos.get(&t.qualified_name()) {
                x.to_bits().hash(&mut h);
                y.to_bits().hash(&mut h);
            }
        }
        // soma de hashes por entrada: independe da ordem de iteração do mapa
        let styles = self.edges.iter().fold(0_u64, |acc, (key, st)| {
            let mut e = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut e);
            (st.straight, st.dx.to_bits(), st.dy.to_bits()).hash(&mut e);
            acc.wrapping_add(e.finish())
        });
        styles.hash(&mut h);
        // recolhimento e modo Comparar mudam os nós visíveis (e, com eles, os obstáculos)
        self.diff.is_some().hash(&mut h);
        self.collapsed_groups.hash(&mut h);
        h.finish()
    }

    /// Descarta as rotas em cache se algo de que dependem mudou. Chamar uma vez por quadro
    /// (e por evento de mouse) antes de ler `ref_geom`.
    pub(super) fn validate_routes(&self) {
        let fp = self.route_fingerprint();
        let mut cache = self.route_cache.borrow_mut();
        if cache.fingerprint != Some(fp) {
            cache.fingerprint = Some(fp);
            cache.geoms.clear();
        }
    }

    /// Geometria da relação `idx` (índice em `schema.refs`), do cache de rotas. `None` se faltar
    /// tabela ou coluna.
    pub(super) fn ref_geom(&self, idx: usize) -> Option<Rc<RefGeom>> {
        if let Some(hit) = self.route_cache.borrow().geoms.get(&idx) {
            return hit.clone();
        }
        let geom = self
            .schema
            .refs
            .get(idx)
            .and_then(|r| self.compute_ref_geom(r))
            .map(Rc::new);
        self.route_cache
            .borrow_mut()
            .geoms
            .insert(idx, geom.clone());
        geom
    }

    pub(super) fn is_selected_ref(
        &self,
        source_key: &str,
        r: &schema::Ref,
        target_key: &str,
    ) -> bool {
        self.selected_ref.as_ref().is_some_and(|(f, t)| {
            f.0 == source_key && f.1 == r.from.column && t.0 == target_key && t.1 == r.to.column
        })
    }

    /// Relação (`Ref`) sob o ponto (mundo), amostrando a Bézier (~6 px na tela).
    pub(super) fn ref_at(&self, p: (f32, f32)) -> Option<RefPair> {
        self.validate_routes();
        self.schema.refs.iter().enumerate().find_map(|(i, r)| {
            let geom = self.ref_geom(i)?;
            let (source_key, target_key, _, _, _, segs) = &*geom;
            segs.iter()
                .any(|c| crate::canvas_geom::point_hits_curve(p, c, 6. / self.zoom))
                .then(|| {
                    (
                        (source_key.clone(), r.from.column.clone()),
                        (target_key.clone(), r.to.column.clone()),
                    )
                })
        })
    }

    /// Chave, curva com estilo e curva automática da relação selecionada.
    pub(super) fn selected_edge(&self) -> Option<(String, Curve, Curve, layout::Pos)> {
        self.validate_routes();
        self.schema.refs.iter().enumerate().find_map(|(i, r)| {
            let geom = self.ref_geom(i)?;
            let (s, t, key, curve, auto, segs) = &*geom;
            // alça no meio do trecho desenhado (a rota que desvia pode não ser a curva)
            let mid = diagram_export::curve_mid(&segs[segs.len() / 2]);
            self.is_selected_ref(s, r, t)
                .then(|| (key.clone(), *curve, *auto, mid))
        })
    }

    /// O ponto (mundo) cai na alça da relação selecionada (círculo de ~8 px no ponto médio).
    pub(super) fn on_edge_handle(&self, p: (f32, f32)) -> bool {
        self.selected_edge()
            .is_some_and(|(_, _, _, m)| (p.0 - m.x).hypot(p.1 - m.y) <= 8. / self.zoom)
    }

    pub fn edges(&self) -> &EdgeStyles {
        &self.edges
    }

    pub fn set_edges(&mut self, edges: EdgeStyles) {
        self.edges = edges;
    }

    /// Move a alça da relação selecionada por (mx, my) em mundo: dx/dy andam /0.75 para a alça
    /// acompanhar o ponteiro. Relação reta vira curva a partir da posição reta atual.
    pub(super) fn move_edge(&mut self, mx: f32, my: f32) {
        let Some((key, curve, auto, _)) = self.selected_edge() else {
            return;
        };
        let old = self.edges.get(&key).copied().unwrap_or_default();
        let (ox, oy) = if old.straight {
            let (s, a) = (
                diagram_export::curve_mid(&curve),
                diagram_export::curve_mid(&auto),
            );
            ((s.x - a.x) / 0.75, (s.y - a.y) / 0.75)
        } else {
            (old.dx, old.dy)
        };
        let style = EdgeStyle {
            straight: false,
            dx: ox + mx / 0.75,
            dy: oy + my / 0.75,
        };
        if style == EdgeStyle::default() {
            self.edges.remove(&key);
        } else {
            self.edges.insert(key, style);
        }
    }

    /// Relação reta/curva (`reset = false`) ou restauração da curva automática.
    pub fn edit_edge(&mut self, reset: bool, cx: &mut Context<Self>) {
        if self.layout_locked() {
            return;
        }
        let Some((key, _, _, _)) = self.selected_edge() else {
            return;
        };
        let before = self.edges.clone();
        let cur = self.edges.get(&key).copied();
        let next = match cur {
            _ if reset => None,
            Some(s) if s.straight => Some(EdgeStyle {
                straight: false,
                ..s
            }),
            s => Some(EdgeStyle {
                straight: true,
                ..s.unwrap_or_default()
            }),
        }
        .filter(|s| *s != EdgeStyle::default());
        match next {
            Some(s) => self.edges.insert(key, s),
            None => self.edges.remove(&key),
        };
        if self.edges != before {
            cx.emit(DiagramEvent::EdgesChanged(before));
        }
        cx.notify();
    }

    /// Alvo válido de uma relação em arraste: coluna (ou cartão) de outra tabela.
    /// Um bloco recolhido está por cima das tabelas e recusa a relação (orienta a expandir).
    pub(super) fn link_target(
        &self,
        from: &(String, String),
        at: (f32, f32),
    ) -> Option<(String, String)> {
        if self.block_at(at).is_some() {
            return None;
        }
        self.column_at(at)
            .or_else(|| self.table_at(at))
            .filter(|to| to.0 != from.0)
    }
}

pub(super) fn auto_layout(schema: &Schema) -> HashMap<String, (f32, f32)> {
    auto_layout_collapsed(schema, &HashSet::new(), &HashMap::new())
}

/// Auto-layout em que cada grupo de `collapsed` é um nó do tamanho do bloco e suas tabelas andam
/// juntas a partir de `current`, preservando o arranjo interno (D7).
pub(super) fn auto_layout_collapsed(
    schema: &Schema,
    collapsed: &HashSet<String>,
    current: &HashMap<String, (f32, f32)>,
) -> HashMap<String, (f32, f32)> {
    let col_counts: Vec<usize> = schema.tables.iter().map(|t| t.columns.len()).collect();
    let idx = |n: &str| {
        schema
            .tables
            .iter()
            .position(|t| t.qualified_name() == n)
            .or_else(|| {
                (!n.contains('.'))
                    .then(|| schema.tables.iter().position(|t| t.name == n))
                    .flatten()
            })
    };
    let edges: Vec<_> = schema
        .refs
        .iter()
        .filter_map(|r| {
            let from = r.from.qualified_table();
            let to = r.to.qualified_table();
            Some((idx(&from)?, idx(&to)?))
        })
        .collect();
    let clusters = (!schema.groups.is_empty()).then(|| {
        let mut c: Vec<Vec<usize>> = schema
            .groups
            .iter()
            .map(|g| g.tables.iter().filter_map(|t| idx(t)).collect())
            .collect();
        c.push(
            (0..schema.tables.len())
                .filter(|&i| {
                    schema
                        .group_of(&schema.tables[i].qualified_name())
                        .is_none()
                })
                .collect(),
        );
        c
    });
    let pos = match &clusters {
        Some(clusters) if !collapsed.is_empty() => {
            // um flag por grupo, na ordem; o último cluster (tabelas soltas) nunca recolhe
            let flags: Vec<bool> = schema
                .groups
                .iter()
                .map(|g| collapsed.contains(&g.name))
                .chain(std::iter::once(false))
                .collect();
            let now: Vec<layout::Pos> = schema
                .tables
                .iter()
                .map(|t| {
                    let (x, y) = current
                        .get(&t.qualified_name())
                        .copied()
                        .unwrap_or(crate::constants::DEFAULT_CARD_POS);
                    layout::Pos { x, y }
                })
                .collect();
            layout::compute_diagram_positions_collapsed(
                &col_counts,
                &edges,
                clusters,
                &layout::CollapsedClusters {
                    collapsed: &flags,
                    current: &now,
                },
            )
        }
        _ => layout::compute_diagram_positions(&col_counts, &edges, clusters.as_deref()),
    };
    let mut map: HashMap<String, (f32, f32)> = schema
        .tables
        .iter()
        .zip(pos)
        .map(|(t, p)| (t.qualified_name(), (p.x, p.y)))
        .collect();
    // enums: uma fileira abaixo da tabela mais baixa (altura pareada pela chave, não pela
    // ordem de iteração do HashMap), sem encostar em nenhum cartão
    let table_rects: Vec<layout::Rect> = schema
        .tables
        .iter()
        .filter_map(|t| {
            let &(x, y) = map.get(&t.qualified_name())?;
            Some(layout::Rect {
                x,
                y,
                w: CARD_W,
                h: card_h(t.columns.len()),
            })
        })
        .collect();
    let max_y = table_rects
        .iter()
        .map(|r| r.y + r.h)
        .fold(0.0_f32, f32::max);
    let enum_y = if schema.tables.is_empty() {
        0.0
    } else {
        max_y + 64.0
    };
    let enum_rects: Vec<layout::Rect> = schema
        .enums
        .iter()
        .enumerate()
        .map(|(i, en)| layout::Rect {
            x: i as f32 * (ENUM_W + 32.0),
            y: enum_y,
            w: ENUM_W,
            h: enum_h(en),
        })
        .collect();
    let placed = layout::place_without_overlap(&table_rects, &enum_rects, PLACE_GAP);
    for (en, p) in schema.enums.iter().zip(placed) {
        map.insert(enum_key(en), (p.x, p.y));
    }
    map
}

/// Largura do cartão de enum em pixels de mundo.
pub(super) const ENUM_W: f32 = 220.0;
/// Folga mínima entre cartões reposicionados para evitar sobreposição.
pub(super) const PLACE_GAP: f32 = 40.0;

/// Chave de posição de um enum (`enum:<schema.nome>`), igual à do sidecar da Web.
pub(super) fn enum_key(en: &schema::EnumDef) -> String {
    format!("enum:{}", en.qualified_name())
}

/// Linha de valor do cartão de enum (v4).
pub(super) const ENUM_ROW_H: f32 = 26.0;

/// Altura do cartão de enum: cabeçalho + até 6 valores (+ linha "+N a mais") + 6px em cima/embaixo.
pub(super) fn enum_h(en: &schema::EnumDef) -> f32 {
    // enum sem valores mostra a linha crate::i18n::t("(sem valores)")
    let rows = en.values.len().clamp(1, 6) + usize::from(en.values.len() > 6);
    HEADER_H + rows as f32 * ENUM_ROW_H + 12.
}

/// Cor padrão de um grupo sem `color`: paleta fixa pela posição do grupo.
pub fn group_color(schema: &Schema, group: &str) -> Hsla {
    let i = schema
        .groups
        .iter()
        .position(|g| g.name == group)
        .unwrap_or(0);
    hex(TABLE_COLORS[i % TABLE_COLORS.len()].1).unwrap_or_default()
}
