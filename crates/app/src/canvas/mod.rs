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
use layout_routing::{ENUM_W, PLACE_GAP, auto_layout, enum_h, enum_key};

const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 2.5;

mod cards;
mod diff_mode;
mod input;
mod layout_routing;
mod minimap;
mod overlays;
mod render;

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
    CreateRef {
        from: (String, String),
        to: (String, String),
    },
    AddColumn(String),
    Rename(String),
    Select(String),
    SelectEnum(String),
    PositionsChanged(HashMap<String, (f32, f32)>),
    /// estilo de relação mudou; carrega o estado anterior (undo) — o shell grava o sidecar
    EdgesChanged(EdgeStyles),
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

/// Alvo do último clique direito (escolhe os itens do menu de contexto).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CtxOn {
    Background,
    Table,
    Edge,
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

struct LayoutMotion {
    from: HashMap<String, (f32, f32)>,
    to: HashMap<String, (f32, f32)>,
    progress: Tween<1>,
}

pub struct Diagram {
    schema: Schema,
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
    pub minimap_open: bool,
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
}

impl Diagram {
    pub fn new(schema: Schema, cx: &mut Context<Self>) -> Self {
        let mut d = Self {
            schema: Schema::default(),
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
            top: None,
            selected: None,
            selected_enum: None,
            selected_ref: None,
            multi: Vec::new(),
            tool: Tool::Select,
            space: false,
            legend_open: false,
            minimap_open: true,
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
        };
        d.set_schema(schema);
        d
    }

    /// Troca o esquema mantendo a posição dos cartões que já existiam. Os novos partem do slot
    /// do auto-layout e são afastados (`layout::place_without_overlap`) se caírem em cima de
    /// um cartão que o usuário já posicionou.
    pub fn set_schema(&mut self, schema: Schema) {
        if let Some(layout) = self.layout_motion.take() {
            self.pos = layout.to;
        }
        let auto = auto_layout(&schema);
        let old = std::mem::take(&mut self.pos);
        let cards = schema
            .tables
            .iter()
            .map(|t| (t.qualified_name(), CARD_W, card_h(t.columns.len())))
            .chain(
                schema
                    .enums
                    .iter()
                    .map(|e| (enum_key(e), ENUM_W, enum_h(e))),
            );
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
        self.schema = schema;
        self.schema_rev += 1;
        self.refresh_diff();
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
        self.pos = auto_layout(&self.schema);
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
        self.schema_rev += 1;
        self.pos = pos;
        self.selected = selected;
        self.selected_enum = selected_enum;
        self.selected_ref = None;
        self.multi = multi;
        self.refresh_diff();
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
                    (self.schema.table(name), self.positions().get(name))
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
        let Some(t) = self.schema.table(name) else {
            return;
        };
        let qname = t.qualified_name();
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

    /// Frase curta para a barra de status: o que o usuário pode fazer agora.
    pub fn hint(&self) -> String {
        if self.diff.is_some() {
            return crate::i18n::t(
                "Comparar com HEAD (somente leitura) · clique em um item do resumo · N / Shift+N navega · Esc sai",
            )
            .into();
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
            (None, Tool::Select) if !self.multi.is_empty() => {
                crate::i18n::t("{} tabelas selecionadas · Ctrl+G agrupa").replace("{}", &(self.multi.len() + 1).to_string())
            }
            (None, Tool::Select) if self.selected_ref.is_some() => {
                crate::i18n::t("Relação selecionada · arraste a alça ou use as setas para curvar · Delete remove a linha e a coluna FK · Esc limpa a seleção")
                    .into()
            }
            (None, Tool::Select) if self.selected.is_some() => {
                crate::i18n::t("Arraste para mover a tabela · Esc limpa a seleção").into()
            }
            (None, Tool::Select) => {
                crate::i18n::t("Clique em uma tabela para ver detalhes · arraste o fundo para mover a vista · role para dar zoom").into()
            }
        }
    }

    /// Todas as tabelas selecionadas (principal primeiro).
    pub fn selection(&self) -> Vec<String> {
        self.selected.iter().chain(&self.multi).cloned().collect()
    }

    fn is_selected(&self, name: &str) -> bool {
        self.selected.as_deref() == Some(name) || self.multi.iter().any(|m| m == name)
    }

    pub fn select(&mut self, name: &str) {
        if self.schema.table(name).is_some() {
            self.selected = Some(name.to_string());
            self.selected_enum = None;
            self.selected_ref = None;
            self.multi.clear();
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
        }
    }

    pub fn selected_ref(&self) -> Option<&RefPair> {
        self.selected_ref.as_ref()
    }

    pub fn deselect(&mut self) {
        self.multi.clear();
        self.selected = None;
        self.selected_enum = None;
        self.selected_ref = None;
        self.focus_mode = false;
        self.highlighted_column = None;
    }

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
    /// e, no modo Comparar, os fantasmas (removidos desde o `HEAD`).
    fn content_rects(&self, pos: &HashMap<String, (f32, f32)>) -> Vec<layout::Rect> {
        let rows = |t: &schema::Table| {
            self.diff.as_ref().map_or(t.columns.len(), |s| {
                crate::diff_view::diff_row_count(t, &s.view)
            })
        };
        let tables = self.schema.tables.iter().filter_map(|t| {
            let &(x, y) = pos.get(&t.qualified_name())?;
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
        tables.chain(enums).chain(ghosts).collect()
    }

    fn do_fit(&mut self) {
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

    fn to_world(&self, p: Point<Pixels>) -> (f32, f32) {
        let (lx, ly) = self.to_local(p);
        ((lx - self.pan.0) / self.zoom, (ly - self.pan.1) / self.zoom)
    }

    /// Posiciona uma tabela recém-criada no centro da vista e a seleciona.
    pub fn place_new(&mut self, name: &str) {
        let (w, h) = (f32::from(self.size.width), f32::from(self.size.height));
        let at = (
            (w / 2. - self.pan.0) / self.zoom - CARD_W / 2.,
            (h / 2. - self.pan.1) / self.zoom - 60.,
        );
        self.place_new_at(name, at);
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

    /// Mantém posição e seleção quando a tabela é renomeada.
    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(p) = self.pos.remove(old) {
            self.pos.insert(new.to_string(), p);
        }
        for s in self.selected.iter_mut().chain(self.multi.iter_mut()) {
            if s == old {
                *s = new.to_string();
            }
        }
    }

    fn to_local(&self, p: Point<Pixels>) -> (f32, f32) {
        (
            f32::from(p.x - self.origin.x),
            f32::from(p.y - self.origin.y),
        )
    }

    fn zoom_at(&mut self, cursor: (f32, f32), factor: f32) {
        self.viewport_motion = None;
        let z = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let k = z / self.zoom;
        self.pan = (
            cursor.0 - (cursor.0 - self.pan.0) * k,
            cursor.1 - (cursor.1 - self.pan.1) * k,
        );
        self.zoom = z;
    }

    fn animate_viewport(&mut self, to: [f32; 3]) {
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

    fn advance_motion(&mut self, now: Instant, reduced: bool) -> bool {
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
    fn interrupt_motion(&mut self) {
        self.viewport_motion = None;
        self.layout_motion = None;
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
mod tests;
