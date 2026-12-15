//! Encerramento do filho `osascript` quando o app fecha com o diálogo de senha aberto.
//!
//! O instalador bloqueia esperando o `osascript` (que espera a senha). Se o controlador for
//! descartado (o app está saindo) nesse meio tempo, [`AbortHandle::abort`] mata o filho e qualquer
//! filho que tentar se registrar depois é morto na hora. **Isso só impede a instalação se o diálogo
//! de senha ainda estiver aberto**: depois que o usuário digita a senha, o `sh` do `root` já foi
//! iniciado pelo sistema, não é filho do app, e **continua** até o fim mesmo sem o `osascript`
//! (a conferência pós-instalação, nesse caso, não acontece). O `Child` fica guardado aqui, e não
//! só o pid, para o `kill` nunca atingir um pid reaproveitado.

#[cfg(any(target_os = "macos", all(test, unix)))]
use std::io;
use std::process::Child;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Debug, Default)]
struct AbortState {
    /// Filho em execução (já sem os canos, que quem executa lê por conta própria).
    child: Option<Child>,
    /// Pedido de encerramento: vale para sempre (o app está saindo).
    aborted: bool,
}

/// Alça compartilhada entre quem executa o filho e quem pode abortá-lo.
#[derive(Debug, Default, Clone)]
pub struct AbortHandle(Arc<Mutex<AbortState>>);

impl AbortHandle {
    fn state(&self) -> MutexGuard<'_, AbortState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// O encerramento já foi pedido?
    #[must_use]
    pub fn is_aborted(&self) -> bool {
        self.state().aborted
    }

    /// Guarda o filho recém-iniciado. Se o aborto já foi pedido, o filho é morto e recolhido aqui
    /// mesmo e o resultado é `Err(Interrupted)`.
    ///
    /// # Errors
    /// [`io::ErrorKind::Interrupted`] se o encerramento já foi pedido.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub fn adopt(&self, mut child: Child) -> io::Result<()> {
        let mut state = self.state();
        if state.aborted {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        state.child = Some(child);
        Ok(())
    }

    /// Recolhe o filho adotado depois de ele fechar os canos e devolve o status de saída.
    ///
    /// # Errors
    /// [`io::ErrorKind::Interrupted`] se o filho foi morto por [`AbortHandle::abort`].
    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub fn finish(&self) -> io::Result<std::process::ExitStatus> {
        // Sem segurar a trava durante o `wait`: o filho já fechou os canos, então termina logo,
        // e um `abort` concorrente só precisa achar o `Child` ainda guardado.
        let child = self.state().child.take();
        let Some(mut child) = child else {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        };
        let status = child.wait()?;
        if self.is_aborted() {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        Ok(status)
    }

    /// Pede o encerramento: marca o aborto e mata o filho em execução, se houver.
    pub fn abort(&self) {
        let mut state = self.state();
        state.aborted = true;
        if let Some(mut child) = state.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(all(test, unix))]
#[allow(
    clippy::expect_used,
    reason = "ajudantes de teste: falha de preparação deve derrubar o teste"
)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    const SLEEP_BIN: &str = "/bin/sleep";
    const SLEEP_SECS: &str = "30";
    const QUICK: Duration = Duration::from_secs(10);

    fn sleeper() -> Child {
        Command::new(SLEEP_BIN)
            .arg(SLEEP_SECS)
            .stdin(Stdio::null())
            .spawn()
            .expect("sleep")
    }

    #[test]
    fn abortar_mata_o_filho_em_execucao() {
        let handle = AbortHandle::default();
        handle.adopt(sleeper()).expect("adotado");
        let started = Instant::now();
        handle.abort();
        assert!(handle.is_aborted());
        let error = handle.finish().expect_err("o filho foi morto");
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(started.elapsed() < QUICK);
    }

    #[test]
    fn filho_que_chega_depois_do_aborto_e_morto_na_hora() {
        let handle = AbortHandle::default();
        handle.abort();
        let error = handle.adopt(sleeper()).expect_err("recusado");
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn sem_aborto_o_status_do_filho_chega_inteiro() {
        let handle = AbortHandle::default();
        let child = Command::new("/usr/bin/true").spawn().expect("true");
        handle.adopt(child).expect("adotado");
        assert!(handle.finish().expect("status").success());
        assert!(!handle.is_aborted());
    }

    #[test]
    fn abortar_sem_filho_so_marca() {
        let handle = AbortHandle::default();
        handle.abort();
        assert!(handle.is_aborted());
    }
}
