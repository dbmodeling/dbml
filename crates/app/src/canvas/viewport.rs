//! Câmera (zoom/pan/fit), coordenadas mundo↔tela, posicionamento de novos nós e animações.

use crate::motion::{self, Tween};
use gpui_kit::*;
use layout::{CARD_W, card_h};
use std::collections::HashMap;
use std::time::Instant;

use super::diff_mode::DiffSession;
use super::layout_routing::{ENUM_W, enum_h, enum_key};
use super::{Diagram, Drag, MAX_ZOOM, MIN_ZOOM, Tool};

/// Distância (mundo) acima do centro da vista em que a tabela nova é ancorada.
const NEW_CARD_ANCHOR_Y: f32 = 60.;

impl Diagram {
    pub fn zoom_by(&mut self, factor: f32) {
        let (zoom, pan_x, pan_y) = self.viewport();
        let c = (
            f32::from(self.size.width) / 2.,
            f32::from(self.size.height) / 2.,
        );
        let z = (zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let k = z / zoom;
        self.animate_viewport([c.0 - (c.0 - pan_x) * k, c.1 - (c.1 - pan_y) * k, z]);
    }

    pub fn reset_zoom(&mut self) {
        self.zoom_by(1. / self.viewport().0);
    }

    pub fn fit(&mut self) {
        self.advance_motion(Instant::now(), motion::disabled());
        let from = [self.pan.0, self.pan.1, self.zoom];
        self.do_fit();
        let to = [self.pan.0, self.pan.1, self.zoom];
        self.pan = (from[0], from[1]);
        self.zoom = from[2];
        self.viewport_motion = None;
        self.animate_viewport(to);
    }

    /// Retângulos de mundo de todos os cartões desenhados: tabelas e enums do esquema (em `pos`)
    /// e, no modo Comparar, os fantasmas (removidos desde a base).
    pub(super) fn content_rects(&self, pos: &HashMap<String, (f32, f32)>) -> Vec<layout::Rect> {
        let rows = |t: &schema::Table| {
            self.diff.as_ref().map_or(t.columns.len(), |s| {
                crate::diff_view::diff_row_count(t, &s.view)
            })
        };
        // grupos recolhidos: o bloco no lugar das tabelas que esconde
        let graph = (!self.shown_collapsed().is_empty()).then(|| self.visible_at(pos));
        let hidden = |name: &str| {
            graph
                .as_ref()
                .is_some_and(|g| matches!(g.node_of_table(name), layout::NodeId::GroupBlock(_)))
        };
        let blocks = graph
            .as_ref()
            .map(super::group_collapse::block_rects_of)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, r)| r);
        let tables = self.drawn_schema().tables.iter().filter_map(|t| {
            let name = t.qualified_name();
            if hidden(&name) {
                return None;
            }
            let &(x, y) = pos.get(&name)?;
            Some(layout::Rect {
                x,
                y,
                w: CARD_W,
                h: card_h(rows(t)),
            })
        });
        let enums = self.schema.enums.iter().filter_map(|en| {
            let &(x, y) = pos.get(&enum_key(en))?;
            Some(layout::Rect {
                x,
                y,
                w: ENUM_W,
                h: enum_h(en),
            })
        });
        let ghosts = self
            .diff
            .as_ref()
            .map(DiffSession::ghost_rects)
            .unwrap_or_default();
        tables.chain(blocks).chain(enums).chain(ghosts).collect()
    }

    pub(super) fn do_fit(&mut self) {
        let (w, h) = (f32::from(self.size.width), f32::from(self.size.height));
        if w < 1. || h < 1. {
            return;
        }
        let Some((x0, y0, x1, y1)) =
            crate::canvas_geom::world_bounds(self.content_rects(self.positions()))
        else {
            return;
        };
        let pad = 48.;
        // a ilha de ferramentas fica à esquerda (12 + 40 × escala base 1,3) e o grupo desenha 24 além
        let pad_x = 12. + 40. * crate::glass::UI_BASE + 24. + 12.;
        let z = ((w - 2. * pad_x) / (x1 - x0))
            .min((h - 2. * pad) / (y1 - y0))
            .clamp(MIN_ZOOM, 1.0);
        self.zoom = z;
        // centraliza; se não couber, alinha ao início para mostrar as primeiras tabelas inteiras
        let fit_x = (w - (x1 - x0) * z) / 2.;
        let fit_y = (h - (y1 - y0) * z) / 2.;
        self.pan = (fit_x.max(pad_x) - x0 * z, fit_y.max(pad) - y0 * z);
        self.needs_fit = false;
    }

    pub(super) fn to_world(&self, p: Point<Pixels>) -> (f32, f32) {
        let (lx, ly) = self.to_local(p);
        ((lx - self.pan.0) / self.zoom, (ly - self.pan.1) / self.zoom)
    }

    /// Posiciona uma tabela recém-criada perto do centro da vista, numa área livre fora dos outros
    /// cartões e da Legenda e do Minimapa (#230/#251), e a seleciona.
    pub fn place_new(&mut self, name: &str) {
        let (w, h) = (f32::from(self.size.width), f32::from(self.size.height));
        let desired = layout::Pos {
            x: (w / 2. - self.pan.0) / self.zoom - CARD_W / 2.,
            y: (h / 2. - self.pan.1) / self.zoom - NEW_CARD_ANCHOR_Y,
        };
        let rows = self.schema.table(name).map_or(0, |t| t.columns.len());
        let size = layout::Size {
            w: CARD_W,
            h: card_h(rows.max(1)),
        };
        // a própria tabela (já posicionada pelo `set_schema`) não é obstáculo
        let mut others = self.positions().clone();
        others.remove(name);
        let obstacles = self.content_rects(&others);
        let overlays = crate::canvas_geom::overlay_screen_rects(
            (w, h),
            self.legend_open,
            self.minimap_visible(),
        );
        let at = crate::canvas_geom::new_card_spot(
            (w, h),
            self.pan,
            self.zoom,
            desired,
            size,
            &obstacles,
            &overlays,
        );
        self.place_new_at(name, (at.x, at.y));
    }

    /// Posiciona uma tabela recém-criada em uma coordenada explícita de mundo e a seleciona.
    pub fn place_new_at(&mut self, name: &str, at: (f32, f32)) {
        self.pos.insert(name.to_string(), at);
        self.selected = Some(name.to_string());
        self.selected_enum = None;
        self.selected_ref = None;
        self.multi.clear();
        self.top = Some(name.to_string());
    }

    /// Calcula o ponto médio entre duas tabelas no canvas (ou `None` se alguma não tiver posição).
    #[must_use]
    pub fn midpoint_between(&self, left: &str, right: &str) -> Option<(f32, f32)> {
        let lp = self.pos.get(left)?;
        let rp = self.pos.get(right)?;
        Some((
            f32::midpoint(lp.0, rp.0).round(),
            f32::midpoint(lp.1, rp.1).round(),
        ))
    }

    /// Posiciona um enum recém-criado no centro da vista e o seleciona.
    pub fn place_new_enum(&mut self, name: &str) {
        let (w, h) = (f32::from(self.size.width), f32::from(self.size.height));
        let at = (
            (w / 2. - self.pan.0) / self.zoom - ENUM_W / 2.,
            (h / 2. - self.pan.1) / self.zoom - 50.,
        );
        self.pos.insert(format!("enum:{name}"), at);
        self.selected = None;
        self.multi.clear();
        self.selected_ref = None;
        self.selected_enum = Some(name.to_string());
    }

    /// Mantém posição e seleção quando um enum é renomeado.
    pub fn rename_enum(&mut self, old: &str, new: &str) {
        let old_key = format!("enum:{old}");
        if let Some(p) = self.pos.remove(&old_key) {
            self.pos.insert(format!("enum:{new}"), p);
        }
        if self.selected_enum.as_deref() == Some(old) {
            self.selected_enum = Some(new.to_string());
        }
    }

    /// Mantém posição, seleção e nível de detalhe quando a tabela é renomeada. `at` é a posição
    /// de antes da edição: ao trocar o esquema, o nome antigo já perdeu a dele.
    pub fn rename(&mut self, old: &str, new: &str, at: Option<(f32, f32)>) {
        let Some(new) = self.schema.table(new).map(schema::Table::qualified_name) else {
            return;
        };
        let new = new.as_str();
        if let Some(p) = self.pos.remove(old).or(at) {
            self.pos.insert(new.to_string(), p);
        }
        if self.detail.rename_table(old, new) {
            self.refresh_detail_view();
        }
        for s in self.selected.iter_mut().chain(self.multi.iter_mut()) {
            if s == old {
                *s = new.to_string();
            }
        }
    }

    pub(super) fn to_local(&self, p: Point<Pixels>) -> (f32, f32) {
        (
            f32::from(p.x - self.origin.x),
            f32::from(p.y - self.origin.y),
        )
    }

    pub(super) fn zoom_at(&mut self, cursor: (f32, f32), factor: f32) {
        self.viewport_motion = None;
        let z = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let k = z / self.zoom;
        self.pan = (
            cursor.0 - (cursor.0 - self.pan.0) * k,
            cursor.1 - (cursor.1 - self.pan.1) * k,
        );
        self.zoom = z;
    }

    pub(super) fn animate_viewport(&mut self, to: [f32; 3]) {
        self.advance_motion(Instant::now(), motion::disabled());
        let from = [self.pan.0, self.pan.1, self.zoom];
        if motion::disabled()
            || from
                .iter()
                .zip(to)
                .all(|(a, b)| (*a - b).abs() < f32::EPSILON)
        {
            self.pan = (to[0], to[1]);
            self.zoom = to[2];
            self.viewport_motion = None;
        } else {
            self.viewport_motion = Some(Tween::new(from, to, motion::SLOW));
        }
    }

    pub(super) fn advance_motion(&mut self, now: Instant, reduced: bool) -> bool {
        if let Some(tween) = &self.viewport_motion {
            let [x, y, z] = if reduced { tween.to } else { tween.sample(now) };
            self.pan = (x, y);
            self.zoom = z;
            if reduced || tween.finished(now) {
                self.viewport_motion = None;
            }
        }
        if let Some(layout) = &self.layout_motion {
            let t = if reduced {
                1.
            } else {
                layout.progress.sample(now)[0]
            };
            for (name, &(x, y)) in &layout.to {
                let &(sx, sy) = layout.from.get(name).unwrap_or(&(x, y));
                self.pos
                    .insert(name.clone(), (sx + (x - sx) * t, sy + (y - sy) * t));
            }
            if (reduced || layout.progress.finished(now))
                && let Some(finished) = self.layout_motion.take()
            {
                self.pos = finished.to;
            }
        }
        self.appearing.retain(|_, t| !reduced && !t.finished(now));
        self.viewport_motion.is_some() || self.layout_motion.is_some() || !self.appearing.is_empty()
    }

    /// Manipulação direta cancela o percurso e continua da posição visível.
    pub(super) fn interrupt_motion(&mut self) {
        self.viewport_motion = None;
        self.layout_motion = None;
    }

    /// Frase curta para a barra de status: o que o usuário pode fazer agora.
    pub fn hint(&self) -> String {
        if let Some(db) = self.diff_database() {
            return crate::i18n::t(
                "Comparando com {} · N / Shift+N navega · B traz o item para o modelo · Esc sai",
            )
            .replace("{}", &db.label);
        }
        if self.diff.is_some() {
            return crate::i18n::t(
                "Comparar com HEAD (somente leitura) · clique em um item do resumo · N / Shift+N navega · Esc sai",
            )
            .into();
        }
        // relação sobre um bloco: não dá para soltar; orienta a expandir o grupo
        if let Some(Drag::Link { now, .. }) = &self.drag
            && let Some(group) = self.block_at(*now)
        {
            return crate::i18n::t(crate::constants::GROUP_LINK_DROP_HINT).replace("{}", &group);
        }
        match (&self.drag, self.tool) {
            (Some(Drag::Cards { .. }), _) => match self.multi.len() {
                0 => crate::i18n::t("Movendo {}").replacen("{}", &self.selected.clone().unwrap_or_default(), 1),
                n => crate::i18n::t("Movendo {} tabelas").replace("{}", &(n + 1).to_string()),
            },
            (Some(Drag::Link { from, .. }), _) => {
                crate::i18n::t("Relação de {}.{}: solte na coluna de destino").replacen("{}", &from.0, 1).replacen("{}", &from.1, 1)
            }
            (Some(Drag::Marquee { .. }), _) => crate::i18n::t("Selecionando: solte para selecionar as tabelas tocadas").into(),
            (Some(Drag::Pan { .. }), _) => crate::i18n::t("Movendo a vista").into(),
            (Some(Drag::Group { name, .. }), _) => crate::i18n::t("Movendo grupo {}").replace("{}", name),
            (Some(Drag::Enum { name, .. }), _) => crate::i18n::t("Movendo enum {}").replace("{}", name),
            (Some(Drag::Edge { .. }), _) => crate::i18n::t("Curvando a relação: solte para gravar").into(),
            (Some(Drag::Minimap { .. }), _) => crate::i18n::t("Navegando pelo minimapa").into(),
            (None, Tool::Hand) => crate::i18n::t("Mão: arraste para mover a vista · V volta a Selecionar").into(),
            (None, Tool::Select) if self.selection().is_empty() && !self.selected_blocks.is_empty() => {
                crate::i18n::t(crate::constants::GROUP_BLOCK_HINT).replace("{}", &self.selected_blocks.join(", "))
            }
            (None, Tool::Select) if !self.multi.is_empty() => {
                crate::i18n::t("{} tabelas selecionadas · Ctrl+G agrupa").replace("{}", &(self.multi.len() + 1).to_string())
            }
            (None, Tool::Select) if self.selected_ref.is_some() => {
                crate::i18n::t("Relação selecionada · arraste a alça ou use as setas para curvar · Delete remove a linha e a coluna FK · Esc limpa a seleção")
                    .into()
            }
            (None, Tool::Select) if self.selected.is_some() => {
                crate::i18n::t("Arraste ou use as setas para mover a tabela · Esc limpa a seleção").into()
            }
            (None, Tool::Select) => {
                crate::i18n::t("Clique em uma tabela para ver detalhes · arraste o fundo para mover a vista · role para dar zoom").into()
            }
        }
    }
}
