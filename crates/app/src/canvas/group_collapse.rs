//! Grupos recolhidos (#196): estado em vigor no desenho, nós visíveis (`layout::visible_graph`),
//! acerto do mouse no bloco, seleção do bloco e as ações de recolher/expandir. O desenho do bloco
//! e das ligações agrupadas fica em `group_blocks.rs`.
//!
//! Toda mudança feita pelo usuário passa por [`Diagram::edit_collapsed`], que guarda o estado de
//! antes; o shell lê esse passo com [`Diagram::take_collapse_change`] (desfazer, sidecar e sala).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use layout::{NodeId, Pos, Rect, VisibleGraph, VisibleNode};
use schema::Schema;

use super::Diagram;

impl Diagram {
    // ---- estado em vigor ----

    /// Grupos recolhidos que valem no desenho. O modo Comparar mostra tudo expandido sem mexer no
    /// estado salvo (D9).
    pub fn shown_collapsed(&self) -> HashSet<String> {
        if self.diff.is_some() || self.collapsed_groups.is_empty() {
            return HashSet::new();
        }
        self.collapsed_groups().into_iter().collect()
    }

    /// Nós (tabelas e blocos) e ligações visíveis, do cache enquanto posições, tamanhos, esquema e
    /// recolhimento não mudam.
    pub(super) fn visible(&self) -> Rc<VisibleGraph> {
        let key = self.route_fingerprint();
        if let Some((cached, graph)) = &*self.graph_cache.borrow()
            && *cached == key
        {
            return graph.clone();
        }
        let rects: HashMap<String, Rect> = self.table_rects().into_iter().collect();
        let graph = Rc::new(layout::visible_graph(
            self.drawn_schema(),
            &rects,
            &self.shown_collapsed(),
        ));
        *self.graph_cache.borrow_mut() = Some((key, graph.clone()));
        graph
    }

    /// Nós visíveis calculados sobre outras posições (alvo da animação de auto-layout), sem cache.
    pub(super) fn visible_at(&self, pos: &HashMap<String, (f32, f32)>) -> VisibleGraph {
        let rects: HashMap<String, Rect> = self
            .drawn_schema()
            .tables
            .iter()
            .filter_map(|t| {
                let name = t.qualified_name();
                let &(x, y) = pos.get(&name)?;
                let h = layout::card_h(t.columns.len());
                Some((
                    name,
                    Rect {
                        x,
                        y,
                        w: layout::CARD_W,
                        h,
                    },
                ))
            })
            .collect();
        layout::visible_graph(self.drawn_schema(), &rects, &self.shown_collapsed())
    }

    /// Grupo recolhido que esconde `table` (nome qualificado), se houver.
    pub(super) fn hidden_group(&self, table: &str) -> Option<String> {
        if self.shown_collapsed().is_empty() {
            return None;
        }
        match self.visible().node_of_table(table) {
            NodeId::GroupBlock(group) => Some(group),
            NodeId::Table(_) => None,
        }
    }

    /// `true` se `table` (nome qualificado) está escondida em um bloco.
    pub(super) fn is_hidden(&self, table: &str) -> bool {
        self.hidden_group(table).is_some()
    }

    /// Blocos visíveis: (grupo, retângulo de mundo), na ordem dos grupos.
    pub(super) fn block_rects(&self) -> Vec<(String, Rect)> {
        if self.shown_collapsed().is_empty() {
            return Vec::new();
        }
        block_rects_of(&self.visible())
    }

    /// Retângulo do bloco de `group`, se ele estiver recolhido e visível.
    pub(super) fn block_rect(&self, group: &str) -> Option<Rect> {
        self.block_rects()
            .into_iter()
            .find_map(|(g, r)| (g == group).then_some(r))
    }

    /// Bloco sob o ponto (mundo). Os blocos são desenhados por cima das tabelas.
    pub(super) fn block_at(&self, p: (f32, f32)) -> Option<String> {
        self.block_rects()
            .into_iter()
            .rev()
            .find_map(|(g, r)| contains(r, p).then_some(g))
    }

    /// Retângulos dos nós visíveis (tabelas e blocos): obstáculos das rotas.
    pub(super) fn visible_rects(&self) -> Vec<(NodeId, Rect)> {
        if self.shown_collapsed().is_empty() {
            return self
                .table_rects()
                .into_iter()
                .map(|(name, r)| (NodeId::Table(name), r))
                .collect();
        }
        self.visible()
            .nodes
            .iter()
            .map(|n| (n.id(), n.rect()))
            .collect()
    }

    #[cfg(test)]
    pub fn selected_blocks(&self) -> &[String] {
        &self.selected_blocks
    }

    // ---- passo para o shell ----

    /// Recolhidos de antes da última mudança do usuário, se o conjunto mudou desde então. Lido uma
    /// vez só: o shell grava um passo de desfazer, o sidecar e publica na sala.
    pub fn take_collapse_change(&mut self) -> Option<BTreeSet<String>> {
        let before = self.collapse_before.take()?;
        (before != self.collapsed_groups).then_some(before)
    }

    /// Guarda o estado de antes (o mais antigo, se várias mudanças chegarem antes do shell ler).
    pub(super) fn record_collapse(&mut self, before: BTreeSet<String>) {
        if self.collapse_before.is_none() {
            self.collapse_before = Some(before);
        }
    }

    /// Aplica `edit` ao conjunto de recolhidos como uma mudança do usuário. Recusa no modo
    /// Comparar e para o Viewer da sala. Recolher ou expandir nunca move tabela (D8).
    fn edit_collapsed(&mut self, edit: impl FnOnce(&mut Self)) -> bool {
        if self.diff.is_some() || self.layout_locked() {
            return false;
        }
        let before = self.collapsed_groups.clone();
        edit(self);
        if self.collapsed_groups == before {
            return false;
        }
        self.record_collapse(before);
        self.sync_selection_with_blocks();
        true
    }

    /// Mantém a seleção coerente com os blocos: tabela escondida dá lugar ao bloco, bloco expandido
    /// sai da seleção e relação ou coluna destacada de tabela escondida é limpa.
    pub(super) fn sync_selection_with_blocks(&mut self) {
        let shown = self.shown_collapsed();
        self.selected_blocks.retain(|g| shown.contains(g));
        if shown.is_empty() {
            return;
        }
        let graph = self.visible();
        let hidden = |name: &str| match graph.node_of_table(name) {
            NodeId::GroupBlock(group) => Some(group),
            NodeId::Table(_) => None,
        };
        let names: Vec<String> = self.selected.iter().chain(&self.multi).cloned().collect();
        let mut kept = Vec::new();
        for name in names {
            match hidden(&name) {
                Some(group) if !self.selected_blocks.contains(&group) => {
                    self.selected_blocks.push(group);
                }
                Some(_) => {}
                None => kept.push(name),
            }
        }
        let mut kept = kept.into_iter();
        self.selected = kept.next();
        self.multi = kept.collect();
        if self
            .selected_ref
            .as_ref()
            .is_some_and(|(f, t)| hidden(&f.0).is_some() || hidden(&t.0).is_some())
        {
            self.selected_ref = None;
        }
        if self
            .highlighted_column
            .as_ref()
            .is_some_and(|(t, _)| hidden(t).is_some())
        {
            self.highlighted_column = None;
        }
        if self.top.as_deref().is_some_and(|t| hidden(t).is_some()) {
            self.top = None;
        }
    }

    // ---- ações ----

    /// Grupos da seleção: o das tabelas selecionadas e os blocos selecionados, sem repetir.
    fn selection_groups(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let from_tables = self
            .selection()
            .into_iter()
            .filter_map(|t| self.schema.group_of(&t).map(|g| g.name.clone()));
        for group in from_tables.chain(self.selected_blocks.iter().cloned()) {
            if !out.contains(&group) {
                out.push(group);
            }
        }
        out
    }

    /// "Grupo: recolher/expandir" (`Shift+K`): alterna cada grupo da seleção. Um passo.
    pub fn toggle_selected_groups(&mut self) -> bool {
        let groups = self.selection_groups();
        if groups.is_empty() {
            return false;
        }
        self.edit_collapsed(|d| {
            for group in &groups {
                let collapsed = d.collapsed_groups.contains(group);
                d.set_group_collapsed(group, !collapsed);
            }
        })
    }

    /// Alterna um grupo (botão da etiqueta ou do bloco). Um passo.
    pub fn toggle_group(&mut self, group: &str) -> bool {
        self.edit_collapsed(|d| {
            let collapsed = d.collapsed_groups.contains(group);
            d.set_group_collapsed(group, !collapsed);
        })
    }

    /// "Grupos: recolher todos" / "Grupos: expandir todos". Um passo.
    pub fn set_all_groups_collapsed(&mut self, collapsed: bool) -> bool {
        let names: Vec<String> = self.schema.groups.iter().map(|g| g.name.clone()).collect();
        self.edit_collapsed(|d| {
            for name in &names {
                d.set_group_collapsed(name, collapsed);
            }
        })
    }

    /// `Enter` e duplo clique: expande os blocos selecionados. Um passo.
    pub(super) fn expand_selected_blocks(&mut self) -> bool {
        let blocks = self.selected_blocks.clone();
        if blocks.is_empty() {
            return false;
        }
        self.edit_collapsed(|d| {
            for group in &blocks {
                d.set_group_collapsed(group, false);
            }
        })
    }

    /// Navegar até uma tabela escondida expande o grupo antes (um passo). Devolve o grupo quando
    /// a tabela continua escondida (Viewer da sala), para a vista focar o bloco.
    pub(super) fn reveal_table(&mut self, table: &str) -> Option<String> {
        let qname = self.schema.table(table)?.qualified_name();
        let group = self.hidden_group(&qname)?;
        let expanded = self.edit_collapsed(|d| {
            d.set_group_collapsed(&group, false);
        });
        (!expanded).then_some(group)
    }

    /// Seleciona o bloco (`add` = Shift: soma à seleção atual).
    pub(super) fn select_block(&mut self, group: &str, add: bool) {
        if !add {
            self.selected = None;
            self.multi.clear();
            self.selected_blocks.clear();
        }
        if let Some(i) = self.selected_blocks.iter().position(|g| g == group) {
            if add {
                self.selected_blocks.remove(i);
            }
        } else {
            self.selected_blocks.push(group.to_string());
        }
        self.selected_enum = None;
        self.selected_ref = None;
        self.highlighted_column = None;
    }

    /// Seleciona as tabelas do grupo (menu de contexto da etiqueta: as ações agem nele).
    pub(super) fn select_group_tables(&mut self, group: &str) {
        let names: Vec<String> = self
            .schema
            .groups
            .iter()
            .filter(|g| g.name == group)
            .flat_map(|g| g.tables.iter())
            .filter_map(|t| self.schema.table(t).map(schema::Table::qualified_name))
            .collect();
        let mut names = names.into_iter();
        self.selected = names.next();
        self.multi = names.collect();
        self.selected_blocks.clear();
        self.selected_enum = None;
        self.selected_ref = None;
    }

    /// Seleciona o bloco e centraliza a vista nele (navegação sem poder expandir).
    pub(super) fn focus_block(&mut self, group: &str) {
        let Some(rect) = self.block_rect(group) else {
            return;
        };
        let (w, h) = (f32::from(self.size.width), f32::from(self.size.height));
        let target_zoom = if self.zoom < crate::constants::FOCUS_MIN_ZOOM {
            1.0
        } else {
            self.zoom
        };
        let (cx_, cy_) = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
        self.animate_viewport([
            w / 2. - cx_ * target_zoom,
            h / 2. - cy_ * target_zoom,
            target_zoom,
        ]);
        self.select_block(group, false);
    }

    /// Desloca as tabelas do grupo (arrasto e setas no bloco, D4).
    pub(super) fn translate_group(&mut self, group: &str, dx: f32, dy: f32) {
        let mut positions: HashMap<String, Pos> = self
            .pos
            .iter()
            .map(|(k, &(x, y))| (k.clone(), Pos { x, y }))
            .collect();
        layout::translate_group(&self.schema, &mut positions, group, dx, dy);
        for (name, p) in positions {
            if let Some(slot) = self.pos.get_mut(&name) {
                *slot = (p.x, p.y);
            }
        }
    }

    /// Grupos recolhidos que ganham tabela de `next` (criada ou movida para dentro): expandem.
    /// Grupo que ainda não existia no esquema atual (texto em edição) não conta.
    pub(super) fn grown_collapsed_groups(&self, next: &Schema) -> Vec<String> {
        if self.collapsed_groups.is_empty() {
            return Vec::new();
        }
        let members = |schema: &Schema, group: &schema::Group| -> HashSet<String> {
            group
                .tables
                .iter()
                .filter_map(|t| schema.table(t).map(schema::Table::qualified_name))
                .collect()
        };
        next.groups
            .iter()
            .filter(|g| self.collapsed_groups.contains(&g.name))
            .filter_map(|g| {
                let old = self.schema.groups.iter().find(|o| o.name == g.name)?;
                let old_members = members(&self.schema, old);
                members(next, g)
                    .iter()
                    .any(|t| !old_members.contains(t))
                    .then(|| g.name.clone())
            })
            .collect()
    }

    // ---- Foco e sala ----

    /// Modo Foco: o bloco é vizinho se alguma de suas tabelas for.
    pub(super) fn block_in_focus(&self, sub: &schema::FocusSubgraph, group: &str) -> bool {
        self.schema.groups.iter().any(|g| {
            g.name == group
                && g.tables.iter().any(|t| {
                    self.schema
                        .table(t)
                        .is_some_and(|t| sub.tables.contains(&t.qualified_name()))
                })
        })
    }

    /// Participantes da sala com uma tabela escondida no bloco selecionada ou em arrasto:
    /// (nome, cor).
    pub(super) fn block_presence(&self, group: &str) -> Vec<(String, String)> {
        self.collab_peers
            .iter()
            .filter(|peer| {
                peer.awareness.as_ref().is_some_and(|aw| {
                    [&aw.selected_table, &aw.dragging_table]
                        .into_iter()
                        .flatten()
                        .any(|t| self.hidden_group(t).as_deref() == Some(group))
                })
            })
            .map(|peer| (peer.info.display_name.clone(), peer.info.color.clone()))
            .collect()
    }
}

/// Blocos de um grafo visível: (grupo, retângulo).
pub(super) fn block_rects_of(graph: &VisibleGraph) -> Vec<(String, Rect)> {
    graph
        .nodes
        .iter()
        .filter_map(|n| match n {
            VisibleNode::GroupBlock { group, rect, .. } => Some((group.clone(), *rect)),
            VisibleNode::Table { .. } => None,
        })
        .collect()
}

/// O ponto `p` cai dentro de `r` (bordas incluídas).
pub(super) fn contains(r: Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 <= r.x + r.w && p.1 >= r.y && p.1 <= r.y + r.h
}
