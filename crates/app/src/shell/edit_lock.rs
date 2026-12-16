//! Trava de edição do documento: decide, sem tocar em janela nem rede, se a UI pode mutar o
//! DBML/layout agora. É o gate único consultado por `Shell::edit_text`, undo/redo, edição inline,
//! formatação e ações de layout (requisito "Viewer Read-Only Enforcement in UI").

/// Por que (e se) o documento ativo está bloqueado para edição pela UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditLock {
    /// Edição livre: sem sala ou participando como Host/Editor.
    Free,
    /// Modo Comparar (Git Diff) ativo: somente leitura silencioso, já sinalizado no canvas.
    Compare,
    /// Participante Viewer de uma sala ao vivo: somente leitura com aviso ao tentar mutar.
    Viewer,
}

impl EditLock {
    /// Combina os estados que travam a edição. Viewer prevalece: o aviso explica a recusa.
    pub(crate) const fn from_state(compare_active: bool, collab_viewer: bool) -> Self {
        if collab_viewer {
            Self::Viewer
        } else if compare_active {
            Self::Compare
        } else {
            Self::Free
        }
    }

    /// `true` quando nenhuma mutação da UI deve ser aplicada.
    pub(crate) const fn is_locked(self) -> bool {
        !matches!(self, Self::Free)
    }

    /// Texto (chave i18n pt-BR) do aviso curto exibido ao recusar uma mutação.
    pub(crate) const fn notice(self) -> Option<&'static str> {
        match self {
            Self::Viewer => Some(VIEWER_READ_ONLY_NOTICE),
            Self::Free | Self::Compare => None,
        }
    }
}

/// Aviso exibido quando um Viewer tenta editar (chave do catálogo i18n).
pub(crate) const VIEWER_READ_ONLY_NOTICE: &str = "Somente leitura (Viewer)";

/// Aplica a transformação `f` ao `text` só quando a trava permite. Devolve o novo texto apenas
/// se houve mudança real; `None` = nada a aplicar (travado, transformação recusada ou idêntico).
pub(crate) fn gate_patch(
    lock: EditLock,
    text: &str,
    f: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    if lock.is_locked() {
        return None;
    }
    f(text).filter(|n| n != text)
}

/// Aviso quando, em sala, passos de desfazer/refazer que só mudariam o texto são descartados
/// (chave i18n).
pub(crate) const ROOM_TEXT_UNDO_NOTICE: &str = "Na sala ao vivo, desfazer/refazer só de texto foi descartado (as edições dos outros seriam perdidas)";

/// Passo de desfazer/refazer dentro de uma sala ao vivo.
#[derive(Debug, PartialEq)]
pub(crate) enum RoomHistoryStep {
    /// Aplica posições/arestas/seleção do alvo mantendo o texto ATUAL.
    Apply(crate::history::DocSnapshot),
    /// A entrada só mudaria o texto: não aplica (é descartada do histórico, com aviso).
    TextOnly,
}

/// Em sala, o snapshot nunca reescreve o texto (apagaria edições de peers): o texto atual é
/// mantido e só o resto do estado volta. Entrada que muda apenas o texto vira `TextOnly`.
/// `true` quando, em sala, a entrada `target` só mudaria o texto (seria recusada).
pub(crate) fn is_room_text_only(
    current: &crate::history::DocSnapshot,
    target: &crate::history::DocSnapshot,
) -> bool {
    *target.pos == *current.pos
        && target.edges == current.edges
        && target.detail == current.detail
        && target.collapsed == current.collapsed
        && target.selected == current.selected
        && target.selected_enum == current.selected_enum
        && target.multi == current.multi
        && target.text != current.text
}

pub(crate) fn room_history_step(
    current: &crate::history::DocSnapshot,
    target: crate::history::DocSnapshot,
) -> RoomHistoryStep {
    if is_room_text_only(current, &target) {
        return RoomHistoryStep::TextOnly;
    }
    RoomHistoryStep::Apply(crate::history::DocSnapshot {
        text: current.text.clone(),
        ..target
    })
}

#[cfg(test)]
mod tests {
    use super::{
        EditLock, RoomHistoryStep, VIEWER_READ_ONLY_NOTICE, gate_patch, room_history_step,
    };
    use crate::history::DocSnapshot;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn snap(text: &str, x: f32) -> DocSnapshot {
        DocSnapshot {
            text: Arc::from(text),
            pos: Arc::new(HashMap::from([("a".to_string(), (x, 0.0))])),
            edges: diagram_export::EdgeStyles::default(),
            detail: schema::DetailConfig::default(),
            collapsed: std::collections::BTreeSet::new(),
            selected: None,
            selected_enum: None,
            multi: Vec::new(),
        }
    }

    #[::core::prelude::v1::test]
    fn room_undo_keeps_current_text_and_restores_positions() {
        let current = snap("texto com edição do peer", 50.0);
        let target = snap("texto antigo", 10.0);
        let RoomHistoryStep::Apply(applied) = room_history_step(&current, target) else {
            panic!("posição muda: deve aplicar");
        };
        assert_eq!(applied.text.as_ref(), "texto com edição do peer");
        assert_eq!(applied.pos.get("a"), Some(&(10.0, 0.0)));
    }

    #[::core::prelude::v1::test]
    fn room_undo_of_text_only_entry_is_refused() {
        let current = snap("novo", 10.0);
        assert_eq!(
            room_history_step(&current, snap("antigo", 10.0)),
            RoomHistoryStep::TextOnly
        );
    }

    const SRC: &str = "Table a {\n  id int\n}\n";

    fn add_column(t: &str) -> Option<String> {
        dbml_edit::add_column_text(t, "a", "name", "text")
    }

    #[::core::prelude::v1::test]
    fn viewer_rejects_patch_and_editor_or_no_room_accepts() {
        let viewer = EditLock::from_state(false, true);
        assert_eq!(viewer, EditLock::Viewer);
        assert_eq!(gate_patch(viewer, SRC, add_column), None);

        // Host/Editor (ou sem sala) = estado livre: o patch é aplicado
        let free = EditLock::from_state(false, false);
        assert_eq!(free, EditLock::Free);
        let out = gate_patch(free, SRC, add_column).expect("patch aceito");
        assert!(out.contains("name text"), "{out}");
    }

    #[::core::prelude::v1::test]
    fn compare_mode_rejects_silently_and_viewer_shows_notice() {
        let compare = EditLock::from_state(true, false);
        assert_eq!(compare, EditLock::Compare);
        assert!(compare.is_locked());
        assert_eq!(compare.notice(), None);
        assert_eq!(gate_patch(compare, SRC, add_column), None);

        // Viewer prevalece sobre o modo Comparar para explicar a recusa
        let both = EditLock::from_state(true, true);
        assert_eq!(both.notice(), Some(VIEWER_READ_ONLY_NOTICE));
        assert!(!EditLock::Free.is_locked());
        assert_eq!(EditLock::Free.notice(), None);
    }

    #[::core::prelude::v1::test]
    fn unchanged_or_refused_patch_is_none() {
        assert_eq!(
            gate_patch(EditLock::Free, SRC, |t| Some(t.to_owned())),
            None
        );
        assert_eq!(gate_patch(EditLock::Free, SRC, |_| None), None);
    }
}
