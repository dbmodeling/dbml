//! Preferências do usuário (tema, larguras dos painéis), em texto
//! simples `chave=valor` no diretório de configuração do sistema.

use crate::glass::{EDITOR_W, INSPECTOR_W, Mode, SIDEBAR_W};
use std::path::PathBuf;

#[derive(Clone)]
pub struct Settings {
    pub mode: Option<Mode>,
    pub lang: Option<crate::i18n::Lang>,
    pub translucent: Option<bool>,
    pub sidebar_w: f32,
    pub editor_w: f32,
    pub inspector_w: f32,
    pub col_type_w: f32,
    pub ui_scale: f32,
    pub inspector_auto_hide: bool,
    /// Export SQL inclui `INSERT` dos `Records`; padrão desligado.
    pub export_sql_records: bool,
    pub sidebar_open: bool,
    pub inspector_open: bool,
    pub onboarding_done: bool,
    /// `sample.dbml` já foi avaliado/exibido na primeira abertura do app.
    pub sample_shown: bool,
    pub last_seen_version: Option<String>,
    /// Atualização automática do app (`auto_update`); padrão ligada.
    pub auto_update: bool,
    /// Executável do agente ACP (ex.: `claude-code-acp`, `gemini`).
    pub acp_command: String,
    /// Argumentos separados por espaço passados ao agente ACP.
    pub acp_args: String,
    /// Rótulo opcional exibido para o agente ACP configurado.
    pub acp_label: String,
    /// Nome de exibição do usuário em salas colaborativas ao vivo.
    pub collab_display_name: String,
    /// URL opcional do servidor relay E2EE para salas colaborativas.
    pub collab_relay_url: String,
    /// Segredo opcional do relay (`dbml relay --secret`); vazio = sem `Authorization`.
    pub collab_relay_secret: String,
    /// `collab.p2p.allowAsGuest`: tentar conexão direta (P2P) ao entrar em salas; padrão ligado.
    pub collab_p2p_allow_as_guest: bool,
    /// `collab.p2p.stunServers` (`stun:host:porta`); `[]` desliga o STUN (só candidatos locais).
    pub collab_p2p_stun_servers: Vec<String>,
    /// Lado do rail e do painel lateral (`left` | `right`); o inspector fica do lado oposto.
    pub rail_side: crate::bars::RailSide,
    /// Borda do canvas da ilha de ferramentas (`left` | `right` | `top` | `bottom`).
    pub tools_dock: crate::bars::ToolsDock,
    /// Ilha de ferramentas recolhida a um botão.
    pub tools_collapsed: bool,
    /// Botões ocultos do rail (IDs estáveis; `palette` e `appearance` nunca entram).
    pub rail_hidden: Vec<crate::bars::RailButton>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: None,
            lang: None,
            translucent: None,
            sidebar_w: f32::from(SIDEBAR_W),
            editor_w: f32::from(EDITOR_W),
            inspector_w: f32::from(INSPECTOR_W),
            col_type_w: 110.0,
            ui_scale: 1.0,
            inspector_auto_hide: true,
            export_sql_records: false,
            sidebar_open: false,
            inspector_open: true,
            onboarding_done: false,
            sample_shown: false,
            last_seen_version: None,
            auto_update: true,
            acp_command: String::new(),
            acp_args: String::new(),
            acp_label: String::new(),
            collab_display_name: String::new(),
            collab_relay_url: String::new(),
            collab_relay_secret: String::new(),
            collab_p2p_allow_as_guest: crate::constants::COLLAB_DEFAULT_ALLOW_P2P,
            collab_p2p_stun_servers: crate::collab_bridge::default_stun_servers(),
            rail_side: crate::bars::RailSide::default(),
            tools_dock: crate::bars::ToolsDock::default(),
            tools_collapsed: false,
            rail_hidden: Vec::new(),
        }
    }
}

impl Settings {
    /// Disposição das barras salva (lado do rail, ilha de ferramentas e botões ocultos).
    pub fn bars_layout(&self) -> crate::bars::BarsLayout {
        crate::bars::BarsLayout {
            rail_side: self.rail_side,
            tools_dock: self.tools_dock,
            tools_collapsed: self.tools_collapsed,
            rail_hidden: self.rail_hidden.clone(),
        }
    }
}

/// Lista STUN do arquivo: vazia ou `[]` desliga o STUN; entradas que não são `stun:` são
/// descartadas (se nada sobra de um valor não vazio, vale o padrão: não desliga por engano).
fn parse_stun_servers(raw: &str) -> Vec<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == crate::constants::COLLAB_STUN_DISABLED_LITERAL {
        return Vec::new();
    }
    let parsed: Vec<String> = raw
        .split(crate::constants::COLLAB_STUN_LIST_SEPARATOR)
        .map(str::trim)
        .filter(|uri| {
            uri.starts_with(crate::constants::COLLAB_STUN_URI_PREFIX)
                && uri.len() <= crate::constants::COLLAB_MAX_RELAY_URL_LEN
        })
        .take(crate::constants::COLLAB_MAX_STUN_SERVERS)
        .map(str::to_string)
        .collect();
    if parsed.is_empty() {
        crate::collab_bridge::default_stun_servers()
    } else {
        parsed
    }
}

fn path() -> Option<PathBuf> {
    crate::session::config_dir().map(|d| d.join("settings.txt"))
}

/// Larguras fora de faixa (arquivo editado à mão/corrompido) voltam ao padrão.
fn width(v: &str, default: f32) -> f32 {
    v.trim()
        .parse::<f32>()
        .ok()
        .filter(|w| (120.0..=1600.0).contains(w))
        .unwrap_or(default)
}

pub fn load() -> Settings {
    let Some(p) = path() else {
        return Settings::default();
    };
    match std::fs::read_to_string(&p) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => {
            crate::session::quarantine(&p, &e.to_string());
            Settings::default()
        }
    }
}

fn parse(text: &str) -> Settings {
    let mut s = Settings::default();
    let d = Settings::default();
    for line in text.lines() {
        match line.split_once('=') {
            Some(("lang", v)) => s.lang = crate::i18n::Lang::parse(v),
            Some(("mode", "dark")) => s.mode = Some(Mode::Dark),
            Some(("mode", "light")) => s.mode = Some(Mode::Light),
            Some(("translucent", "true")) => s.translucent = Some(true),
            Some(("translucent", "false")) => s.translucent = Some(false),
            Some(("sidebar_w", v)) => s.sidebar_w = width(v, d.sidebar_w),
            Some(("editor_w", v)) => s.editor_w = width(v, d.editor_w),
            Some(("inspector_w", v)) => s.inspector_w = width(v, d.inspector_w),
            Some(("col_type_w", v)) => {
                s.col_type_w = v
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|w| (60.0..=400.0).contains(w))
                    .unwrap_or(d.col_type_w);
            }
            Some(("ui_scale", v)) => {
                s.ui_scale = v
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|scale| (0.75..=2.0).contains(scale))
                    .unwrap_or(1.0);
            }
            Some(("inspector_auto_hide", v)) => {
                s.inspector_auto_hide = v.trim() != "false";
            }
            Some((crate::constants::SETTING_EXPORT_SQL_RECORDS, v)) => {
                s.export_sql_records = v.trim() == "true";
            }
            Some(("sidebar_open", v)) => {
                s.sidebar_open = v.trim() == "true";
            }
            Some(("inspector_open", v)) => {
                s.inspector_open = v.trim() == "true";
            }
            Some((crate::constants::SETTING_ONBOARDING_DONE, v)) => {
                s.onboarding_done = v.trim() == "true";
            }
            Some((crate::constants::SETTING_SAMPLE_SHOWN, v)) => {
                s.sample_shown = v.trim() == "true";
            }
            Some((crate::constants::SETTING_LAST_SEEN_VERSION, v)) => {
                let v = v.trim();
                if !v.is_empty() && v.len() <= crate::constants::MAX_VERSION_LEN {
                    s.last_seen_version = Some(v.to_string());
                }
            }
            Some((crate::constants::SETTING_AUTO_UPDATE, v)) => {
                // tolerante: só "false" desliga; qualquer outro valor mantém o padrão (ligado)
                s.auto_update = v.trim() != "false";
            }
            Some((crate::constants::SETTING_ACP_COMMAND, v)) => {
                let v = v.trim();
                if v.len() <= crate::constants::ACP_MAX_SETTING_LEN {
                    s.acp_command = v.to_string();
                }
            }
            Some((crate::constants::SETTING_ACP_ARGS, v)) => {
                let v = v.trim();
                if v.len() <= crate::constants::ACP_MAX_SETTING_LEN {
                    s.acp_args = v.to_string();
                }
            }
            Some((crate::constants::SETTING_ACP_LABEL, v)) => {
                let v = v.trim();
                if v.len() <= crate::constants::ACP_MAX_SETTING_LEN {
                    s.acp_label = v.to_string();
                }
            }
            Some((crate::constants::SETTING_COLLAB_DISPLAY_NAME, v)) => {
                let v = v.trim();
                if !v.is_empty() {
                    s.collab_display_name = collab::clamp_display_name(v);
                }
            }
            Some((crate::constants::SETTING_COLLAB_RELAY_URL, v)) => {
                let v = v.trim();
                if v.len() <= crate::constants::COLLAB_MAX_RELAY_URL_LEN {
                    s.collab_relay_url = v.to_string();
                }
            }
            Some((crate::constants::SETTING_COLLAB_RELAY_SECRET, v)) => {
                let v = v.trim();
                if v.len() <= crate::constants::COLLAB_MAX_RELAY_SECRET_LEN {
                    s.collab_relay_secret = v.to_string();
                }
            }
            Some((crate::constants::SETTING_COLLAB_P2P_ALLOW_AS_GUEST, v)) => {
                // tolerante: só "false" desliga; qualquer outro valor mantém o padrão (ligado)
                s.collab_p2p_allow_as_guest = v.trim() != "false";
            }
            Some((crate::constants::SETTING_COLLAB_P2P_STUN, v)) => {
                s.collab_p2p_stun_servers = parse_stun_servers(v);
            }
            // disposição das barras: valor inválido mantém o padrão
            Some((crate::constants::SETTING_RAIL_SIDE, v)) => {
                s.rail_side = crate::bars::RailSide::parse(v).unwrap_or_default();
            }
            Some((crate::constants::SETTING_TOOLS_DOCK, v)) => {
                s.tools_dock = crate::bars::ToolsDock::parse(v).unwrap_or_default();
            }
            Some((crate::constants::SETTING_TOOLS_COLLAPSED, v)) => {
                s.tools_collapsed = v.trim() == "true";
            }
            Some((crate::constants::SETTING_RAIL_HIDDEN, v)) => {
                s.rail_hidden = crate::bars::parse_rail_hidden(v);
            }
            _ => {}
        }
    }
    s
}

fn serialize(s: &Settings) -> String {
    let mode = match s.mode {
        Some(Mode::Light) => "light",
        _ => "dark",
    };
    let translucent = s.translucent.unwrap_or_else(crate::platform::supports_blur);
    let lang = s
        .lang
        .map_or_else(String::new, |lang| format!("lang={}\n", lang.as_str()));
    let last_seen = s
        .last_seen_version
        .as_deref()
        .filter(|v| !v.is_empty())
        .map_or_else(String::new, |v| {
            format!("{}={v}\n", crate::constants::SETTING_LAST_SEEN_VERSION)
        });
    let acp_cmd = if s.acp_command.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{}={}\n",
            crate::constants::SETTING_ACP_COMMAND,
            s.acp_command.trim()
        )
    };
    let acp_args = if s.acp_args.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{}={}\n",
            crate::constants::SETTING_ACP_ARGS,
            s.acp_args.trim()
        )
    };
    let acp_label = if s.acp_label.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{}={}\n",
            crate::constants::SETTING_ACP_LABEL,
            s.acp_label.trim()
        )
    };
    let collab_name = if s.collab_display_name.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{}={}\n",
            crate::constants::SETTING_COLLAB_DISPLAY_NAME,
            s.collab_display_name.trim()
        )
    };
    let collab_relay = if s.collab_relay_url.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{}={}\n",
            crate::constants::SETTING_COLLAB_RELAY_URL,
            s.collab_relay_url.trim()
        )
    };
    let collab_secret = if s.collab_relay_secret.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{}={}\n",
            crate::constants::SETTING_COLLAB_RELAY_SECRET,
            s.collab_relay_secret.trim()
        )
    };
    let collab_p2p = format!(
        "{}={}\n{}={}\n",
        crate::constants::SETTING_COLLAB_P2P_ALLOW_AS_GUEST,
        s.collab_p2p_allow_as_guest,
        crate::constants::SETTING_COLLAB_P2P_STUN,
        s.collab_p2p_stun_servers
            .join(&crate::constants::COLLAB_STUN_LIST_SEPARATOR.to_string()),
    );
    let bars = format!(
        "{}={}\n{}={}\n{}={}\n{}={}\n",
        crate::constants::SETTING_RAIL_SIDE,
        s.rail_side.as_str(),
        crate::constants::SETTING_TOOLS_DOCK,
        s.tools_dock.as_str(),
        crate::constants::SETTING_TOOLS_COLLAPSED,
        s.tools_collapsed,
        crate::constants::SETTING_RAIL_HIDDEN,
        crate::bars::serialize_rail_hidden(&s.rail_hidden),
    );
    format!(
        "{lang}mode={mode}\ntranslucent={translucent}\nsidebar_w={}\neditor_w={}\ninspector_w={}\ncol_type_w={}\nui_scale={:.2}\ninspector_auto_hide={}\nsidebar_open={}\ninspector_open={}\n{}={}\n{}={}\n{}={}\n{}={}\n{last_seen}{acp_cmd}{acp_args}{acp_label}{collab_name}{collab_relay}{collab_secret}{collab_p2p}{bars}",
        s.sidebar_w.round(),
        s.editor_w.round(),
        s.inspector_w.round(),
        s.col_type_w.round(),
        s.ui_scale,
        s.inspector_auto_hide,
        s.sidebar_open,
        s.inspector_open,
        crate::constants::SETTING_ONBOARDING_DONE,
        s.onboarding_done,
        crate::constants::SETTING_SAMPLE_SHOWN,
        s.sample_shown,
        crate::constants::SETTING_AUTO_UPDATE,
        s.auto_update,
        crate::constants::SETTING_EXPORT_SQL_RECORDS,
        s.export_sql_records,
    )
}

/// Falha ao salvar não interrompe o app, mas é registrada e avisada na janela.
pub fn save(s: &Settings) {
    let Some(p) = path() else { return };
    let body = serialize(s);
    crate::session::note_write_result(&p, crate::session::atomic_write_sync(&p, &body));
}

#[cfg(test)]
mod tests {
    use super::{Mode, Settings, parse, serialize};
    use crate::bars::{RailButton, RailSide, ToolsDock};

    #[test]
    fn old_settings_without_bar_keys_use_the_default_layout() {
        let old = parse("mode=light\nsidebar_w=260\n");
        assert_eq!(old.rail_side, RailSide::Left);
        assert_eq!(old.tools_dock, ToolsDock::Left);
        assert!(!old.tools_collapsed);
        assert_eq!(old.rail_hidden, Vec::<RailButton>::new());
    }

    #[test]
    fn bar_layout_roundtrips() {
        let saved = serialize(&Settings {
            rail_side: RailSide::Right,
            tools_dock: ToolsDock::Bottom,
            tools_collapsed: true,
            rail_hidden: vec![RailButton::Import, RailButton::Agent],
            ..Settings::default()
        });
        let again = parse(&saved);
        assert_eq!(again.rail_side, RailSide::Right);
        assert_eq!(again.tools_dock, ToolsDock::Bottom);
        assert!(again.tools_collapsed);
        assert_eq!(
            again.rail_hidden,
            vec![RailButton::Import, RailButton::Agent]
        );
    }

    #[test]
    fn invalid_bar_values_are_ignored_and_the_rest_applies() {
        let parsed = parse(
            "rail_side=middle\ntools_dock=diagonal\ntools_collapsed=talvez\nrail_hidden=palette,appearance,xyz,import\nmode=light\n",
        );
        assert_eq!(parsed.rail_side, RailSide::Left);
        assert_eq!(parsed.tools_dock, ToolsDock::Left);
        assert!(!parsed.tools_collapsed);
        assert_eq!(parsed.rail_hidden, vec![RailButton::Import]);
        assert!(parsed.mode == Some(Mode::Light));
    }

    #[test]
    fn sql_records_option_roundtrips_and_defaults_off() {
        assert!(!parse("mode=light\n").export_sql_records);
        let on = Settings {
            export_sql_records: true,
            ..Settings::default()
        };
        assert!(parse(&serialize(&on)).export_sql_records);
    }

    #[test]
    fn language_is_optional_and_roundtrips() {
        use crate::i18n::Lang;
        assert_eq!(parse("mode=light\n").lang, None);
        assert!(!serialize(&Settings::default()).contains("lang="));
        assert_eq!(
            parse(&serialize(&Settings {
                lang: Some(Lang::PtBr),
                ..Settings::default()
            }))
            .lang,
            Some(Lang::PtBr)
        );
        assert_eq!(parse("lang=invalid\n").lang, None);
    }

    #[test]
    fn old_settings_without_translucent_keep_none_and_roundtrip_saves_it() {
        let old = "mode=light\nsidebar_w=260\ntranslucent_cards=true\n";
        let parsed = parse(old);
        assert!(parsed.mode == Some(Mode::Light));
        assert_eq!(parsed.translucent, None);
        assert_eq!(parsed.sidebar_w, 260.0);

        let saved = serialize(&Settings {
            mode: Some(Mode::Dark),
            translucent: Some(true),
            ..Settings::default()
        });
        let again = parse(&saved);
        assert!(again.mode == Some(Mode::Dark));
        assert_eq!(again.translucent, Some(true));
        assert!(!saved.contains("translucent_cards"));
    }

    #[test]
    fn auto_update_defaults_to_true_and_roundtrips() {
        assert!(Settings::default().auto_update);
        assert!(parse("").auto_update);
        assert!(parse("auto_update=true\n").auto_update);
        assert!(!parse("auto_update=false\n").auto_update);
        // valor desconhecido (arquivo editado à mão) não desliga as atualizações
        assert!(parse("auto_update=talvez\n").auto_update);
        assert!(parse("auto_update=\n").auto_update);
        let off = serialize(&Settings {
            auto_update: false,
            ..Settings::default()
        });
        assert!(off.contains("auto_update=false"));
        assert!(!parse(&off).auto_update);
        assert!(parse(&serialize(&Settings::default())).auto_update);
    }

    #[test]
    fn onboarding_and_last_seen_version_roundtrip() {
        let def = parse("");
        assert!(!def.onboarding_done);
        assert!(!def.sample_shown);
        assert_eq!(def.last_seen_version, None);

        let saved = serialize(&Settings {
            onboarding_done: true,
            sample_shown: true,
            last_seen_version: Some("0.2.0".to_string()),
            ..Settings::default()
        });
        let again = parse(&saved);
        assert!(again.onboarding_done);
        assert!(again.sample_shown);
        assert_eq!(again.last_seen_version.as_deref(), Some("0.2.0"));
    }

    #[test]
    fn acp_profile_settings_roundtrip() {
        let def = parse("");
        assert_eq!(def.acp_command, "");
        assert_eq!(def.acp_args, "");
        assert_eq!(def.acp_label, "");

        let saved = serialize(&Settings {
            acp_command: "gemini".to_string(),
            acp_args: "--experimental-acp".to_string(),
            acp_label: "Gemini CLI".to_string(),
            ..Settings::default()
        });
        let again = parse(&saved);
        assert_eq!(again.acp_command, "gemini");
        assert_eq!(again.acp_args, "--experimental-acp");
        assert_eq!(again.acp_label, "Gemini CLI");
    }

    #[test]
    fn collab_relay_secret_is_optional_and_roundtrips() {
        assert_eq!(parse("").collab_relay_secret, "");
        assert!(!serialize(&Settings::default()).contains("collab_relay_secret"));
        let saved = serialize(&Settings {
            collab_relay_secret: "s3gredo".to_string(),
            ..Settings::default()
        });
        assert_eq!(parse(&saved).collab_relay_secret, "s3gredo");
        let too_long = format!(
            "collab_relay_secret={}\n",
            "x".repeat(crate::constants::COLLAB_MAX_RELAY_SECRET_LEN + 1)
        );
        assert_eq!(parse(&too_long).collab_relay_secret, "");
    }

    #[test]
    fn p2p_preferences_default_to_guest_allowed_and_two_public_stun_servers() {
        let d = Settings::default();
        assert!(d.collab_p2p_allow_as_guest);
        assert_eq!(
            d.collab_p2p_stun_servers,
            vec![
                "stun:stun.cloudflare.com:3478".to_string(),
                "stun:stun.l.google.com:19302".to_string()
            ]
        );
        let parsed = parse("");
        assert!(parsed.collab_p2p_allow_as_guest);
        assert_eq!(parsed.collab_p2p_stun_servers, d.collab_p2p_stun_servers);
    }

    #[test]
    fn p2p_preferences_roundtrip_including_disabled_stun() {
        let saved = serialize(&Settings {
            collab_p2p_allow_as_guest: false,
            collab_p2p_stun_servers: Vec::new(),
            ..Settings::default()
        });
        assert!(saved.contains("collab.p2p.allowAsGuest=false\n"));
        let again = parse(&saved);
        assert!(!again.collab_p2p_allow_as_guest);
        assert_eq!(again.collab_p2p_stun_servers, Vec::<String>::new());

        let custom = serialize(&Settings {
            collab_p2p_stun_servers: vec![
                "stun:a.example:3478".into(),
                "stun:b.example:19302".into(),
            ],
            ..Settings::default()
        });
        assert_eq!(
            parse(&custom).collab_p2p_stun_servers,
            vec!["stun:a.example:3478", "stun:b.example:19302"]
        );
    }

    #[test]
    fn stun_list_accepts_empty_literal_and_drops_invalid_entries() {
        assert_eq!(
            parse("collab.p2p.stunServers=[]\n").collab_p2p_stun_servers,
            Vec::<String>::new()
        );
        assert_eq!(
            parse("collab.p2p.stunServers=\n").collab_p2p_stun_servers,
            Vec::<String>::new()
        );
        assert_eq!(
            parse("collab.p2p.stunServers=http://x, stun:ok.example:3478\n")
                .collab_p2p_stun_servers,
            vec!["stun:ok.example:3478"]
        );
        // nada válido: mantém o padrão em vez de desligar o STUN sem querer
        assert_eq!(
            parse("collab.p2p.stunServers=lixo\n").collab_p2p_stun_servers,
            Settings::default().collab_p2p_stun_servers
        );
        let many = "stun:a:1,stun:b:2,stun:c:3,stun:d:4,stun:e:5";
        assert_eq!(
            parse(&format!("collab.p2p.stunServers={many}\n"))
                .collab_p2p_stun_servers
                .len(),
            crate::constants::COLLAB_MAX_STUN_SERVERS
        );
        // valor desconhecido de allowAsGuest não desliga
        assert!(parse("collab.p2p.allowAsGuest=talvez\n").collab_p2p_allow_as_guest);
    }
}
