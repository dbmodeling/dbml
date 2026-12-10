//! Retentativas automáticas da sala direta, sem nova troca manual de convite/resposta.
//!
//! Cada lado guarda o material já trocado (certificado DTLS local, credenciais ICE locais e as
//! do par, fingerprint e candidatos do par) e, quando o link cai sem conserto pelo ICE restart
//! dentro do `DataChannel`, **recria o `Rtc`** com o mesmo certificado
//! (`RtcConfig::set_dtls_cert`) e as mesmas credenciais ICE (`RtcConfig::set_local_ice_credentials`).
//! Como o fingerprint e o `ufrag`/`pwd` anunciados no SDP continuam válidos, o par aceita as
//! checagens do `Rtc` novo sem sinalização nenhuma. A negociação vem pela `DirectApi` do `str0m`
//! (papéis ICE e DTLS iguais aos originais; o Host — controlador — recria os canais).
//!
//! Os candidatos locais são os mais recentes (o adaptador recoleta o STUN ao ver
//! [`super::DirectEvent::Reconnecting`]); os remotos são os do SDP trocado, e um endereço novo do
//! par vira candidato `prflx` assim que a primeira checagem dele chega.

use std::time::{Duration, Instant};

use collab::PeerRole;
use str0m::change::SdpOffer;
use str0m::crypto::Fingerprint;
use str0m::crypto::dtls::DtlsCert;
use str0m::ice::IceCreds;
use str0m::{Candidate, Rtc};

use crate::constants::{DIRECT_RECONNECT_ATTEMPT_WINDOW_MS, DIRECT_RECONNECT_BACKOFF_MS};
use crate::error::CollabRtcError;
use crate::rtc_util::{
    add_local_candidates, build_rtc_config, presence_channel_config, sync_channel_config,
};

use super::LocalCandidates;

/// Credenciais, fingerprint e candidatos do par lidos de um SDP já trocado.
pub(super) struct RemoteMaterial {
    pub creds: IceCreds,
    pub fingerprint: Fingerprint,
    pub candidates: Vec<Candidate>,
}

/// Lê o material do par de um SDP (offer ou answer: o `str0m` usa o mesmo analisador).
pub(super) fn remote_material(sdp: &str) -> Option<RemoteMaterial> {
    let parsed = SdpOffer::from_sdp_string(sdp).ok()?;
    let line = parsed.media_lines.first()?;
    let creds = line.ice_creds().or_else(|| parsed.session.ice_creds())?;
    let fingerprint = line
        .fingerprint()
        .or_else(|| parsed.session.fingerprint())?;
    let candidates = line
        .ice_candidates()
        .chain(parsed.session.ice_candidates())
        .cloned()
        .collect();
    Some(RemoteMaterial {
        creds,
        fingerprint,
        candidates,
    })
}

/// Tudo que um lado precisa para recriar o `Rtc` de um link sem falar com o par.
#[derive(Clone)]
pub(super) struct ReconnectPlan {
    pub cert: DtlsCert,
    pub local_creds: IceCreds,
    pub remote_creds: IceCreds,
    pub remote_fingerprint: Fingerprint,
    pub remote_candidates: Vec<Candidate>,
    /// Host = controlador do ICE (nomeia o par de candidatos).
    pub controlling: bool,
    /// Cliente DTLS (e SCTP) — o mesmo papel da negociação original.
    pub dtls_active: bool,
    /// O Host recria os canais `sync` e `presence` (DCEP); o convidado os recebe.
    pub opens_channels: bool,
    /// Papel do `Reassembler` ao recriar (o Host o redefine depois da nova admissão).
    pub role: PeerRole,
    /// O convidado já nasce com o "primeiro frame visto"; o Host exige um `ClientHello` novo.
    pub first_frame_seen: bool,
    /// Limite das tentativas **antes** da primeira abertura (TTL do convite); `None` depois de
    /// aberto.
    pub pre_open_limit: Option<Instant>,
}

impl ReconnectPlan {
    /// Atualiza as credenciais depois de um ICE restart dentro do `DataChannel`.
    pub(super) fn refresh_after_restart(
        &mut self,
        local: IceCreds,
        remote: Option<RemoteMaterial>,
    ) {
        self.local_creds = local;
        if let Some(remote) = remote {
            self.remote_creds = remote.creds;
            self.remote_fingerprint = remote.fingerprint;
            for cand in remote.candidates {
                if !self.remote_candidates.contains(&cand) {
                    self.remote_candidates.push(cand);
                }
            }
        }
    }

    /// Recria o `Rtc` com o mesmo certificado e as mesmas credenciais ICE.
    pub(super) fn rebuild(
        &self,
        local: &LocalCandidates,
        now: Instant,
    ) -> Result<Rtc, CollabRtcError> {
        let mut rtc = build_rtc_config()
            .set_dtls_cert(self.cert.clone())
            .set_local_ice_credentials(self.local_creds.clone())
            .build(now);
        add_local_candidates(&mut rtc, &local.host, &local.srflx);
        for cand in &self.remote_candidates {
            rtc.add_remote_candidate(cand.clone());
        }
        let mut api = rtc.direct_api();
        api.set_ice_controlling(self.controlling);
        api.set_remote_ice_credentials(self.remote_creds.clone());
        api.set_remote_fingerprint(self.remote_fingerprint.clone());
        api.start_dtls(self.dtls_active)?;
        api.start_sctp(self.dtls_active);
        if self.opens_channels {
            api.create_data_channel(sync_channel_config());
            api.create_data_channel(presence_channel_config());
        }
        // Sem um primeiro `Timeout`, o `Rtc` recém-criado não agenda as checagens ICE (o lado
        // controlado ficaria mudo esperando o par).
        rtc.handle_input(str0m::Input::Timeout(now))?;
        Ok(rtc)
    }
}

/// Espera antes da tentativa `attempt` (1-based).
pub(super) fn backoff(attempt: u32) -> Duration {
    let idx = usize::try_from(attempt.saturating_sub(1)).unwrap_or(usize::MAX);
    let ms = DIRECT_RECONNECT_BACKOFF_MS
        .get(idx)
        .or(DIRECT_RECONNECT_BACKOFF_MS.last())
        .copied()
        .unwrap_or_default();
    Duration::from_millis(ms)
}

/// Janela de uma tentativa recriada para abrir os canais.
pub(super) fn attempt_window() -> Duration {
    Duration::from_millis(DIRECT_RECONNECT_ATTEMPT_WINDOW_MS)
}

/// Retentativa agendada (o `Rtc` antigo já foi descartado sem `close()`).
pub(super) struct PendingReconnect {
    pub plan: ReconnectPlan,
    /// Número desta tentativa (1-based).
    pub attempt: u32,
    pub at: Instant,
}
