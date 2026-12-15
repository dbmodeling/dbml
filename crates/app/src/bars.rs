//! Disposição das barras (rail e ilha de ferramentas do canvas): tipos, leitura tolerante das
//! preferências e geometria do encaixe. Sem GPUI: tudo aqui é puro e testável headless.
//! Spec em `openspec/changes/barras-configuraveis/`.

use crate::constants::{
    DIFF_PANEL_MARGIN_PX, RAIL_HIDDEN_SEPARATOR, RAIL_ID_AGENT, RAIL_ID_APPEARANCE,
    RAIL_ID_CONNECT, RAIL_ID_EDITOR, RAIL_ID_EXPORT_CODE, RAIL_ID_EXPORT_DBML,
    RAIL_ID_EXPORT_IMAGE, RAIL_ID_FILES, RAIL_ID_IMPORT, RAIL_ID_PALETTE, RAIL_ID_PROBLEMS,
    RAIL_ID_SCHEMA, RAIL_ID_SHORTCUTS, RAIL_ID_THEME, SIDE_BOTTOM, SIDE_LEFT, SIDE_RIGHT, SIDE_TOP,
    TOOLS_DOCK_MARGIN_PX, TOOLS_MIN_SPAN_PX, TOOLS_ZOOM_ISLAND_H_PX, TOOLS_ZOOM_ISLAND_W_PX,
};

/// Lado do rail (e do painel lateral, que anda junto); o inspector fica do lado oposto.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RailSide {
    #[default]
    Left,
    Right,
}

impl RailSide {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => SIDE_LEFT,
            Self::Right => SIDE_RIGHT,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            SIDE_LEFT => Some(Self::Left),
            SIDE_RIGHT => Some(Self::Right),
            _ => None,
        }
    }

    pub const fn is_right(self) -> bool {
        matches!(self, Self::Right)
    }

    /// Nome no menu (chave pt-BR do `i18n`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "Esquerda",
            Self::Right => "Direita",
        }
    }
}

/// Borda do canvas onde a ilha de ferramentas encaixa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolsDock {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

impl ToolsDock {
    /// Ordem fixa (menu, paleta e desempate da borda mais próxima).
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => SIDE_LEFT,
            Self::Right => SIDE_RIGHT,
            Self::Top => SIDE_TOP,
            Self::Bottom => SIDE_BOTTOM,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.as_str() == raw.trim())
    }

    /// Nome no menu (chave pt-BR do `i18n`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "Esquerda",
            Self::Right => "Direita",
            Self::Top => "Topo",
            Self::Bottom => "Base",
        }
    }

    /// Topo e base: ilha em linha; laterais: em coluna.
    pub const fn is_horizontal(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

/// Botão ocultável do rail. Paleta e Aparência não estão aqui: nunca somem.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RailButton {
    Files,
    Schema,
    Problems,
    Editor,
    Connect,
    Import,
    ExportDbml,
    ExportCode,
    ExportImage,
    Agent,
    Theme,
    Shortcuts,
}

impl RailButton {
    /// Ordem canônica (a mesma do rail e do submenu Exibir → Aparência).
    pub const ALL: [Self; 12] = [
        Self::Files,
        Self::Schema,
        Self::Problems,
        Self::Editor,
        Self::Connect,
        Self::Import,
        Self::ExportDbml,
        Self::ExportCode,
        Self::ExportImage,
        Self::Agent,
        Self::Theme,
        Self::Shortcuts,
    ];
    /// Grupo de exportação, separado por um divisor no rail.
    pub const EXPORTS: [Self; 3] = [Self::ExportDbml, Self::ExportCode, Self::ExportImage];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Files => RAIL_ID_FILES,
            Self::Schema => RAIL_ID_SCHEMA,
            Self::Problems => RAIL_ID_PROBLEMS,
            Self::Editor => RAIL_ID_EDITOR,
            Self::Connect => RAIL_ID_CONNECT,
            Self::Import => RAIL_ID_IMPORT,
            Self::ExportDbml => RAIL_ID_EXPORT_DBML,
            Self::ExportCode => RAIL_ID_EXPORT_CODE,
            Self::ExportImage => RAIL_ID_EXPORT_IMAGE,
            Self::Agent => RAIL_ID_AGENT,
            Self::Theme => RAIL_ID_THEME,
            Self::Shortcuts => RAIL_ID_SHORTCUTS,
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.id() == raw.trim())
    }

    /// Nome do botão (chave pt-BR do `i18n`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Files => "Arquivos do projeto",
            Self::Schema => "Tabelas",
            Self::Problems => "Problemas",
            Self::Editor => "Editor DBML",
            Self::Connect => "Conectar ao banco",
            Self::Import => "Importar SQL DDL",
            Self::ExportDbml => "Exportar DBML",
            Self::ExportCode => "Exportar código",
            Self::ExportImage => "Exportar imagem",
            Self::Agent => "Agente ACP",
            Self::Theme => "Alternar tema",
            Self::Shortcuts => "Atalhos de teclado",
        }
    }

    /// Rótulo do comando de paleta que mostra/oculta o botão (chave pt-BR do `i18n`).
    pub const fn toggle_label(self) -> &'static str {
        match self {
            Self::Files => "Rail: mostrar/ocultar Arquivos do projeto",
            Self::Schema => "Rail: mostrar/ocultar Tabelas",
            Self::Problems => "Rail: mostrar/ocultar Problemas",
            Self::Editor => "Rail: mostrar/ocultar Editor DBML",
            Self::Connect => "Rail: mostrar/ocultar Conectar ao banco",
            Self::Import => "Rail: mostrar/ocultar Importar SQL DDL",
            Self::ExportDbml => "Rail: mostrar/ocultar Exportar DBML",
            Self::ExportCode => "Rail: mostrar/ocultar Exportar código",
            Self::ExportImage => "Rail: mostrar/ocultar Exportar imagem",
            Self::Agent => "Rail: mostrar/ocultar Agente ACP",
            Self::Theme => "Rail: mostrar/ocultar Alternar tema",
            Self::Shortcuts => "Rail: mostrar/ocultar Atalhos de teclado",
        }
    }
}

/// Posição no rail, de cima para baixo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailSlot {
    Button(RailButton),
    /// Divisor antes do grupo de exportação (some se o grupo inteiro estiver oculto).
    ExportDivider,
    /// Espaço flexível entre o grupo superior e o inferior.
    Spacer,
    /// Popover Aparência (sempre visível).
    Appearance,
    /// Paleta de comandos (sempre visível).
    Palette,
}

/// Preferências globais de disposição das barras (não vão para o DBML nem para o sidecar).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BarsLayout {
    pub rail_side: RailSide,
    pub tools_dock: ToolsDock,
    pub tools_collapsed: bool,
    /// Botões ocultos, sem repetição e na ordem canônica.
    pub rail_hidden: Vec<RailButton>,
}

impl BarsLayout {
    pub fn is_visible(&self, button: RailButton) -> bool {
        !self.rail_hidden.contains(&button)
    }

    /// Oculta o botão visível ou reexibe o oculto (mantém a ordem canônica).
    pub fn toggle_button(&mut self, button: RailButton) {
        if self.is_visible(button) {
            self.rail_hidden.push(button);
        } else {
            self.rail_hidden.retain(|b| *b != button);
        }
        self.rail_hidden = canonical(&self.rail_hidden);
    }

    /// Itens do rail na ordem de exibição, já filtrados pelos ocultos.
    pub fn rail_slots(&self) -> Vec<RailSlot> {
        let mut out = Vec::new();
        let push = |b: RailButton, out: &mut Vec<RailSlot>| {
            if self.is_visible(b) {
                out.push(RailSlot::Button(b));
            }
        };
        for b in [
            RailButton::Files,
            RailButton::Schema,
            RailButton::Problems,
            RailButton::Editor,
            RailButton::Connect,
            RailButton::Import,
        ] {
            push(b, &mut out);
        }
        if RailButton::EXPORTS.iter().any(|b| self.is_visible(*b)) {
            out.push(RailSlot::ExportDivider);
        }
        for b in RailButton::EXPORTS {
            push(b, &mut out);
        }
        push(RailButton::Agent, &mut out);
        out.push(RailSlot::Spacer);
        push(RailButton::Theme, &mut out);
        out.push(RailSlot::Appearance);
        push(RailButton::Shortcuts, &mut out);
        out.push(RailSlot::Palette);
        out
    }
}

fn canonical(buttons: &[RailButton]) -> Vec<RailButton> {
    RailButton::ALL
        .into_iter()
        .filter(|b| buttons.contains(b))
        .collect()
}

/// Lista `rail_hidden` do arquivo: IDs desconhecidos (versão futura, `palette`, `appearance`)
/// são descartados em silêncio; repetidos contam uma vez.
pub fn parse_rail_hidden(raw: &str) -> Vec<RailButton> {
    let parsed: Vec<RailButton> = raw
        .split(RAIL_HIDDEN_SEPARATOR)
        // defesa explícita: o caminho de volta (Paleta e Aparência) nunca é ocultado
        .filter(|id| ![RAIL_ID_PALETTE, RAIL_ID_APPEARANCE].contains(&id.trim()))
        .filter_map(RailButton::from_id)
        .collect();
    canonical(&parsed)
}

pub fn serialize_rail_hidden(buttons: &[RailButton]) -> String {
    canonical(buttons)
        .into_iter()
        .map(RailButton::id)
        .collect::<Vec<_>>()
        .join(&RAIL_HIDDEN_SEPARATOR.to_string())
}

/// Borda do canvas mais próxima do ponteiro (coordenadas locais ao canvas). No empate, vale a
/// borda atual; se ela não empatou, a primeira na ordem de `ToolsDock::ALL`.
pub fn nearest_dock(pointer: (f32, f32), canvas: (f32, f32), current: ToolsDock) -> ToolsDock {
    let (x, y) = pointer;
    let (w, h) = canvas;
    let dist = |d: ToolsDock| match d {
        ToolsDock::Left => x,
        ToolsDock::Right => w - x,
        ToolsDock::Top => y,
        ToolsDock::Bottom => h - y,
    };
    let best = ToolsDock::ALL
        .into_iter()
        .map(dist)
        .fold(f32::INFINITY, f32::min);
    if dist(current) <= best {
        return current;
    }
    ToolsDock::ALL
        .into_iter()
        .find(|d| dist(*d) <= best)
        .unwrap_or(current)
}

/// Recuos da ilha no eixo da borda: `(início, fim)` = (esquerda, direita) no topo/base e
/// (topo, base) nas laterais. Na base e à direita, o fim reserva o canto inferior direito
/// (minimapa e ilha de zoom); no topo, com o painel do modo Comparar aberto (largura
/// `diff_panel_w`, canto superior direito), o fim reserva a largura dele. A ilha centraliza
/// no espaço que sobra.
pub fn tools_insets(
    dock: ToolsDock,
    minimap_visible: bool,
    diff_panel_w: Option<f32>,
) -> (f32, f32) {
    let m = TOOLS_DOCK_MARGIN_PX;
    let end = match dock {
        ToolsDock::Left => m,
        ToolsDock::Top => diff_panel_w.map_or(m, |w| DIFF_PANEL_MARGIN_PX + w + m),
        ToolsDock::Bottom if minimap_visible => {
            crate::canvas_geom::MINIMAP_W.max(TOOLS_ZOOM_ISLAND_W_PX) + 2. * m
        }
        ToolsDock::Bottom => TOOLS_ZOOM_ISLAND_W_PX + 2. * m,
        ToolsDock::Right if minimap_visible => {
            crate::canvas_geom::MINIMAP_BOTTOM_PX + crate::canvas_geom::MINIMAP_H + m
        }
        ToolsDock::Right => TOOLS_ZOOM_ISLAND_H_PX + 2. * m,
    };
    (m, end)
}

/// Distância da ilha até a sua borda. À direita, com o painel do modo Comparar aberto, a ilha
/// fica à esquerda dele (a altura do painel varia com o conteúdo; a largura é fixa).
pub fn tools_edge_offset(dock: ToolsDock, diff_panel_w: Option<f32>) -> f32 {
    match (dock, diff_panel_w) {
        (ToolsDock::Right, Some(w)) => DIFF_PANEL_MARGIN_PX + w + TOOLS_DOCK_MARGIN_PX,
        _ => TOOLS_DOCK_MARGIN_PX,
    }
}

/// Recolher/expandir a ilha a partir do estado atual: `(preferência, sem espaço, aberta assim
/// mesmo)` → nova `(preferência, aberta assim mesmo)`.
/// - Recolhida só por falta de espaço: abre temporariamente, sem gravar a preferência.
/// - Recolhida pela preferência: grava expandida e já abre, mesmo sem espaço (um clique só).
/// - Expandida: grava recolhida.
pub const fn toggle_tools_collapsed(pref: bool, auto: bool, peek: bool) -> (bool, bool) {
    if tools_effective_collapsed(pref, auto, peek) {
        (false, true)
    } else {
        (true, false)
    }
}

/// A ilha aparece recolhida: pela preferência, ou sem espaço e não aberta assim mesmo.
pub const fn tools_effective_collapsed(pref: bool, auto: bool, peek: bool) -> bool {
    pref || (auto && !peek)
}

/// A ilha expandida não cabe no eixo da borda: recolhe sozinha (a preferência não muda).
pub fn tools_auto_collapse(dock: ToolsDock, canvas: (f32, f32), insets: (f32, f32)) -> bool {
    let axis = if dock.is_horizontal() {
        canvas.0
    } else {
        canvas.1
    };
    axis - insets.0 - insets.1 < TOOLS_MIN_SPAN_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_and_docks_roundtrip_and_reject_unknown() {
        for side in [RailSide::Left, RailSide::Right] {
            assert_eq!(RailSide::parse(side.as_str()), Some(side));
        }
        for dock in ToolsDock::ALL {
            assert_eq!(ToolsDock::parse(dock.as_str()), Some(dock));
        }
        assert_eq!(RailSide::parse("top"), None);
        assert_eq!(ToolsDock::parse("diagonal"), None);
        assert_eq!(ToolsDock::parse(" bottom "), Some(ToolsDock::Bottom));
        assert!(ToolsDock::Top.is_horizontal() && !ToolsDock::Right.is_horizontal());
    }

    #[test]
    fn rail_ids_are_the_stable_web_ids() {
        let ids: Vec<&str> = RailButton::ALL.iter().map(|b| b.id()).collect();
        assert_eq!(
            ids,
            [
                "files",
                "schema",
                "problems",
                "editor",
                "connect",
                "import",
                "export-dbml",
                "export-code",
                "export-image",
                "agent",
                "theme",
                "shortcuts"
            ]
        );
        for b in RailButton::ALL {
            assert_eq!(RailButton::from_id(b.id()), Some(b));
        }
    }

    #[test]
    fn hidden_list_drops_unknown_fixed_and_duplicate_ids() {
        assert_eq!(
            parse_rail_hidden("agent,palette,appearance,futuro,import,agent"),
            vec![RailButton::Import, RailButton::Agent]
        );
        assert_eq!(parse_rail_hidden(""), Vec::<RailButton>::new());
        let list = [RailButton::Theme, RailButton::Files];
        assert_eq!(serialize_rail_hidden(&list), "files,theme");
        assert_eq!(
            parse_rail_hidden(&serialize_rail_hidden(&list)),
            vec![RailButton::Files, RailButton::Theme]
        );
    }

    #[test]
    fn default_rail_has_exports_after_import_and_theme_above_appearance() {
        use RailButton as B;
        use RailSlot as S;
        let slots = BarsLayout::default().rail_slots();
        assert_eq!(
            slots,
            vec![
                S::Button(B::Files),
                S::Button(B::Schema),
                S::Button(B::Problems),
                S::Button(B::Editor),
                S::Button(B::Connect),
                S::Button(B::Import),
                S::ExportDivider,
                S::Button(B::ExportDbml),
                S::Button(B::ExportCode),
                S::Button(B::ExportImage),
                S::Button(B::Agent),
                S::Spacer,
                S::Button(B::Theme),
                S::Appearance,
                S::Button(B::Shortcuts),
                S::Palette,
            ]
        );
    }

    #[test]
    fn hidden_buttons_leave_the_rail_and_divider_goes_with_all_exports() {
        let mut layout = BarsLayout::default();
        layout.toggle_button(RailButton::Agent);
        assert!(
            !layout
                .rail_slots()
                .contains(&RailSlot::Button(RailButton::Agent))
        );
        assert_eq!(layout.rail_hidden, vec![RailButton::Agent]);
        for b in RailButton::EXPORTS {
            layout.toggle_button(b);
        }
        let slots = layout.rail_slots();
        assert!(!slots.contains(&RailSlot::ExportDivider));
        // reexibir devolve o botão à posição original
        layout.toggle_button(RailButton::ExportCode);
        let slots = layout.rail_slots();
        let divider = slots.iter().position(|s| *s == RailSlot::ExportDivider);
        let code = slots
            .iter()
            .position(|s| *s == RailSlot::Button(RailButton::ExportCode));
        assert_eq!(divider.map(|d| d + 1), code);
        // ocultar tudo ainda deixa Aparência e Paleta
        for b in RailButton::ALL {
            if layout.is_visible(b) {
                layout.toggle_button(b);
            }
        }
        assert_eq!(
            layout.rail_slots(),
            vec![RailSlot::Spacer, RailSlot::Appearance, RailSlot::Palette]
        );
    }

    #[test]
    fn nearest_dock_measures_the_four_edges_and_keeps_current_on_tie() {
        let canvas = (1000., 600.);
        assert_eq!(
            nearest_dock((500., 20.), canvas, ToolsDock::Left),
            ToolsDock::Top
        );
        assert_eq!(
            nearest_dock((500., 590.), canvas, ToolsDock::Left),
            ToolsDock::Bottom
        );
        assert_eq!(
            nearest_dock((990., 300.), canvas, ToolsDock::Top),
            ToolsDock::Right
        );
        assert_eq!(
            nearest_dock((5., 300.), canvas, ToolsDock::Top),
            ToolsDock::Left
        );
        // canto: esquerda e topo a 10 px; a atual vence o empate
        assert_eq!(
            nearest_dock((10., 10.), canvas, ToolsDock::Top),
            ToolsDock::Top
        );
        assert_eq!(
            nearest_dock((10., 10.), canvas, ToolsDock::Left),
            ToolsDock::Left
        );
        // a atual não empatou: primeira na ordem fixa
        assert_eq!(
            nearest_dock((10., 10.), canvas, ToolsDock::Bottom),
            ToolsDock::Left
        );
        // ponteiro fora do canvas também encaixa
        assert_eq!(
            nearest_dock((-40., 300.), canvas, ToolsDock::Top),
            ToolsDock::Left
        );
    }

    #[test]
    fn bottom_island_reserves_room_for_minimap_and_zoom() {
        let (start, end) = tools_insets(ToolsDock::Bottom, true, None);
        assert_eq!(start, TOOLS_DOCK_MARGIN_PX);
        assert!(end >= crate::canvas_geom::MINIMAP_W + TOOLS_DOCK_MARGIN_PX);
        assert!(tools_insets(ToolsDock::Bottom, false, None).1 >= TOOLS_ZOOM_ISLAND_W_PX);
        assert!(
            tools_insets(ToolsDock::Right, true, None).1
                >= crate::canvas_geom::MINIMAP_H + crate::canvas_geom::MINIMAP_BOTTOM_PX
        );
        assert_eq!(
            tools_insets(ToolsDock::Left, true, None),
            (TOOLS_DOCK_MARGIN_PX, TOOLS_DOCK_MARGIN_PX)
        );
    }

    #[test]
    fn narrow_canvas_collapses_island_without_touching_preference() {
        let bottom = tools_insets(ToolsDock::Bottom, true, None);
        assert!(tools_auto_collapse(ToolsDock::Bottom, (600., 900.), bottom));
        assert!(!tools_auto_collapse(
            ToolsDock::Bottom,
            (1400., 300.),
            bottom
        ));
        let side = tools_insets(ToolsDock::Left, false, None);
        assert!(tools_auto_collapse(ToolsDock::Left, (1400., 300.), side));
        assert!(!tools_auto_collapse(ToolsDock::Left, (300., 800.), side));
    }

    #[test]
    fn island_keeps_clear_of_the_compare_panel() {
        let w = 320.;
        // topo: o fim reserva a largura do painel (canto superior direito)
        let (_, end) = tools_insets(ToolsDock::Top, false, Some(w));
        assert!(end >= w + DIFF_PANEL_MARGIN_PX);
        assert_eq!(
            tools_insets(ToolsDock::Top, false, None),
            (TOOLS_DOCK_MARGIN_PX, TOOLS_DOCK_MARGIN_PX)
        );
        // direita: a ilha vai para a esquerda do painel
        assert!(tools_edge_offset(ToolsDock::Right, Some(w)) >= w + DIFF_PANEL_MARGIN_PX);
        assert_eq!(
            tools_edge_offset(ToolsDock::Right, None),
            TOOLS_DOCK_MARGIN_PX
        );
        assert_eq!(
            tools_edge_offset(ToolsDock::Left, Some(w)),
            TOOLS_DOCK_MARGIN_PX
        );
    }

    #[test]
    fn toggling_a_space_collapsed_island_opens_it_without_saving() {
        // sem espaço, preferência expandida: abre temporariamente, preferência intocada
        assert_eq!(toggle_tools_collapsed(false, true, false), (false, true));
        // aberta assim mesmo: recolher grava a preferência
        assert_eq!(toggle_tools_collapsed(false, true, true), (true, false));
        // com espaço: alterna a preferência
        assert_eq!(toggle_tools_collapsed(false, false, false), (true, false));
        assert_eq!(toggle_tools_collapsed(true, false, false), (false, true));
    }

    #[test]
    fn expanding_from_the_preference_opens_on_the_first_click_even_when_narrow() {
        let (pref, peek) = toggle_tools_collapsed(true, true, false);
        assert!(!pref && peek);
        assert!(!tools_effective_collapsed(pref, true, peek));
    }
}
