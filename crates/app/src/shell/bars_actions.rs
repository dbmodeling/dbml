//! Comandos de disposição das barras: lado do rail, borda e recolhimento da ilha de ferramentas,
//! botões visíveis do rail e restauração do padrão. São preferências globais (`settings.txt`):
//! não tocam o DBML nem o sidecar e não entram no undo do documento (como `ToggleTheme`).

use super::*;
use crate::bars::BarsLayout;

impl Shell {
    /// Aplica a mudança e, se algo mudou, salva as preferências e redesenha.
    fn update_bars(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut BarsLayout)) {
        let before = self.bars.clone();
        change(&mut self.bars);
        if self.bars != before {
            self.save_prefs();
            cx.notify();
        }
    }

    pub(super) fn move_rail(&mut self, action: &MoveRail, _: &mut Window, cx: &mut Context<Self>) {
        let side = action.0;
        self.update_bars(cx, |b| b.rail_side = side);
    }

    pub(super) fn move_tools(
        &mut self,
        action: &MoveTools,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dock = action.0;
        self.update_bars(cx, |b| b.tools_dock = dock);
    }

    pub(super) fn toggle_tools_collapsed(
        &mut self,
        _: &ToggleToolsCollapsed,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // recolhida só por falta de espaço: abre sem gravar; recolhida pela preferência: grava
        // expandida e já abre (um clique só, mesmo com o canvas estreito)
        let (no_room, peek) = self
            .doc()
            .map_or((false, false), |d| d.diagram.read(cx).tools_space_state());
        let (pref, peek) =
            crate::bars::toggle_tools_collapsed(self.bars.tools_collapsed, no_room, peek);
        let layout = (self.bars.tools_dock, pref);
        self.with_diagram(cx, |d| d.apply_tools_toggle(layout, peek));
        self.update_bars(cx, |b| b.tools_collapsed = pref);
    }

    pub(super) fn toggle_rail_button(
        &mut self,
        action: &ToggleRailButton,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let button = action.0;
        self.update_bars(cx, |b| b.toggle_button(button));
    }

    pub(super) fn reset_bars_layout(
        &mut self,
        _: &ResetBarsLayout,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_bars(cx, |b| *b = BarsLayout::default());
    }

    /// A ilha foi solta numa borda pelo arrasto da alça (evento do canvas).
    pub(super) fn dock_tools(&mut self, dock: crate::bars::ToolsDock, cx: &mut Context<Self>) {
        self.update_bars(cx, |b| b.tools_dock = dock);
    }
}
