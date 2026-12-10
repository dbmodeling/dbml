//! `CryptoProvider` do `str0m` com prazo de handshake DTLS alongado para a sala direta.
//!
//! Adaptado de `str0m-rust-crypto` 0.7.0 (`src/dtls.rs`), <https://github.com/algesten/str0m>,
//! licença MIT OR Apache-2.0. A única diferença de comportamento é
//! [`RTC_DTLS_HANDSHAKE_TIMEOUT_MS`] no `dimpl::Config`.
//!
//! Por quê: o `dimpl` 0.9.0 arma o prazo do handshake (40 s por padrão) a partir do último
//! instante que recebeu. No convidado da sala direta (servidor DTLS, passivo) o `str0m` só
//! repassa o relógio ao criar a resposta; o `ClientHello` do Host chega minutos depois (troca
//! manual do código), e o prazo já nasce vencido (`DTLS error: timeout: connect`). Os demais
//! provedores (SRTP, SHA-1/HMAC, SHA-256) seguem os padrões do `str0m`.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use str0m::config::CryptoProvider;
use str0m::crypto::CryptoError;
use str0m::crypto::dtls::{
    DtlsCert, DtlsImplError, DtlsInstance, DtlsOutput, DtlsProvider, DtlsVersion, ProtocolVersion,
};

use crate::constants::RTC_DTLS_HANDSHAKE_TIMEOUT_MS;

/// Provedor compartilhado por todos os `Rtc` do crate (criado uma vez).
pub(crate) fn crypto_provider() -> Arc<CryptoProvider> {
    static DTLS: LongHandshakeDtlsProvider = LongHandshakeDtlsProvider;
    static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    Arc::clone(PROVIDER.get_or_init(|| {
        Arc::new(CryptoProvider {
            dtls_provider: &DTLS,
            ..str0m::crypto::from_feature_flags()
        })
    }))
}

/// `DtlsProvider` do `dimpl` (`RustCrypto`) com prazo de handshake [`RTC_DTLS_HANDSHAKE_TIMEOUT_MS`].
#[derive(Debug)]
struct LongHandshakeDtlsProvider;

impl DtlsProvider for LongHandshakeDtlsProvider {
    fn generate_certificate(&self) -> Option<DtlsCert> {
        dimpl::certificate::generate_self_signed_certificate()
            .ok()
            .map(|cert| DtlsCert {
                certificate: cert.certificate,
                private_key: cert.private_key,
            })
    }

    fn new_dtls(
        &self,
        cert: &DtlsCert,
        now: Instant,
        dtls_version: DtlsVersion,
        mtu: Option<usize>,
    ) -> Result<Box<dyn DtlsInstance>, CryptoError> {
        let dimpl_cert = dimpl::DtlsCertificate {
            certificate: cert.certificate.clone(),
            private_key: cert.private_key.clone(),
        };
        // O ICE já comprova a rota de volta antes do DTLS: o cookie do servidor é redundante.
        let mut builder = dimpl::Config::builder()
            .use_server_cookie(false)
            .handshake_timeout(Duration::from_millis(RTC_DTLS_HANDSHAKE_TIMEOUT_MS));
        if let Some(mtu) = mtu {
            builder = builder.mtu(mtu);
        }
        let config = Arc::new(
            builder
                .build()
                .map_err(|e| CryptoError::Other(format!("dimpl config: {e}")))?,
        );
        let dtls = match dtls_version {
            DtlsVersion::Dtls12 => dimpl::Dtls::new_12(config, dimpl_cert, now),
            DtlsVersion::Dtls13 => dimpl::Dtls::new_13(config, dimpl_cert, now),
            DtlsVersion::Auto => dimpl::Dtls::new_auto(config, dimpl_cert, now),
            _ => {
                return Err(CryptoError::Other(format!(
                    "versão DTLS não suportada: {dtls_version}"
                )));
            }
        };
        Ok(Box::new(DimplInstance { dtls }))
    }
}

/// Repassa [`DtlsInstance`] para `dimpl::Dtls`.
struct DimplInstance {
    dtls: dimpl::Dtls,
}

impl std::fmt::Debug for DimplInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DimplInstance").finish()
    }
}

impl DtlsInstance for DimplInstance {
    fn set_active(&mut self, active: bool) {
        self.dtls.set_active(active);
    }

    fn handle_packet(&mut self, packet: &[u8]) -> Result<(), DtlsImplError> {
        self.dtls.handle_packet(packet)
    }

    fn poll_output<'a>(&mut self, buf: &'a mut [u8]) -> DtlsOutput<'a> {
        self.dtls.poll_output(buf)
    }

    fn handle_timeout(&mut self, now: Instant) -> Result<(), DtlsImplError> {
        self.dtls.handle_timeout(now)
    }

    fn send_application_data(&mut self, data: &[u8]) -> Result<usize, DtlsImplError> {
        self.dtls.send_application_data(data)
    }

    fn is_active(&self) -> bool {
        self.dtls.is_active()
    }

    fn protocol_version(&self) -> Option<ProtocolVersion> {
        self.dtls.protocol_version()
    }

    fn is_closing(&self) -> bool {
        self.dtls.is_closing()
    }

    fn is_closed(&self) -> bool {
        self.dtls.is_closed()
    }

    fn close(&mut self) -> Result<(), DtlsImplError> {
        self.dtls.close()
    }
}
