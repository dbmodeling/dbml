//! Relançamento do app depois de uma atualização (macOS e Linux; o Windows é do helper).
//!
//! Hoje o app só tem `Quit`. "Reiniciar para atualizar" grava a sessão e chama
//! [`relaunch_current`], que inicia **um processo curto do próprio executável** com
//! `--relaunch-after <pid>` (separado do app, sem terminal) e só então o app sai. O processo curto
//! (tratado em `main.rs` antes de abrir a UI, por [`run_helper`]) espera o PID antigo terminar e
//! abre o executável já atualizado. Assim o processo novo só lê a sessão depois que o antigo
//! terminou de gravá-la e de sair.
//!
//! # Falha ao relançar
//! - Se o processo curto nem chega a iniciar, [`relaunch_current`] devolve erro **antes** de o app
//!   sair: o app segue aberto e a UI mostra "Falha ao reiniciar".
//! - Se o app antigo já saiu e o processo curto não consegue abrir o novo (ou o app antigo não
//!   sai em [`crate::constants::RELAUNCH_WAIT_TIMEOUT_SECS`]), nada mais é aberto: a versão nova
//!   **já está instalada** e o usuário abre o app manualmente
//!   ([`crate::constants::RELAUNCH_MANUAL_HINT`], escrito em `stderr` e no log).
//!
//! **Não verificado no Windows/macOS** (ambiente de desenvolvimento é Linux).

#[cfg(any(unix, test))]
use std::path::{Path, PathBuf};
#[cfg(any(unix, test))]
use std::time::Duration;

use crate::constants::ARG_RELAUNCH_AFTER;
#[cfg(any(unix, test))]
use crate::constants::DELETED_EXE_SUFFIX;
#[cfg(unix)]
use crate::constants::{
    RELAUNCH_HELPER_GRACE_MS, RELAUNCH_POLL_INTERVAL_MS, RELAUNCH_WAIT_TIMEOUT_SECS,
};

/// Resultado de interpretar os argumentos do processo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Args {
    /// Início normal do app.
    Normal,
    /// Processo curto de relançamento: espere este PID e abra o app.
    RelaunchAfter(u32),
    /// `--relaunch-after` sem PID válido.
    Invalid,
}

/// Interpreta os argumentos **sem** o nome do programa. `--relaunch-after` só vale como primeiro
/// argumento (o app trata o primeiro argumento comum como caminho de arquivo).
#[must_use]
pub fn parse_args(args: &[String]) -> Args {
    let Some(first) = args.first() else {
        return Args::Normal;
    };
    if first != ARG_RELAUNCH_AFTER {
        return Args::Normal;
    }
    match args.get(1).and_then(|pid| pid.parse::<u32>().ok()) {
        Some(pid) if pid != 0 && args.len() == 2 => Args::RelaunchAfter(pid),
        _ => Args::Invalid,
    }
}

/// No Linux, `current_exe()` devolve `<caminho> (deleted)` se o binário foi substituído por um
/// `rsync` enquanto o app rodava (justamente o caso da atualização): o caminho real é o anterior
/// ao sufixo.
#[cfg(any(unix, test))]
#[must_use]
pub fn clean_exe_path(path: &Path) -> PathBuf {
    path.to_str()
        .and_then(|text| text.strip_suffix(DELETED_EXE_SUFFIX))
        .map_or_else(|| path.to_path_buf(), PathBuf::from)
}

/// Por que o relançamento não aconteceu.
#[derive(Debug)]
pub enum RelaunchError {
    /// Plataforma sem relançamento por este caminho (ou helper ausente em build de dev no Windows).
    #[cfg_attr(
        not(any(windows, test)),
        expect(
            dead_code,
            reason = "só o Windows e os testes de install_windows devolvem Unsupported"
        )
    )]
    Unsupported,
    /// Não foi possível localizar o executável ou iniciar o processo.
    Io(std::io::Error),
    /// O processo curto `--relaunch-after` encerrou antes de o app atual sair (ex.: `SIGKILL` por
    /// assinatura inválida/Gatekeeper no macOS). O app atual permanece aberto.
    #[cfg(any(unix, test))]
    HelperExited(Option<i32>),
}

impl std::fmt::Display for RelaunchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("relançamento não suportado nesta plataforma"),
            Self::Io(error) => write!(f, "relançamento: {error}"),
            #[cfg(any(unix, test))]
            Self::HelperExited(Some(code)) => {
                write!(
                    f,
                    "relançamento: processo auxiliar encerrou com código {code}"
                )
            }
            #[cfg(any(unix, test))]
            Self::HelperExited(None) => {
                f.write_str("relançamento: processo auxiliar encerrado por sinal")
            }
        }
    }
}

/// Como a espera pelo PID terminou.
#[cfg(any(unix, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waited {
    /// O processo já saiu (ou nunca existiu).
    Exited,
    /// O tempo acabou com o processo ainda vivo.
    TimedOut,
}

#[cfg(any(unix, test))]
/// Espera `is_alive(pid)` virar falso, conferindo a cada `interval` até `timeout`. O relógio e o
/// sono entram por parâmetro para o teste não esperar de verdade.
pub fn wait_for_exit(
    pid: u32,
    interval: Duration,
    timeout: Duration,
    is_alive: &mut dyn FnMut(u32) -> bool,
    sleep: &mut dyn FnMut(Duration),
) -> Waited {
    let mut waited = Duration::ZERO;
    while is_alive(pid) {
        if waited >= timeout {
            return Waited::TimedOut;
        }
        sleep(interval);
        waited += interval;
    }
    Waited::Exited
}

/// No texto de `/proc/<pid>/stat` o estado vem depois do último `)` (o nome pode ter `)`); `Z` é
/// zumbi: terminou, só falta o pai colher. Para a espera, zumbi conta como "saiu".
#[cfg(any(target_os = "linux", test))]
#[must_use]
pub fn stat_is_zombie(stat: &str) -> bool {
    stat.rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .is_some_and(|state| state == crate::constants::PROC_STATE_ZOMBIE)
}

/// O processo `pid` ainda existe? (Linux: `/proc/<pid>`, zumbi conta como morto.)
#[cfg(target_os = "linux")]
#[must_use]
pub fn pid_alive(pid: u32) -> bool {
    let dir = std::path::Path::new(crate::constants::PROC_DIR).join(pid.to_string());
    if !dir.exists() {
        return false;
    }
    !std::fs::read_to_string(dir.join(crate::constants::PROC_STAT_FILE))
        .is_ok_and(|stat| stat_is_zombie(&stat))
}

/// O processo `pid` ainda existe? (macOS: `kill -0 <pid>`, sem `/proc`.) **Não verificado.**
#[cfg(target_os = "macos")]
#[must_use]
pub fn pid_alive(pid: u32) -> bool {
    std::process::Command::new(crate::constants::KILL_BIN)
        .arg(crate::constants::KILL_PROBE_SIGNAL)
        .arg(pid.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Confirma que o processo curto `--relaunch-after` continuou vivo após o arranque: como ele
/// espera o PID do processo atual sair, encerrar imediatamente indica falha (ex.: `SIGKILL` por
/// assinatura inválida/Gatekeeper no macOS).
#[cfg(unix)]
fn verify_helper_alive(
    child: &mut std::process::Child,
    grace: Duration,
) -> Result<(), RelaunchError> {
    if !grace.is_zero() {
        std::thread::sleep(grace);
    }
    match child.try_wait() {
        Ok(None) => Ok(()),
        Ok(Some(status)) => Err(RelaunchError::HelperExited(status.code())),
        Err(error) => Err(RelaunchError::Io(error)),
    }
}

/// Comando para reabrir o app no macOS a partir do helper: quando o executável está dentro de um
/// bundle `.app`, usa `/usr/bin/open -n <bundle>` para passar pelo `LaunchServices` (Dock, foco,
/// identidade de bundle no TCC/Keychain); fora de um bundle, executa o binário diretamente.
#[cfg(any(target_os = "macos", test))]
#[must_use]
pub fn macos_launch_command(exe: &Path) -> (std::ffi::OsString, Vec<std::ffi::OsString>) {
    if let Some(bundle) = updater::policy::macos_bundle_from_exe(exe) {
        (
            std::ffi::OsString::from(crate::constants::MACOS_OPEN_BIN),
            vec![
                std::ffi::OsString::from(crate::constants::MACOS_OPEN_NEW_INSTANCE_FLAG),
                bundle.into_os_string(),
            ],
        )
    } else {
        (exe.as_os_str().to_owned(), Vec::new())
    }
}

/// Lado do app que sai: inicia `<exe> --relaunch-after <pid>`, destacado do app (sem stdio e em
/// outro grupo de processos, para não morrer junto). Confere brevemente se o helper não morreu
/// logo no arranque (ex.: `SIGKILL` por codesign/Gatekeeper) antes de liberar `cx.quit()`.
/// Chamar **depois** de gravar a sessão e **antes** de `cx.quit()`.
///
/// # Errors
/// [`RelaunchError::Io`] se o executável não for localizado ou o processo não iniciar;
/// [`RelaunchError::HelperExited`] se o helper morreu antes de o app atual sair.
#[cfg(unix)]
pub fn relaunch_current() -> Result<(), RelaunchError> {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    let exe = clean_exe_path(&std::env::current_exe().map_err(RelaunchError::Io)?);
    let mut child = Command::new(exe)
        .arg(ARG_RELAUNCH_AFTER)
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(RelaunchError::Io)?;
    verify_helper_alive(&mut child, Duration::from_millis(RELAUNCH_HELPER_GRACE_MS))
}

/// Windows: o relançamento é do `auto_update_helper` (ticket 05): inicia
/// `tools\auto_update_helper.exe --launch true --wait-pid <pid>` e o app sai em seguida; o helper
/// espera o app terminar, troca os arquivos e abre o app novo. **Não verificado no Windows.**
///
/// # Errors
/// [`RelaunchError::Unsupported`] se o helper não existe (build de desenvolvimento ou instalação
/// sem `tools\`); [`RelaunchError::Io`] se o processo não inicia. Em ambos o app **não** sai.
#[cfg(windows)]
pub fn relaunch_current() -> Result<(), RelaunchError> {
    crate::install_windows::relaunch_via_helper()
}

/// Lado do processo curto: espera o app antigo sair e abre o executável atualizado. Devolve
/// `true` se abriu o app. Roda em `main.rs` antes de qualquer UI.
#[cfg(unix)]
#[must_use]
pub fn run_helper(pid: u32) -> bool {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    let mut sleep = std::thread::sleep;
    let waited = wait_for_exit(
        pid,
        Duration::from_millis(RELAUNCH_POLL_INTERVAL_MS),
        Duration::from_secs(RELAUNCH_WAIT_TIMEOUT_SECS),
        &mut pid_alive,
        &mut sleep,
    );
    if waited == Waited::TimedOut {
        // o app antigo não saiu: não abre uma segunda cópia por cima dele
        return false;
    }
    let started = std::env::current_exe()
        .map(|exe| clean_exe_path(&exe))
        .and_then(|exe| {
            #[cfg(target_os = "macos")]
            {
                let (program, args) = macos_launch_command(&exe);
                let via_open = Command::new(&program)
                    .args(&args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .process_group(0)
                    .spawn();
                if via_open.is_ok() {
                    return via_open;
                }
            }
            Command::new(exe)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
        });
    started.is_ok()
}

/// Windows: sem processo curto (o helper do ticket 05 faz isso).
#[cfg(windows)]
#[must_use]
pub fn run_helper(_pid: u32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn sem_argumentos_ou_com_arquivo_e_inicio_normal() {
        assert_eq!(parse_args(&[]), Args::Normal);
        assert_eq!(parse_args(&args(&["schema.dbml"])), Args::Normal);
        // só vale como primeiro argumento
        assert_eq!(
            parse_args(&args(&["schema.dbml", "--relaunch-after", "10"])),
            Args::Normal
        );
    }

    #[test]
    fn relaunch_after_com_pid_valido() {
        assert_eq!(
            parse_args(&args(&["--relaunch-after", "4242"])),
            Args::RelaunchAfter(4242)
        );
    }

    #[test]
    fn relaunch_after_invalido_nunca_abre_a_ui() {
        for bad in [
            args(&["--relaunch-after"]),
            args(&["--relaunch-after", "abc"]),
            args(&["--relaunch-after", "-1"]),
            args(&["--relaunch-after", "0"]),
            args(&["--relaunch-after", "10", "extra"]),
        ] {
            assert_eq!(parse_args(&bad), Args::Invalid, "{bad:?}");
        }
    }

    #[test]
    fn caminho_deletado_do_linux_e_limpo() {
        assert_eq!(
            clean_exe_path(&PathBuf::from(
                "/home/u/.local/db-modeling.app/bin/db-modeling (deleted)"
            )),
            PathBuf::from("/home/u/.local/db-modeling.app/bin/db-modeling")
        );
        let normal = PathBuf::from("/opt/db-modeling");
        assert_eq!(clean_exe_path(&normal), normal);
    }

    #[test]
    fn espera_termina_quando_o_pid_some() {
        let mut calls = 0;
        let mut slept = Duration::ZERO;
        let waited = wait_for_exit(
            7,
            Duration::from_millis(100),
            Duration::from_secs(30),
            &mut |_| {
                calls += 1;
                calls <= 3
            },
            &mut |d| slept += d,
        );
        assert_eq!(waited, Waited::Exited);
        assert_eq!(slept, Duration::from_millis(300));
    }

    #[test]
    fn pid_inexistente_nao_espera() {
        let mut slept = Duration::ZERO;
        let waited = wait_for_exit(
            7,
            Duration::from_millis(100),
            Duration::from_secs(30),
            &mut |_| false,
            &mut |d| slept += d,
        );
        assert_eq!((waited, slept), (Waited::Exited, Duration::ZERO));
    }

    #[test]
    fn espera_desiste_no_tempo_limite() {
        let mut slept = Duration::ZERO;
        let waited = wait_for_exit(
            7,
            Duration::from_millis(100),
            Duration::from_secs(1),
            &mut |_| true,
            &mut |d| slept += d,
        );
        assert_eq!(waited, Waited::TimedOut);
        assert_eq!(slept, Duration::from_secs(1));
    }

    #[test]
    fn zumbi_conta_como_encerrado() {
        assert!(stat_is_zombie("123 (db-modeling) Z 1 123 123 0 -1"));
        assert!(!stat_is_zombie("123 (db-modeling) S 1 123 123 0 -1"));
        // o nome pode conter parênteses e espaços
        assert!(stat_is_zombie("123 (a) b) Z 1"));
        assert!(!stat_is_zombie("lixo"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn processo_atual_esta_vivo_e_pid_enorme_nao() {
        assert!(pid_alive(std::process::id()));
        assert!(!pid_alive(u32::MAX));
    }

    #[test]
    fn macos_launch_usa_open_para_bundle_e_binario_direto_fora_dele() {
        let in_bundle = Path::new("/Applications/DB Modeling.app/Contents/MacOS/db-modeling");
        let (program, args) = macos_launch_command(in_bundle);
        assert_eq!(program, std::ffi::OsStr::new("/usr/bin/open"));
        assert_eq!(
            args,
            vec![
                std::ffi::OsString::from("-n"),
                std::ffi::OsString::from("/Applications/DB Modeling.app"),
            ]
        );

        let standalone = Path::new("/usr/local/bin/db-modeling");
        let (program, args) = macos_launch_command(standalone);
        assert_eq!(program, std::ffi::OsStr::new("/usr/local/bin/db-modeling"));
        assert_eq!(args.len(), 0);
    }

    #[test]
    fn mensagem_de_helper_exited_e_legivel() {
        assert!(
            RelaunchError::HelperExited(Some(137))
                .to_string()
                .contains("137")
        );
        assert!(
            RelaunchError::HelperExited(None)
                .to_string()
                .contains("sinal")
        );
    }

    #[cfg(unix)]
    #[test]
    fn helper_que_morre_imediatamente_retorna_erro_em_vez_de_ok() {
        let mut child = std::process::Command::new("false")
            .spawn()
            .expect("spawn false");
        let err = verify_helper_alive(&mut child, Duration::from_millis(50))
            .expect_err("helper que saiu imediatamente deve falhar");
        assert!(matches!(err, RelaunchError::HelperExited(Some(1))), "{err}");
    }
}
