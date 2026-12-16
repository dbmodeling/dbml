//! Grupos recolhidos no SVG (#196): blocos no lugar das tabelas e ligações agrupadas com contador.
//!
//! O desenho segue `layout::visible_graph`, a mesma fonte de geometria da tela. Sem grupos
//! recolhidos nada daqui é emitido e o SVG fica idêntico ao de antes do recurso (D10).

use std::collections::HashMap;
use std::fmt::Write as _;

use layout::{HEADER_H, LinkKind, NodeId, Rect, RefId, TABLE_COLORS, VisibleNode, card_h};
use schema::{RefKind, Schema};

use super::theme::{FONT, LAYERS, MONO, esc, hex, icon};
use super::{Bounds, Scene};

/// Raio dos cantos do bloco.
const BLOCK_RADIUS: f32 = 16.0;
/// Opacidade do tom do grupo sobre o fundo do cartão do bloco (tema escuro, claro).
const BLOCK_TINT: (f32, f32) = (0.10, 0.08);
/// Opacidade da borda do bloco.
const BLOCK_BORDER_OPACITY: f32 = 0.55;
/// Posição do ícone de camadas dentro do bloco.
const BLOCK_ICON_POS: (f32, f32) = (16.0, 15.0);
/// Lado do ícone de camadas do bloco.
const BLOCK_ICON_SIZE: f32 = 16.0;
/// Margem esquerda do nome do grupo (depois do ícone).
const BLOCK_TITLE_X: f32 = 40.0;
/// Margem direita livre ao lado do nome do grupo.
const BLOCK_TITLE_PAD_RIGHT: f32 = 16.0;
/// Linha de base do nome do grupo, a partir do topo do bloco.
const BLOCK_TITLE_BASELINE: f32 = 28.0;
/// Altura da faixa de texto do nome (recorte do nome comprido).
const BLOCK_TITLE_BOX_H: f32 = 20.0;
/// Topo da faixa de texto do nome, a partir do topo do bloco.
const BLOCK_TITLE_BOX_Y: f32 = 12.0;
/// Corpo do nome do grupo.
const BLOCK_TITLE_SIZE: f32 = 13.0;
/// Margem esquerda do contador de tabelas.
const BLOCK_COUNT_X: f32 = 16.0;
/// Linha de base do contador de tabelas, a partir da base do bloco.
const BLOCK_COUNT_BASELINE_FROM_BOTTOM: f32 = 20.0;
/// Corpo do contador de tabelas.
const BLOCK_COUNT_SIZE: f32 = 11.0;
/// Rótulo do contador no singular (`{n}` vira o número).
const TABLES_LABEL_ONE: &str = "{n} tabela";
/// Rótulo do contador no plural.
const TABLES_LABEL_MANY: &str = "{n} tabelas";
/// Placeholder do número nos rótulos.
const COUNT_PLACEHOLDER: &str = "{n}";

/// Espessura do traço de uma ligação agrupada.
const LINK_STROKE_WIDTH: f32 = 1.4;
/// Raio dos pontos de ponta da ligação.
const LINK_DOT_RADIUS: f32 = 3.0;
/// Raio do anel de destino na ligação de uma única relação (igual a `render_edge`).
const LINK_END_RING_RADIUS: f32 = 3.5;
/// Espessura da borda do anel de destino na ligação de uma única relação.
const LINK_END_RING_STROKE: f32 = 1.5;
/// Deslocamento horizontal do rótulo de cardinalidade a partir da extremidade.
const CARDINALITY_OFFSET_X: f32 = 11.0;
/// Deslocamento vertical do rótulo de cardinalidade acima da extremidade.
const CARDINALITY_OFFSET_Y: f32 = 6.0;
/// Corpo do rótulo de cardinalidade na ligação de uma única relação.
const CARDINALITY_FONT_SIZE: f32 = 10.0;
/// Menor número de relações para a ligação mostrar contador.
const LINK_COUNTER_MIN: usize = 2;
/// Largura fixa do contador somada à largura dos dígitos.
const COUNTER_PAD_W: f32 = 12.0;
/// Largura estimada de um dígito do contador (fonte mono de 10,5 px).
const COUNTER_DIGIT_W: f32 = 6.3;
/// Altura do contador da ligação.
const COUNTER_H: f32 = 16.0;
/// Corpo do número do contador da ligação.
const COUNTER_FONT_SIZE: f32 = 10.5;
/// Ajuste vertical da linha de base do número dentro do contador.
const COUNTER_BASELINE: f32 = 3.8;
/// Largura da borda do contador da ligação.
const COUNTER_STROKE_WIDTH: f32 = 1.0;

/// Texto do contador de tabelas de um bloco ("1 tabela", "N tabelas").
fn tables_label(count: usize) -> String {
    let template = if count == 1 {
        TABLES_LABEL_ONE
    } else {
        TABLES_LABEL_MANY
    };
    template.replace(COUNT_PLACEHOLDER, &count.to_string())
}

/// Cor do bloco: a do grupo quando válida, senão a da paleta pela posição do grupo.
fn block_color(schema: &Schema, group: &str, color: Option<&str>) -> String {
    color.and_then(hex).unwrap_or_else(|| {
        let index = schema
            .groups
            .iter()
            .position(|g| g.name == group)
            .unwrap_or(0);
        TABLE_COLORS[index % TABLE_COLORS.len()].to_owned()
    })
}

impl<S: std::hash::BuildHasher> Scene<'_, S> {
    /// Retângulos dos nós visíveis, por identificador.
    fn node_rects(&self) -> HashMap<NodeId, Rect> {
        self.graph
            .nodes
            .iter()
            .map(|node| (node.id(), node.rect()))
            .collect()
    }

    /// Retângulos dos blocos: obstáculos para as rotas das relações entre tabelas.
    pub(super) fn block_rects(&self) -> Vec<Rect> {
        self.graph
            .nodes
            .iter()
            .filter(|node| matches!(node, VisibleNode::GroupBlock { .. }))
            .map(VisibleNode::rect)
            .collect()
    }

    /// Blocos dos grupos recolhidos, no lugar das tabelas escondidas.
    pub(super) fn render_blocks(&self, o: &mut String, bounds: &mut Bounds) {
        let theme = self.theme;
        let tint = if theme.dark {
            BLOCK_TINT.0
        } else {
            BLOCK_TINT.1
        };
        for node in &self.graph.nodes {
            let VisibleNode::GroupBlock {
                group,
                rect,
                color,
                table_count,
            } = node
            else {
                continue;
            };
            bounds.grow(rect.x, rect.y, rect.w, rect.h);
            let color = block_color(self.schema, group, color.as_deref());
            let _ = writeln!(
                o,
                "  <g transform=\"translate({} {})\">\n    <rect width=\"{w}\" height=\"{h}\" rx=\"{BLOCK_RADIUS}\" fill=\"{}\" stroke=\"{color}\" stroke-opacity=\"{BLOCK_BORDER_OPACITY}\" filter=\"url(#card-shadow)\"/><rect width=\"{w}\" height=\"{h}\" rx=\"{BLOCK_RADIUS}\" fill=\"{color}\" fill-opacity=\"{tint}\"/>",
                rect.x,
                rect.y,
                theme.card,
                w = rect.w,
                h = rect.h,
            );
            icon(
                o,
                LAYERS,
                &color,
                BLOCK_ICON_POS.0,
                BLOCK_ICON_POS.1,
                BLOCK_ICON_SIZE,
            );
            let title_w = (rect.w - BLOCK_TITLE_X - BLOCK_TITLE_PAD_RIGHT).max(1.0);
            let _ = writeln!(
                o,
                "    <svg x=\"{BLOCK_TITLE_X}\" y=\"{BLOCK_TITLE_BOX_Y}\" width=\"{title_w}\" height=\"{BLOCK_TITLE_BOX_H}\" overflow=\"hidden\"><text y=\"{}\" font-family=\"{FONT}\" font-size=\"{BLOCK_TITLE_SIZE}\" font-weight=\"600\" fill=\"{}\">{}</text></svg>\n    <text x=\"{BLOCK_COUNT_X}\" y=\"{}\" font-family=\"{MONO}\" font-size=\"{BLOCK_COUNT_SIZE}\" fill=\"{}\">{}</text>\n  </g>",
                BLOCK_TITLE_BASELINE - BLOCK_TITLE_BOX_Y,
                theme.text,
                esc(group),
                rect.h - BLOCK_COUNT_BASELINE_FROM_BOTTOM,
                theme.text_muted,
                tables_label(*table_count),
            );
        }
    }

    /// Relações que tocam um bloco, agrupadas por par de nós, com contador quando passam de uma.
    pub(super) fn render_grouped_links(&self, o: &mut String, bounds: &mut Bounds) {
        let rects = self.node_rects();
        let theme = self.theme;
        for link in self.graph.links.iter().filter(|link| {
            link.kind == LinkKind::Relation
                && (matches!(link.from, NodeId::GroupBlock(_))
                    || matches!(link.to, NodeId::GroupBlock(_)))
        }) {
            let (Some(&from), Some(&to)) = (rects.get(&link.from), rects.get(&link.to)) else {
                continue;
            };
            let anchor = |id: &NodeId, rect: Rect| match id {
                NodeId::Table(_) => rect.y + HEADER_H * 0.5,
                NodeId::GroupBlock(_) => rect.y + rect.h * 0.5,
            };
            let (ay, by) = (anchor(&link.from, from), anchor(&link.to, to));
            let obstacles: Vec<Rect> = rects
                .iter()
                .filter(|(id, _)| **id != link.from && **id != link.to)
                .map(|(_, rect)| *rect)
                .collect();
            let segments = crate::relation_segments(from.x, ay, to.x, by, &obstacles);
            for point in segments.iter().flatten() {
                bounds.grow(point.x, point.y, 0.0, 0.0);
            }
            let path = crate::segments_svg_path(&segments);
            let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
                continue;
            };
            let (start, end) = (first[0], last[3]);
            let stroke = &theme.relation;
            if link.count() >= LINK_COUNTER_MIN {
                let _ = writeln!(
                    o,
                    "  <path d=\"{path}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{LINK_STROKE_WIDTH}\"/><circle cx=\"{}\" cy=\"{}\" r=\"{LINK_DOT_RADIUS}\" fill=\"{stroke}\"/><circle cx=\"{}\" cy=\"{}\" r=\"{LINK_DOT_RADIUS}\" fill=\"{stroke}\"/>",
                    start.x, start.y, end.x, end.y,
                );
                let m = &segments[segments.len() / 2];
                let (mx, my) = (
                    (m[0].x + 3.0 * m[1].x + 3.0 * m[2].x + m[3].x) / 8.0,
                    (m[0].y + 3.0 * m[1].y + 3.0 * m[2].y + m[3].y) / 8.0,
                );
                let label = link.count().to_string();
                let w = COUNTER_PAD_W + label.len() as f32 * COUNTER_DIGIT_W;
                let _ = writeln!(
                    o,
                    "  <rect x=\"{}\" y=\"{}\" width=\"{w}\" height=\"{COUNTER_H}\" rx=\"{}\" fill=\"{}\" stroke=\"{stroke}\" stroke-width=\"{COUNTER_STROKE_WIDTH}\"/><text x=\"{mx}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{MONO}\" font-size=\"{COUNTER_FONT_SIZE}\" font-weight=\"500\" fill=\"{}\">{label}</text>",
                    mx - w / 2.0,
                    my - COUNTER_H / 2.0,
                    COUNTER_H / 2.0,
                    theme.card,
                    my + COUNTER_BASELINE,
                    theme.text_muted,
                );
            } else if let [RefId::Relation(idx)] = link.refs.as_slice()
                && let Some(r) = self.schema.refs.get(*idx)
            {
                let (from_label, to_label) = match r.kind {
                    RefKind::ManyToOne => ("N", "1"),
                    RefKind::OneToMany => ("1", "N"),
                    RefKind::OneToOne => ("1", "1"),
                    RefKind::ManyToMany => ("N", "N"),
                };
                let lx = start.x + (first[1].x - start.x).signum() * CARDINALITY_OFFSET_X;
                let rx = end.x + (last[2].x - end.x).signum() * CARDINALITY_OFFSET_X;
                let _ = writeln!(
                    o,
                    "  <path d=\"{path}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{LINK_STROKE_WIDTH}\"/><circle cx=\"{}\" cy=\"{}\" r=\"{LINK_DOT_RADIUS}\" fill=\"{stroke}\"/><circle cx=\"{}\" cy=\"{}\" r=\"{LINK_END_RING_RADIUS}\" fill=\"{}\" stroke=\"{stroke}\" stroke-width=\"{LINK_END_RING_STROKE}\"/><text x=\"{lx}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{MONO}\" font-size=\"{CARDINALITY_FONT_SIZE}\" font-weight=\"500\" fill=\"{}\">{from_label}</text><text x=\"{rx}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{MONO}\" font-size=\"{CARDINALITY_FONT_SIZE}\" font-weight=\"500\" fill=\"{}\">{to_label}</text>",
                    start.x,
                    start.y,
                    end.x,
                    end.y,
                    theme.card,
                    start.y - CARDINALITY_OFFSET_Y,
                    theme.text_faint,
                    end.y - CARDINALITY_OFFSET_Y,
                    theme.text_faint,
                );
            } else {
                let _ = writeln!(
                    o,
                    "  <path d=\"{path}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{LINK_STROKE_WIDTH}\"/><circle cx=\"{}\" cy=\"{}\" r=\"{LINK_DOT_RADIUS}\" fill=\"{stroke}\"/><circle cx=\"{}\" cy=\"{}\" r=\"{LINK_DOT_RADIUS}\" fill=\"{stroke}\"/>",
                    start.x, start.y, end.x, end.y,
                );
            }
        }
    }
}

/// Retângulo de cada tabela posicionada (qualificado → retângulo), base de `visible_graph`.
pub(super) fn table_rects<S: std::hash::BuildHasher>(
    schema: &Schema,
    positions: &HashMap<String, (f32, f32), S>,
) -> HashMap<String, Rect> {
    schema
        .tables
        .iter()
        .filter_map(|t| {
            let name = t.qualified_name();
            let &(x, y) = positions.get(&name)?;
            Some((
                name,
                Rect {
                    x,
                    y,
                    w: layout::CARD_W,
                    h: card_h(t.columns.len()),
                },
            ))
        })
        .collect()
}
