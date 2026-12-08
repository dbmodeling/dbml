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

#[cfg(test)]
mod tests {
    use super::{EditLock, VIEWER_READ_ONLY_NOTICE, gate_patch};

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
