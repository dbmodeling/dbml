//! Máquina de estados do updater, no modelo do `AutoUpdateStatus` do Zed.
//!
//! `Idle → Checking → Downloading → Installing → Updated(versão)` e `Errored`. Por padrão não há
//! estado "baixado mas não instalado": depois de baixar e verificar, instala na hora, e
//! `Updated` significa "reinicie para usar a versão nova".
//!
//! Exceção: instaladores que **pedem confirmação** (macOS `.pkg`, que abre o diálogo de senha do
//! sistema) usam [`UpdateState::download_verified_needs_confirmation`], que leva a
//! [`UpdateStatus::ReadyToInstall`]; só [`UpdateState::confirm_install`] (clique do usuário) chega
//! a `Installing`, e [`UpdateState::cancel_install`] (senha cancelada) volta a `ReadyToInstall`.
//! `ReadyToInstall` **não** é ocupado: checagens novas continuam permitidas, e o estado fica
//! guardado em [`UpdateState::ready`] até ser instalado, substituído por uma versão baixada depois
//! ou invalidado por falha na instalação.
//!
//! Decisões onde o spec é omisso:
//! - `UpToDate` é o resultado transitório de uma checagem **manual** sem versão nova ("Atualizado",
//!   some em [`crate::constants::UP_TO_DATE_VISIBLE_FOR`]); na checagem automática o resultado
//!   é silencioso (volta a repouso).
//! - "Repouso" é `Idle`, ou `Updated(pendente)` se este app já instalou uma versão que aguarda
//!   reinício; assim a ação "Reiniciar para atualizar" nunca some por causa de uma falha posterior.
//!   Com uma versão pronta (`ReadyToInstall`), o repouso é ela: a ação acionável vence a pendente.

use semver::Version;
use thiserror::Error;

use crate::constants::{
    ACTION_ABORT_INSTALL, ACTION_BEGIN_CHECK, ACTION_CANCEL_INSTALL, ACTION_CONFIRM_INSTALL,
    ACTION_DISMISS, ACTION_DOWNLOAD_VERIFIED, ACTION_DOWNLOAD_VERIFIED_NEEDS_CONFIRMATION,
    ACTION_FAIL, ACTION_FAIL_READY, ACTION_FOUND_UPDATE, ACTION_INSTALLED, ACTION_NO_UPDATE,
    ACTION_RESTORE_PENDING,
};

/// Quem disparou a checagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// Polling (abertura e a cada 1 h): falhas são silenciosas.
    Automatic,
    /// Comando do usuário: falhas viram [`UpdateStatus::Errored`].
    Manual,
}

/// Estado visível do updater.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    /// Nada em andamento.
    Idle,
    /// Consultando o manifesto.
    Checking,
    /// Baixando (e verificando) a versão indicada.
    Downloading(Version),
    /// Baixada e verificada, à espera da confirmação do usuário para instalar (instaladores que
    /// pedem senha). Não é uma operação em andamento.
    ReadyToInstall(Version),
    /// Instalando os arquivos da versão indicada.
    Installing(Version),
    /// Instalada; falta reiniciar ("Reiniciar para atualizar").
    Updated(Version),
    /// Checagem manual concluída sem versão nova ("Atualizado").
    UpToDate,
    /// Falha em operação manual ("Falha ao atualizar").
    Errored,
}

/// Transição inválida para o estado atual.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("transição `{action}` inválida a partir de {from:?}")]
pub struct TransitionError {
    /// Estado em que a transição foi tentada.
    pub from: UpdateStatus,
    /// Nome da transição tentada.
    pub action: &'static str,
}

/// Máquina de estados. Não faz E/S: quem a dirige chama as transições conforme os eventos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateState {
    status: UpdateStatus,
    trigger: Trigger,
    pending: Option<Version>,
    /// Versão baixada e verificada que aguarda a confirmação do usuário. Só é `Some` fora de
    /// `Installing` (confirmar a limpa; cancelar a restaura).
    ready: Option<Version>,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateState {
    /// Começa em `Idle`, sem instalação pendente.
    #[must_use]
    pub fn new() -> Self {
        Self {
            status: UpdateStatus::Idle,
            trigger: Trigger::Automatic,
            pending: None,
            ready: None,
        }
    }

    /// Estado atual.
    #[must_use]
    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    /// Quem disparou a checagem atual (ou a última). Permanece após `resume_after_suspend`:
    /// uma checagem **manual** interrompida por suspensão volta ao repouso (sem `Errored`) e é
    /// o chamador quem decide, lendo isto, se refaz a rodada.
    #[must_use]
    pub fn trigger(&self) -> Trigger {
        self.trigger
    }

    /// Versão já instalada que aguarda reinício, se houver.
    #[must_use]
    pub fn pending(&self) -> Option<&Version> {
        self.pending.as_ref()
    }

    /// Versão baixada e verificada que aguarda o clique para instalar, se houver (inclusive
    /// enquanto uma nova checagem ou download de versão maior está em andamento).
    #[must_use]
    pub fn ready(&self) -> Option<&Version> {
        self.ready.as_ref()
    }

    /// Há operação em andamento (checando, baixando ou instalando)?
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(
            self.status,
            UpdateStatus::Checking | UpdateStatus::Downloading(_) | UpdateStatus::Installing(_)
        )
    }

    /// Repouso: a versão pronta (acionável) vence a pendente de reinício, que vence `Idle`.
    fn rest(&self) -> UpdateStatus {
        if let Some(version) = &self.ready {
            return UpdateStatus::ReadyToInstall(version.clone());
        }
        self.pending
            .clone()
            .map_or(UpdateStatus::Idle, UpdateStatus::Updated)
    }

    fn invalid(&self, action: &'static str) -> TransitionError {
        TransitionError {
            from: self.status.clone(),
            action,
        }
    }

    /// Restaura uma instalação pendente encontrada na abertura (Windows: `versions.txt` e
    /// `install\` presentes). Só vale em repouso.
    ///
    /// # Errors
    /// [`TransitionError`] se houver operação em andamento.
    pub fn restore_pending(&mut self, version: Version) -> Result<(), TransitionError> {
        if self.is_busy() {
            return Err(self.invalid(ACTION_RESTORE_PENDING));
        }
        self.pending = Some(version);
        self.status = self.rest();
        Ok(())
    }

    /// `Idle`/`Errored`/`UpToDate`/`Updated`/`ReadyToInstall` → `Checking`.
    ///
    /// # Errors
    /// [`TransitionError`] se já houver operação em andamento.
    pub fn begin_check(&mut self, trigger: Trigger) -> Result<(), TransitionError> {
        if self.is_busy() {
            return Err(self.invalid(ACTION_BEGIN_CHECK));
        }
        self.trigger = trigger;
        self.status = UpdateStatus::Checking;
        Ok(())
    }

    /// `Checking` → `Downloading(versão)`: o manifesto tem versão válida e maior.
    ///
    /// Se `version` é **a mesma** que já está pronta ([`UpdateState::ready`]), não há o que
    /// baixar: o estado volta direto a `ReadyToInstall(versão)` e o chamador deve conferir
    /// [`UpdateState::status`] antes de iniciar o download. Uma versão diferente (maior)
    /// segue para `Downloading` e substitui a pronta quando for verificada.
    ///
    /// # Errors
    /// [`TransitionError`] fora de `Checking`.
    pub fn found_update(&mut self, version: Version) -> Result<(), TransitionError> {
        if self.status != UpdateStatus::Checking {
            return Err(self.invalid(ACTION_FOUND_UPDATE));
        }
        self.status = if self.ready.as_ref() == Some(&version) {
            UpdateStatus::ReadyToInstall(version)
        } else {
            UpdateStatus::Downloading(version)
        };
        Ok(())
    }

    /// `Checking` → repouso (automática, em silêncio) ou `UpToDate` (manual).
    ///
    /// # Errors
    /// [`TransitionError`] fora de `Checking`.
    pub fn no_update(&mut self) -> Result<(), TransitionError> {
        if self.status != UpdateStatus::Checking {
            return Err(self.invalid(ACTION_NO_UPDATE));
        }
        self.status = match self.trigger {
            Trigger::Automatic => self.rest(),
            Trigger::Manual => UpdateStatus::UpToDate,
        };
        Ok(())
    }

    /// `Downloading(v)` → `Installing(v)`: baixado e verificado, instala na hora.
    ///
    /// # Errors
    /// [`TransitionError`] fora de `Downloading`.
    pub fn download_verified(&mut self) -> Result<(), TransitionError> {
        match &self.status {
            UpdateStatus::Downloading(version) => {
                self.status = UpdateStatus::Installing(version.clone());
                Ok(())
            }
            _ => Err(self.invalid(ACTION_DOWNLOAD_VERIFIED)),
        }
    }

    /// `Downloading(v)` → `ReadyToInstall(v)`: baixado e verificado, mas a instalação pede a
    /// confirmação do usuário (diálogo de senha do sistema). Substitui qualquer versão pronta
    /// anterior e não toca na pendente.
    ///
    /// # Errors
    /// [`TransitionError`] fora de `Downloading`.
    pub fn download_verified_needs_confirmation(&mut self) -> Result<(), TransitionError> {
        match &self.status {
            UpdateStatus::Downloading(version) => {
                let version = version.clone();
                self.ready = Some(version.clone());
                self.status = UpdateStatus::ReadyToInstall(version);
                Ok(())
            }
            _ => Err(self.invalid(ACTION_DOWNLOAD_VERIFIED_NEEDS_CONFIRMATION)),
        }
    }

    /// `ReadyToInstall(v)` → `Installing(v)`: o usuário confirmou. A versão deixa de estar "à
    /// espera" (volta com [`UpdateState::cancel_install`]).
    ///
    /// # Errors
    /// [`TransitionError`] fora de `ReadyToInstall`.
    pub fn confirm_install(&mut self) -> Result<(), TransitionError> {
        match &self.status {
            UpdateStatus::ReadyToInstall(version) => {
                self.status = UpdateStatus::Installing(version.clone());
                self.ready = None;
                Ok(())
            }
            _ => Err(self.invalid(ACTION_CONFIRM_INSTALL)),
        }
    }

    /// `Installing(v)` → `ReadyToInstall(v)`: o usuário cancelou o diálogo de senha antes de
    /// qualquer arquivo ser tocado. **Não** é falha: a pendência de reinício é preservada
    /// (ao contrário de [`UpdateState::fail`]) e nenhum `Errored` aparece.
    ///
    /// # Errors
    /// [`TransitionError`] fora de `Installing`.
    pub fn cancel_install(&mut self) -> Result<(), TransitionError> {
        match &self.status {
            UpdateStatus::Installing(version) => {
                let version = version.clone();
                self.ready = Some(version.clone());
                self.status = UpdateStatus::ReadyToInstall(version);
                Ok(())
            }
            _ => Err(self.invalid(ACTION_CANCEL_INSTALL)),
        }
    }

    /// `ReadyToInstall(v)` → repouso/`Errored`: a rodada reencontrou a mesma versão pronta, mas o
    /// arquivo do cache não pôde ser reaproveitado nem baixado de novo. A versão deixa de estar
    /// pronta ([`UpdateState::ready`] some, para a UI não apontar para um arquivo inexistente);
    /// checagem manual vira `Errored` (retorno visível) e a automática volta ao repouso em silêncio.
    /// A pendência de reinício é preservada.
    ///
    /// # Errors
    /// [`TransitionError`] fora de `ReadyToInstall`.
    pub fn fail_ready(&mut self) -> Result<(), TransitionError> {
        match &self.status {
            UpdateStatus::ReadyToInstall(_) => {
                self.ready = None;
                self.status = match self.trigger {
                    Trigger::Automatic => self.rest(),
                    Trigger::Manual => UpdateStatus::Errored,
                };
                Ok(())
            }
            _ => Err(self.invalid(ACTION_FAIL_READY)),
        }
    }

    /// `Installing(v)` → repouso: a instalação foi **recusada antes de o instalador do sistema tocar
    /// no disco** (elevação negada ou indisponível, SHA-256/Team ID divergentes na cópia
    /// privilegiada). Ao contrário de [`UpdateState::fail`], **preserva** a pendência de reinício
    /// (os arquivos instalados continuam coerentes) e, ao contrário de
    /// [`UpdateState::cancel_install`], **não** restaura a versão pronta: quem chama mostra a
    /// falha por um aviso e a próxima rodada reencontra o arquivo do cache. Nunca vira `Errored`.
    ///
    /// # Errors
    /// [`TransitionError`] fora de `Installing`.
    pub fn abort_install(&mut self) -> Result<(), TransitionError> {
        match &self.status {
            UpdateStatus::Installing(_) => {
                self.status = self.rest();
                Ok(())
            }
            _ => Err(self.invalid(ACTION_ABORT_INSTALL)),
        }
    }

    /// `Installing(v)` → `Updated(v)`; `v` passa a ser a versão pendente de reinício.
    ///
    /// # Errors
    /// [`TransitionError`] fora de `Installing`.
    pub fn installed(&mut self) -> Result<(), TransitionError> {
        match &self.status {
            UpdateStatus::Installing(version) => {
                let version = version.clone();
                self.pending = Some(version.clone());
                self.status = UpdateStatus::Updated(version);
                Ok(())
            }
            _ => Err(self.invalid(ACTION_INSTALLED)),
        }
    }

    /// Falha em `Checking`/`Downloading`/`Installing`: automática volta ao repouso em silêncio;
    /// manual vira `Errored`.
    ///
    /// Falha em `Installing` **invalida** a pendência antiga: os arquivos no disco já são uma
    /// mistura de versões e reiniciar seria inseguro, então a UI não pode oferecer "Reiniciar".
    /// Falha em `Checking`/`Downloading` não toca em disco e mantém a pendência.
    ///
    /// # Errors
    /// [`TransitionError`] se não houver operação em andamento.
    pub fn fail(&mut self) -> Result<(), TransitionError> {
        if !self.is_busy() {
            return Err(self.invalid(ACTION_FAIL));
        }
        if matches!(self.status, UpdateStatus::Installing(_)) {
            self.pending = None;
        }
        self.status = match self.trigger {
            Trigger::Automatic => self.rest(),
            Trigger::Manual => UpdateStatus::Errored,
        };
        Ok(())
    }

    /// Fim do tempo de exibição de `UpToDate` ou dispensa de `Errored` → repouso.
    ///
    /// # Errors
    /// [`TransitionError`] em outros estados.
    pub fn dismiss(&mut self) -> Result<(), TransitionError> {
        match self.status {
            UpdateStatus::UpToDate | UpdateStatus::Errored => {
                self.status = self.rest();
                Ok(())
            }
            _ => Err(self.invalid(ACTION_DISMISS)),
        }
    }

    /// Após suspensão do sistema só as fases de **rede** reiniciam: `Checking` e `Downloading`
    /// voltam ao repouso (retorna `true` para o chamador refazer a rodada); `Installing` segue.
    pub fn resume_after_suspend(&mut self) -> bool {
        if matches!(
            self.status,
            UpdateStatus::Checking | UpdateStatus::Downloading(_)
        ) {
            self.status = self.rest();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(major: u64, minor: u64) -> Version {
        Version::new(major, minor, 0)
    }

    fn checking(trigger: Trigger) -> UpdateState {
        let mut s = UpdateState::new();
        s.begin_check(trigger).expect("begin");
        s
    }

    fn installing(trigger: Trigger) -> UpdateState {
        let mut s = checking(trigger);
        s.found_update(v(0, 4)).expect("found");
        s.download_verified().expect("download");
        s
    }

    #[test]
    fn caminho_feliz_idle_ate_updated() {
        let mut s = UpdateState::new();
        assert_eq!(s.status(), &UpdateStatus::Idle);
        s.begin_check(Trigger::Automatic).expect("begin");
        assert_eq!(s.status(), &UpdateStatus::Checking);
        s.found_update(v(0, 4)).expect("found");
        assert_eq!(s.status(), &UpdateStatus::Downloading(v(0, 4)));
        s.download_verified().expect("download");
        assert_eq!(s.status(), &UpdateStatus::Installing(v(0, 4)));
        s.installed().expect("installed");
        assert_eq!(s.status(), &UpdateStatus::Updated(v(0, 4)));
        assert_eq!(s.pending(), Some(&v(0, 4)));
    }

    #[test]
    fn nao_existe_estado_baixado_mas_nao_instalado() {
        // Do `Downloading` só se vai a `Installing`; não há passo intermediário "Downloaded".
        let mut s = checking(Trigger::Automatic);
        s.found_update(v(0, 4)).expect("found");
        s.download_verified().expect("download");
        assert!(matches!(s.status(), UpdateStatus::Installing(_)));
    }

    #[test]
    fn automatica_sem_versao_nova_volta_a_idle_em_silencio() {
        let mut s = checking(Trigger::Automatic);
        s.no_update().expect("no_update");
        assert_eq!(s.status(), &UpdateStatus::Idle);
    }

    #[test]
    fn manual_sem_versao_nova_mostra_atualizado_e_depois_idle() {
        let mut s = checking(Trigger::Manual);
        s.no_update().expect("no_update");
        assert_eq!(s.status(), &UpdateStatus::UpToDate);
        s.dismiss().expect("dismiss");
        assert_eq!(s.status(), &UpdateStatus::Idle);
    }

    #[test]
    fn falha_automatica_em_qualquer_fase_volta_a_idle_em_silencio() {
        let mut s = checking(Trigger::Automatic);
        s.fail().expect("checking");
        assert_eq!(s.status(), &UpdateStatus::Idle);

        let mut s = checking(Trigger::Automatic);
        s.found_update(v(0, 4)).expect("found");
        s.fail().expect("downloading");
        assert_eq!(s.status(), &UpdateStatus::Idle);

        let mut s = installing(Trigger::Automatic);
        s.fail().expect("installing");
        assert_eq!(s.status(), &UpdateStatus::Idle);
    }

    #[test]
    fn falha_manual_em_qualquer_fase_vira_errored() {
        let mut s = checking(Trigger::Manual);
        s.fail().expect("checking");
        assert_eq!(s.status(), &UpdateStatus::Errored);

        let mut s = checking(Trigger::Manual);
        s.found_update(v(0, 4)).expect("found");
        s.fail().expect("downloading");
        assert_eq!(s.status(), &UpdateStatus::Errored);

        let mut s = installing(Trigger::Manual);
        s.fail().expect("installing");
        assert_eq!(s.status(), &UpdateStatus::Errored);
    }

    #[test]
    fn errored_pode_ser_dispensado_ou_substituido_por_nova_checagem() {
        let mut s = checking(Trigger::Manual);
        s.fail().expect("fail");
        s.dismiss().expect("dismiss");
        assert_eq!(s.status(), &UpdateStatus::Idle);

        let mut s = checking(Trigger::Manual);
        s.fail().expect("fail");
        s.begin_check(Trigger::Manual).expect("nova checagem");
        assert_eq!(s.status(), &UpdateStatus::Checking);
    }

    #[test]
    fn nao_inicia_checagem_em_operacao_em_andamento() {
        let mut s = checking(Trigger::Automatic);
        assert!(s.begin_check(Trigger::Manual).is_err());
        s.found_update(v(0, 4)).expect("found");
        assert!(s.begin_check(Trigger::Manual).is_err());
        s.download_verified().expect("download");
        assert!(s.begin_check(Trigger::Manual).is_err());
    }

    #[test]
    fn transicoes_fora_de_ordem_sao_recusadas() {
        let mut s = UpdateState::new();
        assert!(s.found_update(v(0, 4)).is_err());
        assert!(s.no_update().is_err());
        assert!(s.download_verified().is_err());
        assert!(s.installed().is_err());
        assert!(s.fail().is_err());
        assert!(s.dismiss().is_err());
        assert_eq!(
            s.status(),
            &UpdateStatus::Idle,
            "estado intacto após recusas"
        );

        let mut s = checking(Trigger::Automatic);
        assert!(s.download_verified().is_err());
        assert!(s.installed().is_err());
        assert!(s.dismiss().is_err());
    }

    #[test]
    fn checagem_continua_apos_updated_e_falha_preserva_o_reinicio() {
        let mut s = installing(Trigger::Automatic);
        s.installed().expect("installed");
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.fail().expect("falha automática");
        assert_eq!(
            s.status(),
            &UpdateStatus::Updated(v(0, 4)),
            "o botão de reiniciar não some"
        );

        s.begin_check(Trigger::Manual).expect("manual");
        s.no_update().expect("sem novidade");
        assert_eq!(s.status(), &UpdateStatus::UpToDate);
        s.dismiss().expect("dismiss");
        assert_eq!(s.status(), &UpdateStatus::Updated(v(0, 4)));
    }

    /// Estado com `0.4.0` instalada e aguardando reinício, já com nova rodada em `Checking`.
    fn with_pending(trigger: Trigger) -> UpdateState {
        let mut s = installing(Trigger::Automatic);
        s.installed().expect("installed");
        s.begin_check(trigger).expect("nova rodada");
        s
    }

    #[test]
    fn falha_ao_baixar_ou_checar_mantem_a_pendencia_antiga() {
        let mut s = with_pending(Trigger::Manual);
        s.fail().expect("checking");
        assert_eq!(s.status(), &UpdateStatus::Errored);
        assert_eq!(s.pending(), Some(&v(0, 4)));

        let mut s = with_pending(Trigger::Automatic);
        s.found_update(v(0, 5)).expect("found");
        s.fail().expect("downloading");
        assert_eq!(s.status(), &UpdateStatus::Updated(v(0, 4)));
        assert_eq!(s.pending(), Some(&v(0, 4)));
    }

    #[test]
    fn falha_ao_instalar_versao_nova_invalida_a_pendencia_antiga() {
        // Os arquivos viraram uma mistura 0.4.0/0.5.0: reiniciar seria inseguro.
        let mut s = with_pending(Trigger::Automatic);
        s.found_update(v(0, 5)).expect("found");
        s.download_verified().expect("download");
        s.fail().expect("installing");
        assert_eq!(s.status(), &UpdateStatus::Idle, "sem botão de reiniciar");
        assert_eq!(s.pending(), None);

        let mut s = with_pending(Trigger::Manual);
        s.found_update(v(0, 5)).expect("found");
        s.download_verified().expect("download");
        s.fail().expect("installing");
        assert_eq!(s.status(), &UpdateStatus::Errored);
        assert_eq!(s.pending(), None);
        s.dismiss().expect("dismiss");
        assert_eq!(
            s.status(),
            &UpdateStatus::Idle,
            "dispensar não ressuscita a pendência"
        );
    }

    #[test]
    fn instalacao_pendente_na_abertura_vai_direto_a_updated() {
        let mut s = UpdateState::new();
        s.restore_pending(v(0, 4)).expect("restore");
        assert_eq!(s.status(), &UpdateStatus::Updated(v(0, 4)));
        assert_eq!(s.pending(), Some(&v(0, 4)));
    }

    #[test]
    fn restaurar_pendencia_durante_operacao_e_recusado() {
        let mut s = checking(Trigger::Automatic);
        assert!(s.restore_pending(v(0, 4)).is_err());
    }

    #[test]
    fn suspensao_de_checagem_manual_vai_ao_repouso_e_preserva_o_gatilho() {
        let mut s = checking(Trigger::Manual);
        assert!(s.resume_after_suspend());
        assert_eq!(s.status(), &UpdateStatus::Idle, "sem Errored");
        assert_eq!(s.trigger(), Trigger::Manual, "chamador decide se refaz");
    }

    #[test]
    fn suspensao_reinicia_so_as_fases_de_rede() {
        let mut s = checking(Trigger::Automatic);
        assert!(s.resume_after_suspend());
        assert_eq!(s.status(), &UpdateStatus::Idle);

        let mut s = checking(Trigger::Automatic);
        s.found_update(v(0, 4)).expect("found");
        assert!(s.resume_after_suspend());
        assert_eq!(s.status(), &UpdateStatus::Idle);

        let mut s = installing(Trigger::Automatic);
        assert!(!s.resume_after_suspend());
        assert_eq!(s.status(), &UpdateStatus::Installing(v(0, 4)));
    }

    // --- ReadyToInstall (instalação com confirmação do usuário, macOS `.pkg`) -------------------

    /// `Downloading(versão)`, vindo de uma checagem.
    fn downloading(trigger: Trigger, version: Version) -> UpdateState {
        let mut s = checking(trigger);
        s.found_update(version).expect("found");
        s
    }

    /// Versão baixada e verificada, à espera do clique do usuário.
    fn ready(trigger: Trigger, version: Version) -> UpdateState {
        let mut s = downloading(trigger, version);
        s.download_verified_needs_confirmation().expect("download");
        s
    }

    #[test]
    fn caminho_com_confirmacao_vai_a_ready_e_so_instala_depois_do_clique() {
        let mut s = downloading(Trigger::Automatic, v(0, 5));
        s.download_verified_needs_confirmation().expect("download");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
        assert_eq!(s.ready(), Some(&v(0, 5)));
        s.confirm_install().expect("confirm");
        assert_eq!(s.status(), &UpdateStatus::Installing(v(0, 5)));
        s.installed().expect("installed");
        assert_eq!(s.status(), &UpdateStatus::Updated(v(0, 5)));
        assert_eq!(s.pending(), Some(&v(0, 5)));
        assert_eq!(s.ready(), None, "instalada: nada mais a confirmar");
    }

    #[test]
    fn fluxo_sem_confirmacao_continua_indo_direto_a_installing() {
        let mut s = downloading(Trigger::Automatic, v(0, 5));
        s.download_verified().expect("download");
        assert_eq!(s.status(), &UpdateStatus::Installing(v(0, 5)));
        assert_eq!(s.ready(), None);
    }

    #[test]
    fn ready_nao_conta_como_ocupado() {
        let s = ready(Trigger::Automatic, v(0, 5));
        assert!(!s.is_busy());
    }

    #[test]
    fn begin_check_e_permitido_em_ready_e_o_repouso_volta_a_ready() {
        // Sem novidade (automática), com falha automática e com falha manual dispensada.
        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        assert_eq!(s.status(), &UpdateStatus::Checking);
        s.no_update().expect("sem novidade");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));

        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.fail().expect("falha");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));

        s.begin_check(Trigger::Manual).expect("manual");
        s.fail().expect("falha manual");
        assert_eq!(s.status(), &UpdateStatus::Errored);
        s.dismiss().expect("dismiss");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));

        s.begin_check(Trigger::Manual).expect("manual");
        s.no_update().expect("sem novidade");
        assert_eq!(s.status(), &UpdateStatus::UpToDate);
        s.dismiss().expect("dismiss");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
    }

    #[test]
    fn mesma_versao_encontrada_depois_mantem_ready_sem_baixar_de_novo() {
        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.found_update(v(0, 5)).expect("mesma versão");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
        assert!(!s.is_busy());
    }

    #[test]
    fn versao_maior_encontrada_depois_substitui_ready() {
        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.found_update(v(0, 6)).expect("maior");
        assert_eq!(s.status(), &UpdateStatus::Downloading(v(0, 6)));
        assert_eq!(s.ready(), Some(&v(0, 5)), "a antiga vale até a nova chegar");
        s.download_verified_needs_confirmation().expect("download");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 6)));
        assert_eq!(s.ready(), Some(&v(0, 6)));
    }

    #[test]
    fn falha_ao_baixar_a_versao_maior_mantem_a_ready_antiga() {
        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.found_update(v(0, 6)).expect("maior");
        s.fail().expect("downloading");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
    }

    #[test]
    fn cancelar_a_instalacao_volta_a_ready_sem_mexer_na_pendencia() {
        // 0.4.0 já instalada aguardando reinício; 0.5.0 pronta; o usuário cancela a senha.
        let mut s = installing(Trigger::Automatic);
        s.installed().expect("0.4.0 instalada");
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.found_update(v(0, 5)).expect("found");
        s.download_verified_needs_confirmation().expect("download");
        s.confirm_install().expect("confirm");
        assert_eq!(s.status(), &UpdateStatus::Installing(v(0, 5)));

        s.cancel_install().expect("cancelada");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
        assert_eq!(
            s.pending(),
            Some(&v(0, 4)),
            "cancelar não apaga a pendência"
        );
        assert_eq!(s.ready(), Some(&v(0, 5)));
        assert!(!s.is_busy());
    }

    #[test]
    fn cancelar_a_instalacao_nao_vira_errored_nem_em_checagem_manual() {
        let mut s = ready(Trigger::Manual, v(0, 5));
        s.confirm_install().expect("confirm");
        s.cancel_install().expect("cancelada");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
        assert_eq!(s.pending(), None);
    }

    #[test]
    fn falha_real_ao_instalar_continua_invalidando_a_pendencia() {
        // Só o cancelamento preserva a pendência; falha do instalador segue a regra antiga.
        let mut s = installing(Trigger::Automatic);
        s.installed().expect("0.4.0 instalada");
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.found_update(v(0, 5)).expect("found");
        s.download_verified_needs_confirmation().expect("download");
        s.confirm_install().expect("confirm");
        s.fail().expect("falha");
        assert_eq!(s.pending(), None);
        assert_eq!(s.status(), &UpdateStatus::Idle);
        assert_eq!(
            s.ready(),
            None,
            "a próxima rodada reencontra o arquivo do cache"
        );
    }

    #[test]
    fn falha_da_versao_pronta_limpa_ready_e_so_a_manual_vira_errored() {
        // mesma versão achada de novo (volta direto a `ReadyToInstall`), mas o arquivo do cache
        // não pôde ser reaproveitado nem baixado
        let mut s = ready(Trigger::Manual, v(0, 5));
        s.begin_check(Trigger::Manual).expect("manual");
        s.found_update(v(0, 5)).expect("mesma versão");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
        s.fail_ready().expect("falha da pronta");
        assert_eq!(s.status(), &UpdateStatus::Errored);
        assert_eq!(s.ready(), None);
        s.dismiss().expect("dispensa");
        assert_eq!(s.status(), &UpdateStatus::Idle);

        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.begin_check(Trigger::Automatic).expect("auto");
        s.found_update(v(0, 5)).expect("mesma versão");
        s.fail_ready().expect("falha da pronta");
        assert_eq!(s.status(), &UpdateStatus::Idle, "automática é silenciosa");
        assert_eq!(s.ready(), None);
    }

    #[test]
    fn falha_da_versao_pronta_preserva_a_pendencia() {
        let mut s = installing(Trigger::Automatic);
        s.installed().expect("0.4.0 instalada");
        s.begin_check(Trigger::Automatic).expect("auto");
        s.found_update(v(0, 5)).expect("found");
        s.download_verified_needs_confirmation().expect("ready");
        s.begin_check(Trigger::Automatic).expect("auto");
        s.found_update(v(0, 5)).expect("mesma versão");
        s.fail_ready().expect("falha");
        assert_eq!(s.status(), &UpdateStatus::Updated(v(0, 4)));
        assert_eq!(s.pending(), Some(&v(0, 4)));
    }

    #[test]
    fn fail_ready_so_vale_em_ready_to_install() {
        let mut s = UpdateState::new();
        assert!(s.fail_ready().is_err());
        let mut s = checking(Trigger::Automatic);
        assert!(s.fail_ready().is_err());
        let mut s = installing(Trigger::Automatic);
        assert!(s.fail_ready().is_err());
    }

    #[test]
    fn abortar_a_instalacao_preserva_a_pendencia_e_nao_restaura_ready() {
        // 0.4.0 instalada aguardando reinício; 0.5.0 confirmada; a elevação falhou antes de o
        // instalador do sistema tocar no disco (MDM, SHA divergente, `osascript` indisponível)
        let mut s = installing(Trigger::Automatic);
        s.installed().expect("0.4.0 instalada");
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.found_update(v(0, 5)).expect("found");
        s.download_verified_needs_confirmation().expect("download");
        s.confirm_install().expect("confirm");

        s.abort_install().expect("abortada");

        assert_eq!(s.pending(), Some(&v(0, 4)), "o disco não foi tocado");
        assert_eq!(s.status(), &UpdateStatus::Updated(v(0, 4)));
        assert_eq!(
            s.ready(),
            None,
            "sem restaurar a pronta (diferente de cancelar)"
        );
        assert!(!s.is_busy());
    }

    #[test]
    fn abortar_nao_vira_errored_nem_em_checagem_manual() {
        let mut s = ready(Trigger::Manual, v(0, 5));
        s.confirm_install().expect("confirm");
        s.abort_install().expect("abortada");
        assert_eq!(s.status(), &UpdateStatus::Idle);
        assert_eq!(s.ready(), None);
    }

    #[test]
    fn abortar_fora_de_installing_e_recusado() {
        let mut s = UpdateState::new();
        assert!(s.abort_install().is_err());
        let mut s = ready(Trigger::Automatic, v(0, 5));
        assert!(
            s.abort_install().is_err(),
            "ready não é instalação em andamento"
        );
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
        let mut s = checking(Trigger::Automatic);
        assert!(s.abort_install().is_err());
    }

    #[test]
    fn falha_apos_o_instalador_tocar_no_disco_continua_apagando_a_pendencia() {
        // contraste: `fail()` (exit 12, versão inalterada) segue invalidando a pendência
        let mut s = installing(Trigger::Automatic);
        s.installed().expect("0.4.0 instalada");
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.found_update(v(0, 5)).expect("found");
        s.download_verified_needs_confirmation().expect("download");
        s.confirm_install().expect("confirm");
        s.fail().expect("falha");
        assert_eq!(s.pending(), None);
    }

    #[test]
    fn ready_convive_com_pendencia_sem_apaga_la() {
        let mut s = installing(Trigger::Automatic);
        s.installed().expect("0.4.0 instalada");
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        s.found_update(v(0, 5)).expect("found");
        s.download_verified_needs_confirmation().expect("download");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
        assert_eq!(s.pending(), Some(&v(0, 4)));
    }

    #[test]
    fn restaurar_pendencia_com_ready_mantem_ready_visivel() {
        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.restore_pending(v(0, 4)).expect("restore");
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
        assert_eq!(s.pending(), Some(&v(0, 4)));
    }

    #[test]
    fn suspensao_de_checagem_com_ready_volta_a_ready() {
        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.begin_check(Trigger::Automatic).expect("nova rodada");
        assert!(s.resume_after_suspend());
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));
    }

    #[test]
    fn transicoes_de_confirmacao_fora_de_ordem_sao_recusadas() {
        let mut s = UpdateState::new();
        assert!(s.download_verified_needs_confirmation().is_err());
        assert!(s.confirm_install().is_err());
        assert!(s.cancel_install().is_err());

        let mut s = checking(Trigger::Automatic);
        assert!(s.download_verified_needs_confirmation().is_err());
        assert!(s.confirm_install().is_err());
        assert!(s.cancel_install().is_err());

        let mut s = ready(Trigger::Automatic, v(0, 5));
        assert!(
            s.cancel_install().is_err(),
            "só se cancela o que foi confirmado"
        );
        assert!(s.fail().is_err(), "ready não é operação em andamento");
        assert!(s.dismiss().is_err(), "ready não se dispensa");
        assert!(s.installed().is_err());
        assert!(s.download_verified().is_err());
        assert_eq!(s.status(), &UpdateStatus::ReadyToInstall(v(0, 5)));

        let mut s = installing(Trigger::Automatic);
        assert!(s.confirm_install().is_err());
        assert!(s.download_verified_needs_confirmation().is_err());
    }

    #[test]
    fn confirmar_duas_vezes_e_recusado() {
        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.confirm_install().expect("confirm");
        assert!(s.confirm_install().is_err());
    }

    #[test]
    fn suspensao_durante_installing_confirmado_nao_reinicia() {
        let mut s = ready(Trigger::Automatic, v(0, 5));
        s.confirm_install().expect("confirm");
        assert!(!s.resume_after_suspend());
        assert_eq!(s.status(), &UpdateStatus::Installing(v(0, 5)));
    }
}
