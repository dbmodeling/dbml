//! Canvas do diagrama: entidade com pan/zoom/arrastar, tabelas em vidro e relações ortogonais.
//! Coordenadas de mundo → tela: `tela = mundo * zoom + pan` (relativo à origem do canvas).

use crate::glass::Glass;
use crate::motion::{self, Tween};
use diagram_export::EdgeStyles;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;
use schema::Schema;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use diff_mode::DiffSession;
use layout::{CARD_W, card_h};
use layout_routing::{ENUM_W, PLACE_GAP, auto_layout, auto_layout_collapsed, enum_h, enum_key};
pub use migration_panel::DatabaseSource;

const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 2.5;

mod basic_edit;
mod cards;
mod diff_mode;
mod group_blocks;
mod group_collapse;
mod input;
mod layout_routing;
mod migration_panel;
mod minimap;
mod overlays;
mod overlays_static;
mod render;
mod table_cards;
mod tools_island;
mod viewport;

pub use basic_edit::arrange_min;
pub use group_collapse::CollapseChange;
pub use layout_routing::group_color;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Hand,
}

/// O que o shell exibe do canvas: seleção, multisseleção, zoom %, dica, contagens.
pub type Summary = (Option<String>, Vec<String>, i32, String, usize, usize);

/// Pedidos do canvas que viram edição do DBML (o shell aplica no texto, com undo).
pub enum DiagramEvent {
    /// Relação por arraste: `to.1` é a coluna solta (`None` = cartão, o núcleo usa a PK única).
    CreateRef {
        from: (String, String),
        to: (String, Option<String>),
    },
    AddColumn(String),
    Rename(String),
    Select(String),
    SelectEnum(String),
    /// posições mudaram; `same_step` = repetição de tecla, absorvida pelo passo de desfazer já aberto
    PositionsChanged {
        before: HashMap<String, (f32, f32)>,
        same_step: bool,
    },
    /// estilo de relação mudou; carrega o estado anterior (undo) — o shell grava o sidecar
    EdgesChanged(EdgeStyles),
    /// levar uma diferença do banco (índice no resumo) para o DBML; `None` = todas
    BringToModel(Option<usize>),
    /// a ilha de ferramentas foi solta numa borda pela alça; o shell salva a preferência
    DockTools(crate::bars::ToolsDock),
}

impl EventEmitter<DiagramEvent> for Diagram {}

enum Drag {
    /// ligando coluna → coluna (cria relação ao soltar sobre outra coluna)
    Link {
        from: (String, String),
        now: (f32, f32),
    },
    /// move as tabelas selecionadas; `last` em coordenadas de mundo
    Cards {
        last: (f32, f32),
    },
    /// retângulo de seleção (mundo)
    Marquee {
        start: (f32, f32),
        now: (f32, f32),
    },
    /// arrasta todas as tabelas do grupo; `last` em coordenadas de mundo
    Group {
        name: String,
        last: (f32, f32),
    },
    /// arrasta um cartão de Enum; `last` em coordenadas de mundo
    Enum {
        name: String,
        last: (f32, f32),
    },
    Pan {
        last: Point<Pixels>,
    },
    /// arrasta a alça da relação selecionada; `start` = estilos antes do arrasto (um passo de undo)
    Edge {
        last: (f32, f32),
        start: EdgeStyles,
    },
    /// arrasta o retângulo da câmera dentro do minimapa (`grab` = deslocamento em px no minimapa)
    Minimap {
        grab: (f32, f32),
    },
}

impl Drag {
    /// `true` para arrastos que alteram o diagrama (posições, relações, alças); pan, minimapa e
    /// seleção por retângulo só mudam a vista/seleção e continuam liberados para o Viewer.
    const fn mutates(&self) -> bool {
        matches!(
            self,
            Self::Link { .. }
                | Self::Cards { .. }
                | Self::Group { .. }
                | Self::Enum { .. }
                | Self::Edge { .. }
        )
    }
}

/// Alvo do último clique direito (escolhe os itens do menu de contexto).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CtxOn {
    Background,
    Table,
    Edge,
    /// etiqueta da moldura de um grupo expandido
    Group,
    /// bloco de um grupo recolhido
    Block,
}

pub type RefPair = ((String, String), (String, String));
/// Cúbica `[p0, c1, c2, p3]` em coordenadas de mundo.
type Curve = [layout::Pos; 4];

/// Geometria de uma relação: (tabela origem, tabela destino, chave do sidecar, curva já com o
/// estilo, curva automática, trechos desenhados).
type RefGeom = (String, String, String, Curve, Curve, Vec<Curve>);

/// Rotas das relações já calculadas. Vale enquanto `fingerprint` (posições, tamanhos dos cartões,
/// relações e estilos) não muda; pan e zoom não a invalidam (as rotas são em coordenadas de mundo).
#[derive(Default)]
struct RouteCache {
    fingerprint: Option<u64>,
    geoms: HashMap<usize, Option<Rc<RefGeom>>>,
}

/// Cache O(1) de `tabela qualificada -> grupo recolhido`, válido enquanto `(schema_rev, collapse_rev)`
/// não muda.
#[derive(Default)]
struct HiddenCache {
    key: Option<(u64, u64)>,
    map: HashMap<String, String>,
}

struct LayoutMotion {
    from: HashMap<String, (f32, f32)>,
    to: HashMap<String, (f32, f32)>,
    progress: Tween<1>,
}

pub struct Diagram {
    schema: Schema,
    /// nível de detalhe dos cartões (`detail` do sidecar: padrão do diagrama + overrides)
    detail: schema::DetailConfig,
    /// `schema` com as colunas escondidas pelo nível de detalhe; `None` = nenhuma tabela recolhida
    detail_view: Option<Schema>,
    /// grupos recolhidos (`groups.<nome>.collapsed` do sidecar); nomes que o esquema não tem
    /// ficam guardados, mas não valem (ver [`Diagram::collapsed_groups`])
    collapsed_groups: std::collections::BTreeSet<String>,
    /// incrementa a cada alteração de `collapsed_groups`; chave do cache O(1) de tabelas escondidas
    collapse_rev: u64,
    /// cache O(1) `tabela qualificada -> grupo recolhido`, válido para `(schema_rev, collapse_rev)`
    hidden_cache: RefCell<HiddenCache>,
    /// blocos (grupos recolhidos) selecionados, além das tabelas
    selected_blocks: Vec<String>,
    /// recolhidos e seleção antes da última mudança ainda não lida pelo shell (um passo de
    /// desfazer, gravação do sidecar e publicação na sala; ver `take_collapse_change`)
    collapse_before: Option<CollapseChange>,
    /// nós e ligações visíveis, válidos enquanto a impressão digital das rotas não muda
    graph_cache: RefCell<Option<(u64, Rc<layout::VisibleGraph>)>>,
    /// Posição de mundo por nome de tabela (sobrevive a reparse).
    pos: HashMap<String, (f32, f32)>,
    pan: (f32, f32),
    zoom: f32,
    viewport_motion: Option<Tween<3>>,
    layout_motion: Option<LayoutMotion>,
    appearing: HashMap<String, Tween<1>>,
    origin: Point<Pixels>,
    size: Size<Pixels>,
    drag: Option<Drag>,
    drag_start_pos: Option<HashMap<String, (f32, f32)>>,
    drag_raw_delta: (f32, f32),
    grid_snap: bool,
    snap_guides: Vec<layout::SnapGuide>,
    /// Último cartão tocado; desenhado por cima dos demais.
    top: Option<String>,
    selected: Option<String>,
    selected_enum: Option<String>,
    /// relação selecionada no canvas `((from_table, from_col), (to_table, to_col))`
    selected_ref: Option<RefPair>,
    /// seleção extra (Shift+clique); a seleção total é `selected` + `multi`
    multi: Vec<String>,
    pub tool: Tool,
    /// barra de espaço pressionada: arrastar move a vista (temporariamente)
    space: bool,
    pub legend_open: bool,
    /// Minimapa escolhido pelo usuário; `None` = nunca escolheu (abre só em diagramas grandes, #251).
    pub minimap_open: Option<bool>,
    minimap_origin: std::cell::Cell<Option<Point<Pixels>>>,
    minimap_xform: std::cell::Cell<Option<crate::canvas_geom::MinimapTransform>>,
    focus: FocusHandle,
    /// tema atual (o shell atualiza ao trocar); o canvas é uma view própria
    pub glass: Option<Glass>,
    needs_fit: bool,
    ctx_on: CtxOn,
    context_menu: Option<(Entity<PopupMenu>, Point<Pixels>)>,
    context_subscription: Option<Subscription>,
    hovered_tool: Option<&'static str>,
    pressed_tool: Option<&'static str>,
    /// estilo por relação (`edges` do sidecar), por `diagram_export::edge_key`
    edges: EdgeStyles,
    /// incrementa a cada troca de `schema`; entra na impressão digital do cache de rotas
    schema_rev: u64,
    route_cache: RefCell<RouteCache>,
    /// Modo Foco (#12): destaca a tabela selecionada e sua vizinhança FK; esmaece o restante.
    focus_mode: bool,
    /// Profundidade do Modo Foco (1-hop ou 2-hop).
    focus_depth: usize,
    /// Coluna destacada via Busca Rápida (`(qualified_table, column)`).
    highlighted_column: Option<(String, String)>,
    /// Mapa compartilhado de bounds reais dos controles para o Spotlight Tour.
    pub tour_bounds: Option<crate::shell::guide_ui::TourBoundsMap>,
    /// Modo Comparar ativo (somente leitura).
    diff: Option<DiffSession>,
    /// Ticket do último pedido de base do modo Comparar (descarta resultados obsoletos).
    diff_ticket: u64,
    /// Abrir o preview da migração assim que a base chegar.
    migration_pending: bool,
    /// Último dialeto escolhido no preview (com banco, vale o dele).
    migration_dialect: dbml_analysis::SqlDialect,
    /// O texto atual tem erros de DBML.
    has_errors: bool,
    /// Estado de colaboração ao vivo (Live Room Bar, cursors, halos, Follow Mode, Viewer lock).
    collab_active: bool,
    collab_viewer: bool,
    collab_host_disconnected: bool,
    collab_peers: Vec<crate::collab_bridge::RemotePeerView>,
    following_peer_id: Option<String>,
    /// Último ponteiro sobre o canvas em coordenadas de mundo (presença na sala ao vivo).
    local_cursor: Option<(f32, f32)>,
    /// Visibilidade das arestas de linhagem de dados (`Dep`) no canvas (D10).
    pub show_lineage: bool,
    /// Preferência da ilha de ferramentas vinda do shell: (borda, recolhida).
    tools_layout: (crate::bars::ToolsDock, bool),
    /// Ilha recolhida só por falta de espaço, mas aberta pelo usuário assim mesmo.
    tools_peek: bool,
    /// Arrasto da alça em curso: borda mais próxima do ponteiro (prévia do encaixe).
    tools_drag: Option<crate::bars::ToolsDock>,
    /// Foco da alça da ilha (`Shift+Setas`, `Enter` e `Esc`).
    tools_grip_focus: FocusHandle,
}

impl Diagram {
    pub fn new(schema: Schema, cx: &mut Context<Self>) -> Self {
        let mut d = Self {
            schema: Schema::default(),
            detail: schema::DetailConfig::default(),
            collapsed_groups: std::collections::BTreeSet::new(),
            collapse_rev: 0,
            hidden_cache: RefCell::default(),
            selected_blocks: Vec::new(),
            collapse_before: None,
            graph_cache: RefCell::default(),
            detail_view: None,
            pos: HashMap::new(),
            pan: (0., 0.),
            zoom: 1.,
            viewport_motion: None,
            layout_motion: None,
            appearing: HashMap::new(),
            origin: Point::default(),
            size: Size::default(),
            drag: None,
            drag_start_pos: None,
            drag_raw_delta: (0., 0.),
            grid_snap: false,
            snap_guides: Vec::new(),
            top: None,
            selected: None,
            selected_enum: None,
            selected_ref: None,
            multi: Vec::new(),
            tool: Tool::Select,
            space: false,
            legend_open: false,
            minimap_open: None,
            show_lineage: true,
            tools_layout: (crate::bars::ToolsDock::default(), false),
            tools_peek: false,
            tools_drag: None,
            // alcançável por Tab (alça ou botão recolhido, nunca os dois juntos)
            tools_grip_focus: cx.focus_handle().tab_stop(true),
            minimap_origin: std::cell::Cell::new(None),
            minimap_xform: std::cell::Cell::new(None),
            focus: cx.focus_handle(),
            glass: None,
            needs_fit: true,
            ctx_on: CtxOn::Background,
            context_menu: None,
            context_subscription: None,
            hovered_tool: None,
            pressed_tool: None,
            edges: EdgeStyles::new(),
            schema_rev: 0,
            route_cache: RefCell::default(),
            focus_mode: false,
            focus_depth: 1,
            highlighted_column: None,
            tour_bounds: None,
            diff: None,
            diff_ticket: 0,
            migration_pending: false,
            migration_dialect: dbml_analysis::SqlDialect::Postgres,
            has_errors: false,
            collab_active: false,
            collab_viewer: false,
            collab_host_disconnected: false,
            collab_peers: Vec::new(),
            following_peer_id: None,
            local_cursor: None,
        };
        d.set_schema(schema);
        d
    }

    /// Updates live collaborative room state displayed on the canvas grid.
    pub fn set_collab_state(
        &mut self,
        active: bool,
        viewer: bool,
        host_disconnected: bool,
        peers: Vec<crate::collab_bridge::RemotePeerView>,
        cx: &mut Context<Self>,
    ) {
        self.collab_active = active;
        self.collab_viewer = viewer;
        self.collab_host_disconnected = host_disconnected;
        self.collab_peers = peers;
        if !active {
            self.following_peer_id = None;
        }
        if let Some(ref follow_id) = self.following_peer_id
            && let Some(peer) = self
                .collab_peers
                .iter()
                .find(|p| p.info.peer_id == *follow_id)
            && let Some(vp) = peer.awareness.as_ref().and_then(|a| a.viewport)
        {
            self.pan = (vp.pan_x as f32, vp.pan_y as f32);
            self.zoom = (vp.zoom as f32).clamp(MIN_ZOOM, MAX_ZOOM);
        }
        cx.notify();
    }

    /// Presença local para a sala: cursor (mundo), seleção, tabela em arrasto e câmera.
    #[must_use]
    pub fn local_awareness(&self) -> crate::collab_bridge::AwarenessDraft {
        let dragging = match &self.drag {
            Some(Drag::Cards { .. }) => self.selected.clone(),
            _ => None,
        };
        crate::collab_bridge::AwarenessDraft::from_canvas(
            self.local_cursor,
            self.selected.clone(),
            dragging,
            self.pan,
            self.zoom,
        )
    }

    /// `true` quando o participante é Viewer na sala ao vivo: o canvas não move nem liga nada.
    #[must_use]
    pub fn layout_locked(&self) -> bool {
        self.collab_viewer
    }

    /// Gate dos arrastos do canvas: recusa os que mutam o diagrama quando o Viewer está ativo.
    /// Devolve `true` se o arrasto começou.
    fn begin_drag(&mut self, drag: Drag) -> bool {
        if self.layout_locked() && drag.mutates() {
            return false;
        }
        if matches!(drag, Drag::Cards { .. }) && self.drag_start_pos.is_none() {
            self.drag_start_pos = Some(self.pos.clone());
        }
        self.drag_raw_delta = (0., 0.);
        self.snap_guides.clear();
        self.drag = Some(drag);
        true
    }

    /// Whether optional grid snap (`16px` increments) is enabled on this canvas.
    #[must_use]
    pub const fn grid_snap(&self) -> bool {
        self.grid_snap
    }

    /// Toggles optional grid snap and returns the new state.
    pub fn toggle_grid_snap(&mut self) -> bool {
        self.grid_snap = !self.grid_snap;
        self.grid_snap
    }

    /// Temporary smart-guide lines active during a card drag.
    #[cfg(all(test, target_os = "linux"))]
    #[must_use]
    pub fn snap_guides(&self) -> &[layout::SnapGuide] {
        &self.snap_guides
    }

    /// Returns a snapshot of current world-space table positions for room seeding.
    #[must_use]
    pub fn positions_snapshot(&self) -> HashMap<String, (f32, f32)> {
        self.pos.clone()
    }

    /// Merges remote table positions received from a collaborative room.
    pub fn merge_remote_positions(
        &mut self,
        positions: &HashMap<String, (f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        for (name, &(x, y)) in positions {
            if x.is_finite() && y.is_finite() {
                self.pos.insert(name.clone(), (x, y));
            }
        }
        cx.notify();
    }

    /// Troca o esquema mantendo a posição dos cartões que já existiam. Os novos partem do slot
    /// do auto-layout e são afastados (`layout::place_without_overlap`) se caírem em cima de
    /// um cartão que o usuário já posicionou.
    pub fn set_schema(&mut self, schema: Schema) {
        if let Some(layout) = self.layout_motion.take() {
            self.pos = layout.to;
        }
        // renomeação de grupo no texto leva o recolhimento junto (D12); tabela criada em (ou
        // movida para) um grupo recolhido expande o grupo — sempre respeitando Comparar e Viewer
        let (renamed, grown) = if self.diff.is_none() && !self.layout_locked() {
            (
                self.renamed_collapsed_groups(&schema),
                self.grown_collapsed_groups(&schema),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        self.schema = schema;
        if !renamed.is_empty() || !grown.is_empty() {
            let before = self.collapse_before_state(false);
            for (old, new) in &renamed {
                self.rename_group(old, new);
            }
            for group in &grown {
                if self.collapsed_groups.remove(group) {
                    self.collapse_rev = self.collapse_rev.wrapping_add(1);
                }
            }
            self.record_collapse(before);
        }
        self.refresh_detail_view();
        let drawn = self.drawn_schema();
        let auto = auto_layout(drawn);
        let cards: Vec<_> = drawn
            .tables
            .iter()
            .map(|t| (t.qualified_name(), CARD_W, card_h(t.columns.len())))
            .chain(drawn.enums.iter().map(|e| (enum_key(e), ENUM_W, enum_h(e))))
            .collect();
        let old = std::mem::take(&mut self.pos);
        let (mut fixed, mut incoming, mut incoming_keys) = (Vec::new(), Vec::new(), Vec::new());
        for (key, w, h) in cards {
            if let Some(&(x, y)) = old.get(&key) {
                fixed.push(layout::Rect { x, y, w, h });
                self.pos.insert(key, (x, y));
            } else {
                let (x, y) = auto.get(&key).copied().unwrap_or((0., 0.));
                incoming.push(layout::Rect { x, y, w, h });
                incoming_keys.push(key);
            }
        }
        let placed = layout::place_without_overlap(&fixed, &incoming, PLACE_GAP);
        for (key, p) in incoming_keys.into_iter().zip(placed) {
            if !self.needs_fit && !motion::disabled() {
                self.appearing
                    .insert(key.clone(), Tween::new([0.], [1.], motion::BASE));
            }
            self.pos.insert(key, (p.x, p.y));
        }
        self.appearing.retain(|key, _| self.pos.contains_key(key));
        self.refresh_diff();
        self.sync_selection_with_blocks();
    }

    /// Aplica posições salvas (sidecar de layout): cartões presentes mantêm o lugar salvo, os que
    /// não estão no sidecar partem do auto-layout sem cair em cima dos demais; chaves de
    /// tabelas que não existem mais são descartadas.
    pub fn seed_positions(&mut self, saved: HashMap<String, (f32, f32)>) {
        if saved.is_empty() {
            return;
        }
        self.layout_motion = None;
        self.pos = saved;
        let schema = std::mem::take(&mut self.schema);
        self.set_schema(schema);
    }

    pub fn relayout(&mut self) {
        self.advance_motion(Instant::now(), motion::disabled());
        let from = self.pos.clone();
        self.layout_motion = None;
        // grupo recolhido entra como um nó do tamanho do bloco (D7)
        self.pos = auto_layout_collapsed(self.drawn_schema(), &self.shown_collapsed(), &from);
        self.fit();
        if !motion::disabled() && from != self.pos {
            self.layout_motion = Some(LayoutMotion {
                from: from.clone(),
                to: self.pos.clone(),
                progress: Tween::new([0.], [1.], motion::SLOW),
            });
            self.pos = from;
        }
    }

    pub fn selected(&self) -> Option<&schema::Table> {
        self.schema.table(self.selected.as_deref()?)
    }

    /// Relações em que a tabela participa (como origem ou destino).
    pub fn refs_of(&self, table: &str) -> Vec<&schema::Ref> {
        self.schema
            .refs
            .iter()
            .filter(|r| r.from.qualified_table() == table || r.to.qualified_table() == table)
            .collect()
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    pub fn zoom(&self) -> f32 {
        self.viewport().0
    }

    pub fn viewport(&self) -> (f32, f32, f32) {
        let [x, y, z] = self
            .viewport_motion
            .as_ref()
            .map_or([self.pan.0, self.pan.1, self.zoom], |m| m.to);
        (z, x, y)
    }

    pub fn positions(&self) -> &HashMap<String, (f32, f32)> {
        self.layout_motion.as_ref().map_or(&self.pos, |m| &m.to)
    }

    pub fn selection_state(&self) -> (Option<String>, Option<String>, Vec<String>) {
        (
            self.selected.clone(),
            self.selected_enum.clone(),
            self.multi.clone(),
        )
    }

    pub fn apply_snapshot(
        &mut self,
        schema: Schema,
        pos: HashMap<String, (f32, f32)>,
        selected: Option<String>,
        selected_enum: Option<String>,
        multi: Vec<String>,
    ) {
        self.viewport_motion = None;
        self.layout_motion = None;
        if !self.needs_fit && !motion::disabled() {
            for key in pos.keys().filter(|key| !self.pos.contains_key(*key)) {
                self.appearing
                    .insert(key.clone(), Tween::new([0.], [1.], motion::BASE));
            }
        }
        self.appearing.retain(|key, _| pos.contains_key(key));
        self.schema = schema;
        self.refresh_detail_view();
        self.pos = pos;
        self.selected = selected;
        self.selected_enum = selected_enum;
        self.selected_ref = None;
        self.multi = multi;
        self.collapse_before = None;
        self.refresh_diff();
        self.sync_selection_with_blocks();
    }

    pub fn set_viewport(&mut self, zoom: f32, pan: (f32, f32)) {
        if zoom.is_finite() && zoom > 0.0 && pan.0.is_finite() && pan.1.is_finite() {
            self.viewport_motion = None;
            self.zoom = zoom;
            self.pan = pan;
            self.needs_fit = false;
        }
    }

    fn resize_viewport(&mut self, origin: Point<Pixels>, size: Size<Pixels>) {
        if !self.needs_fit
            && (self.selected.is_some() || self.selected_enum.is_some())
            && f32::from(self.size.width) > 0.
            && f32::from(self.size.height) > 0.
            && f32::from(size.width) > 0.
            && f32::from(size.height) > 0.
        {
            let mut dx = f32::from(size.width - self.size.width) / 2.;
            let mut dy = f32::from(size.height - self.size.height) / 2.;
            if let Some(name) = &self.selected
                && let (Some(table), Some(&(x, y))) =
                    (self.drawn_schema().table(name), self.positions().get(name))
            {
                let center_x = (x + CARD_W / 2.) * self.zoom + self.pan.0 + dx;
                let center_y = (y + card_h(table.columns.len()) / 2.) * self.zoom + self.pan.1 + dy;
                let (w, h) = (f32::from(size.width), f32::from(size.height));
                if center_x < 0. || center_x > w {
                    dx += w / 2. - center_x;
                }
                if center_y < 0. || center_y > h {
                    dy += h / 2. - center_y;
                }
            }
            self.pan.0 += dx;
            self.pan.1 += dy;
            if let Some(tween) = &mut self.viewport_motion {
                tween.translate(dx, dy);
            }
        }
        self.origin = origin;
        self.size = size;
    }

    /// Seleciona a tabela e centraliza a vista nela em um zoom legível.
    pub fn focus_table(&mut self, name: &str) {
        let Some(qname) = self
            .drawn_schema()
            .table(name)
            .map(schema::Table::qualified_name)
        else {
            return;
        };
        // tabela escondida: expande o grupo antes; sem poder expandir (Viewer), foca o bloco
        if let Some(group) = self.reveal_table(&qname) {
            self.focus_block(&group);
            return;
        }
        let Some(t) = self.drawn_schema().table(&qname) else {
            return;
        };
        let (x, y) = self
            .positions()
            .get(&qname)
            .copied()
            .unwrap_or(crate::constants::DEFAULT_CARD_POS);
        let (w, h) = (f32::from(self.size.width), f32::from(self.size.height));
        let target_zoom = if self.zoom < 0.85 { 1.0 } else { self.zoom };
        let (cx_, cy_) = (x + CARD_W / 2., y + card_h(t.columns.len()) / 2.);
        self.animate_viewport([
            w / 2. - cx_ * target_zoom,
            h / 2. - cy_ * target_zoom,
            target_zoom,
        ]);
        self.selected = Some(qname.clone());
        self.multi.clear();
        self.selected_blocks.clear();
        self.selected_enum = None;
        self.selected_ref = None;
        self.highlighted_column = None;
        self.top = Some(qname);
    }

    /// Seleciona a tabela, destaca a coluna alvo e centraliza a vista nela.
    pub fn focus_column(&mut self, table: &str, column: &str) {
        self.focus_table(table);
        if let Some(t) = self.schema.table(table) {
            self.highlighted_column = Some((t.qualified_name(), column.to_string()));
        }
    }

    /// Seleciona o enum e centraliza a vista nele em um zoom legível.
    pub fn focus_enum(&mut self, name: &str) {
        let Some(en) = self
            .schema
            .enums
            .iter()
            .find(|e| e.name == name || e.qualified_name() == name)
        else {
            return;
        };
        let key = enum_key(en);
        let en_name = en.name.clone();
        let (x, y) = self.positions().get(&key).copied().unwrap_or((0., 0.));
        let (w, h) = (f32::from(self.size.width), f32::from(self.size.height));
        let target_zoom = if self.zoom < 0.85 { 1.0 } else { self.zoom };
        let (cx_, cy_) = (x + ENUM_W / 2., y + enum_h(en) / 2.);
        self.animate_viewport([
            w / 2. - cx_ * target_zoom,
            h / 2. - cy_ * target_zoom,
            target_zoom,
        ]);
        self.selected = None;
        self.multi.clear();
        self.selected_blocks.clear();
        self.selected_ref = None;
        self.highlighted_column = None;
        self.selected_enum = Some(en_name);
    }

    pub fn focus_mode(&self) -> bool {
        self.focus_mode && !self.selection().is_empty()
    }

    pub fn toggle_focus_mode(&mut self) {
        if self.focus_mode {
            self.focus_mode = false;
        } else if !self.selection().is_empty() {
            self.focus_mode = true;
        }
    }

    pub fn cycle_focus_depth(&mut self) {
        self.focus_depth = if self.focus_depth == 1 { 2 } else { 1 };
        if !self.selection().is_empty() {
            self.focus_mode = true;
        }
    }

    /// Todas as tabelas selecionadas (principal primeiro). Tabela escondida em um bloco nunca
    /// entra: nenhuma ação (copiar, excluir…) alcança o que o usuário não vê.
    pub fn selection(&self) -> Vec<String> {
        let names = self.selected.iter().chain(&self.multi);
        if self.shown_collapsed().is_empty() {
            return names.cloned().collect();
        }
        names.filter(|n| !self.is_hidden(n)).cloned().collect()
    }

    fn is_selected(&self, name: &str) -> bool {
        self.selected.as_deref() == Some(name) || self.multi.iter().any(|m| m == name)
    }

    pub fn select(&mut self, name: &str) {
        if self.schema.table(name).is_some() {
            if let Some(group) = self.reveal_table(name) {
                self.select_block(&group, false);
                return;
            }
            self.selected = Some(name.to_string());
            self.selected_enum = None;
            self.selected_ref = None;
            self.multi.clear();
            self.selected_blocks.clear();
        }
    }

    pub fn selected_enum(&self) -> Option<&schema::EnumDef> {
        let name = self.selected_enum.as_deref()?;
        self.schema.enums.iter().find(|e| e.name == name)
    }

    pub fn select_enum(&mut self, name: &str) {
        if self.schema.enums.iter().any(|e| e.name == name) {
            self.selected_enum = Some(name.to_string());
            self.selected = None;
            self.selected_ref = None;
            self.multi.clear();
            self.selected_blocks.clear();
        }
    }

    pub fn selected_ref(&self) -> Option<&RefPair> {
        self.selected_ref.as_ref()
    }

    pub fn deselect(&mut self) {
        self.multi.clear();
        self.selected_blocks.clear();
        self.selected = None;
        self.selected_enum = None;
        self.selected_ref = None;
        self.focus_mode = false;
        self.highlighted_column = None;
    }
}

/// O canvas renderiza sozinho: arrastar/zoom não redesenha a janela inteira.
impl Render for Diagram {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.glass {
            Some(g) => self.view(&g, window, cx),
            None => div().into_any_element(),
        }
    }
}

impl Diagram {
    /// O que o shell mostra do canvas (barra de status, inspector, lista): só quando
    /// isto muda o shell precisa redesenhar.
    pub fn summary(&self) -> Summary {
        (
            self.selected.clone(),
            self.multi.clone(),
            // O shell persiste a sessão ao mudar o resumo; não grave um arquivo por frame.
            (self.zoom() * 100.).round() as i32,
            self.hint(),
            self.schema.tables.len(),
            self.schema.refs.len() + self.schema.groups.len(),
        )
    }
}

#[cfg(test)]
mod collapse_tests;
#[cfg(test)]
mod tests;
