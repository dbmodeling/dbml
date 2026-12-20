//! Início do agente no Windows dentro de um Job Object.
//!
//! O SDK só mata o processo filho direto: com `npx` (`cmd.exe` → `node` → adaptador → CLI) os
//! netos ficariam rodando. Aqui o processo entra num Job Object com `KILL_ON_JOB_CLOSE`, e fechar o
//! job (Disconnect, troca de agente, tarefa abortada, queda do app) encerra a árvore inteira.
//!
//! shortcut: o processo entra no job logo depois do `spawn`, não suspenso; um neto criado nessa
//! janela de microssegundos escaparia. Migrar para `CREATE_SUSPENDED` se isso aparecer na prática.

use std::io;
use std::os::windows::io::RawHandle;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use agent_client_protocol::{AcpAgentConfig, Agent, ByteStreams, Client, ConnectTo, Error};
use tokio::io::AsyncReadExt as _;
use tokio::process::{Child, ChildStderr, Command};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::constants::{SHUTDOWN_GRACE_TIMEOUT, STDERR_READ_CHUNK_BYTES, STDERR_TAIL_BYTES};

/// Job Object que mata os processos dentro dele quando o último handle fecha.
struct Job(HANDLE);

// SAFETY: um handle de job é só um número do kernel; qualquer thread pode usá-lo e fechá-lo.
unsafe impl Send for Job {}

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: sem atributos de segurança nem nome; o retorno nulo é tratado abaixo.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Self(handle);
        // SAFETY: estrutura de só números, para a qual zero é um valor válido.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|_| io::Error::other("tamanho do job fora do intervalo"))?;
        // SAFETY: `info` vive até o fim da chamada e `size` é o tamanho exato dela.
        let ok = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                size,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn assign(&self, process: RawHandle) -> io::Result<()> {
        // SAFETY: `process` é o handle de um filho ainda vivo, cedido pelo `tokio`.
        if unsafe { AssignProcessToJobObject(self.0, process) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: o handle foi criado em `new` e só é fechado aqui.
        unsafe { CloseHandle(self.0) };
    }
}

/// Transporte do agente: inicia o processo de `config` dentro de um [`Job`] e fala ACP no stdio.
pub(super) struct JobAgent {
    config: AcpAgentConfig,
}

impl JobAgent {
    pub(super) fn new(config: AcpAgentConfig) -> Self {
        Self { config }
    }

    fn spawn(&self) -> io::Result<Child> {
        Command::new(self.config.command())
            .args(self.config.arguments())
            .envs(self.config.environment())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .kill_on_drop(true)
            .spawn()
    }
}

/// Guarda o final do stderr do agente, para o erro quando ele morre antes do handshake.
async fn collect_stderr_tail(mut stderr: ChildStderr, tail: Arc<Mutex<Vec<u8>>>) {
    let mut chunk = [0_u8; STDERR_READ_CHUNK_BYTES];
    while let Ok(read) = stderr.read(&mut chunk).await {
        if read == 0 {
            break;
        }
        if let Ok(mut bytes) = tail.lock() {
            bytes.extend_from_slice(&chunk[..read]);
            let excess = bytes.len().saturating_sub(STDERR_TAIL_BYTES);
            bytes.drain(..excess);
        }
    }
}

fn internal(message: String) -> Error {
    Error::internal_error().data(message)
}

impl ConnectTo<Client> for JobAgent {
    async fn connect_to(self, client: impl ConnectTo<Agent>) -> Result<(), Error> {
        let mut child = self.spawn().map_err(|err| internal(err.to_string()))?;
        let job = Job::new()
            .and_then(|job| {
                let process = child
                    .raw_handle()
                    .ok_or_else(|| io::Error::other("o agente terminou antes de entrar no job"))?;
                job.assign(process)?;
                Ok(job)
            })
            .inspect_err(|err| tracing::warn!(%err, "agente fora do Job Object"))
            .ok();
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(internal(
                "não foi possível abrir o stdio do agente".to_owned(),
            ));
        };
        let tail = Arc::new(Mutex::new(Vec::new()));
        let stderr_task = tokio::spawn(collect_stderr_tail(stderr, Arc::clone(&tail)));

        let streams = ByteStreams::new(stdin.compat_write(), stdout.compat());
        let protocol = ConnectTo::<Client>::connect_to(streams, client);
        tokio::pin!(protocol);
        tokio::select! {
            result = &mut protocol => {
                // O transporte fechou o stdin: o agente tem um prazo para sair sozinho; depois o
                // job (ao sair desta função) leva o que sobrar.
                let _ = tokio::time::timeout(SHUTDOWN_GRACE_TIMEOUT, child.wait()).await;
                drop(job);
                stderr_task.abort();
                result
            }
            status = child.wait() => {
                // Fecha o job antes de ler o stderr: um neto vivo seguraria o pipe aberto.
                drop(job);
                let _ = tokio::time::timeout(SHUTDOWN_GRACE_TIMEOUT, stderr_task).await;
                let status = status.map_err(|err| internal(err.to_string()))?;
                if status.success() {
                    // Saída limpa: o transporte vê o EOF e termina por conta própria.
                    return tokio::time::timeout(SHUTDOWN_GRACE_TIMEOUT, &mut protocol)
                        .await
                        .unwrap_or(Ok(()));
                }
                let stderr = tail
                    .lock()
                    .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
                    .unwrap_or_default();
                Err(internal(if stderr.is_empty() {
                    format!("Process exited with {status}")
                } else {
                    format!("Process exited with {status}: {stderr}")
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command as StdCommand;
    use std::time::{Duration, Instant};

    use super::super::*;

    /// Quantos processos têm `marker` na linha de comando (consulta via PowerShell/CIM).
    fn processes_with(marker: &str) -> usize {
        let query = format!(
            "(Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -like '*{marker}*' \
             -and $_.ProcessId -ne $PID }} | Measure-Object).Count"
        );
        let out = StdCommand::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &query])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .unwrap_or(0)
    }

    /// Repete `check` até dar `true` ou estourar `limit`.
    fn eventually(limit: Duration, mut check: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if check() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn disconnect_kills_the_whole_process_tree_of_a_cmd_agent() {
        let dir = tempfile::tempdir().unwrap();
        let marker = format!("dbm-tree-{}", std::process::id());
        // O `.cmd` inicia um neto de longa duração (`cmd /c ping`, com o marcador na linha de comando).
        let script = format!(
            "@echo off\r\nstart \"\" /b cmd /c \"ping -n 120 127.0.0.1 >nul & rem {marker}\"\r\nping -n 120 127.0.0.1 >nul\r\n"
        );
        let agent = dir.path().join("agent.cmd");
        std::fs::write(&agent, script).unwrap();
        let profile = AgentProfile {
            command: agent.display().to_string(),
            ..AgentProfile::default()
        };

        let (handle, mut events) =
            spawn_acp_session(&profile, dir.path(), Arc::new(DiskFileHooks), None).unwrap();
        let started = tokio::task::spawn_blocking({
            let marker = marker.clone();
            // 60s: no runner windows-latest, iniciar o PowerShell + consulta CIM já passou de 15s.
            move || eventually(Duration::from_secs(60), || processes_with(&marker) > 0)
        })
        .await
        .unwrap();
        assert!(started, "o neto do .cmd não chegou a iniciar");

        handle.send(AgentCommand::Disconnect).await.unwrap();
        while let Some(event) = events.recv().await {
            if matches!(
                event,
                AgentEvent::StateChanged {
                    state: ConnectionState::Disconnected,
                    ..
                }
            ) {
                break;
            }
        }
        let gone = tokio::task::spawn_blocking(move || {
            eventually(Duration::from_secs(10), || processes_with(&marker) == 0)
        })
        .await
        .unwrap();
        assert!(
            gone,
            "o neto do .cmd continuou rodando depois do Disconnect"
        );
    }
}
