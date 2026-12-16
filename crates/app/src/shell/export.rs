//! Exportação: SQL, Mermaid, docs (Markdown/HTML) e imagem (PNG/JPEG/SVG).

use super::*;

impl Shell {
    /// Abre o diálogo de salvar (com fallback no Linux) e grava `bytes`. `build` roda depois que o
    /// usuário escolhe o arquivo, para cancelar não custar nada. Sempre avisa sucesso ou falha.
    pub(super) fn save_export(
        &mut self,
        suggested: &str,
        what: String,
        build: impl FnOnce() -> Result<Vec<u8>, String> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = Self::resolve_export_dir(
            self.project.as_ref(),
            std::env::var_os("HOME").as_deref(),
            std::env::var_os("USERPROFILE").as_deref(),
        );
        let rx = cx.prompt_for_new_path(&dir, Some(suggested));
        let fallback_default = dir.join(suggested);
        cx.spawn_in(window, async move |_, cx| {
            let path = match rx.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(portal_err)) => {
                    if let Some(p) = Self::linux_save_dialog_fallback(&fallback_default) {
                        p
                    } else {
                        eprintln!("Could not open export file dialog: {portal_err}");
                        let _ = cx.update(|window, cx| {
                            window.push_notification(
                                crate::i18n::t("Não foi possível abrir a janela de salvamento. Tente exportar novamente."),
                                cx,
                            );
                        });
                        return;
                    }
                }
            };
            let res = build().and_then(|bytes| {
                crate::session::atomic_write_bytes(&path, &bytes).map_err(|error| {
                    eprintln!("Could not write export {}: {error}", path.display());
                    crate::i18n::t(export_write_hint(&error)).to_owned()
                })
            });
            cx.update(|window, cx| match res {
                Ok(()) => {
                    window
                        .push_notification(crate::i18n::t("Exportado {} para {}").replacen("{}", &what, 1).replacen("{}", &path.display().to_string(), 1), cx);
                }
                Err(e) => window.push_notification(crate::i18n::t("Falha ao exportar {}: {}").replacen("{}", &what, 1).replacen("{}", &e, 1), cx),
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn export_stem(&self) -> String {
        self.doc()
            .and_then(|d| {
                std::path::Path::new(&d.title)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "schema".to_owned())
    }

    pub(super) fn export_sql(
        &mut self,
        dialect: dbml_analysis::SqlDialect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        let with_records = self.export_sql_records;
        let suggested = format!("{}.{}.sql", self.export_stem(), dialect.as_str());
        self.save_export(
            &suggested,
            format!("SQL ({})", dialect.as_str()),
            move || {
                dbml_analysis::try_export_sql_ddl_with_records(&text, dialect, with_records)
                    .map(String::into_bytes)
                    .map_err(|err| {
                        use dbml_analysis::SqlExportError;
                        eprintln!("SQL generation failed: {err}");
                        match err {
                            SqlExportError::InvalidSource(message) => crate::i18n::t("Revise o DBML antes de exportar SQL: {}")
                                .replace("{}", &crate::i18n::diagnostic(&message)),
                            SqlExportError::SqliteSchema(schema) => crate::i18n::t("O SQLite não aceita o schema {} nesta exportação. Escolha outro dialeto.")
                                .replace("{}", &schema),
                            SqlExportError::UnknownDialect(_) => crate::i18n::t("Escolha outro dialeto para exportar SQL.").into(),
                        }
                    })
            },
            window,
            cx,
        );
    }

    pub(super) fn export_mermaid(
        &mut self,
        _: &ExportMermaid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let schema = doc.diagram.read(cx).schema().clone();
        let suggested = format!("{}.mmd", self.export_stem());
        self.save_export(
            &suggested,
            "Mermaid".into(),
            move || Ok(diagram_export::to_mermaid(&schema).into_bytes()),
            window,
            cx,
        );
    }

    pub(super) fn export_docs_markdown(
        &mut self,
        _: &ExportDocsMarkdown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let schema = doc.diagram.read(cx).schema().clone();
        let stem = self.export_stem();
        let suggested = format!("{stem}.md");
        self.save_export(
            &suggested,
            "Markdown Docs".into(),
            move || Ok(diagram_export::to_markdown(&schema, &stem).into_bytes()),
            window,
            cx,
        );
    }

    pub(super) fn export_docs_html(
        &mut self,
        _: &ExportDocsHtml,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let (schema, drawn, pos, edges) = {
            let d = doc.diagram.read(cx);
            (
                d.schema().clone(),
                d.drawn_schema().clone(),
                d.positions().clone(),
                d.edges().clone(),
            )
        };
        let theme = if self.mode == Mode::Dark {
            diagram_export::Theme::dark()
        } else {
            diagram_export::Theme::light()
        };
        let stem = self.export_stem();
        let suggested = format!("{stem}.html");
        self.save_export(
            &suggested,
            "HTML Docs".into(),
            move || {
                let svg = diagram_export::to_svg(&drawn, &pos, &edges, &theme);
                Ok(diagram_export::to_html(&schema, &svg, &stem).into_bytes())
            },
            window,
            cx,
        );
    }

    pub(super) fn export_image(
        &mut self,
        kind: ImageKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let (schema, pos, edges, tables, enum_name, relation, collapsed) = {
            let d = doc.diagram.read(cx);
            let (selected, enum_name, mut tables) = d.selection_state();
            tables.extend(selected);
            (
                d.drawn_schema().clone(),
                d.positions().clone(),
                d.edges().clone(),
                tables,
                enum_name,
                d.selected_ref().cloned(),
                // PNG, JPEG e SVG saem como na tela: blocos no lugar dos grupos recolhidos (D10)
                d.shown_collapsed(),
            )
        };
        let theme = if self.mode == Mode::Dark {
            diagram_export::Theme::dark()
        } else {
            diagram_export::Theme::light()
        };
        let suggested = format!("{}.{}", self.export_stem(), kind.extension());
        self.save_export(
            &suggested,
            kind.label().into(),
            move || {
                let selection = diagram_export::Selection {
                    tables: &tables,
                    enum_name: enum_name.as_deref(),
                    relation: relation.as_ref().map(|((from, from_col), (to, to_col))| {
                        (
                            (from.as_str(), from_col.as_str()),
                            (to.as_str(), to_col.as_str()),
                        )
                    }),
                };
                let svg = diagram_export::to_svg_with_collapsed(
                    &schema, &pos, &edges, &theme, &selection, &collapsed,
                );
                let fonts = &crate::FONTS;
                match kind {
                    ImageKind::Svg => Ok(embed_svg_fonts(svg).into_bytes()),
                    ImageKind::Png => diagram_export::svg_to_png(&svg, fonts, 2.0),
                    ImageKind::Jpeg => diagram_export::svg_to_jpeg(&svg, fonts, 2.0, 92),
                }
                .map_err(|error| {
                    eprintln!("Image generation failed: {error}");
                    crate::i18n::t("Tente exportar em SVG.").into()
                })
            },
            window,
            cx,
        );
    }

    pub(super) fn export_png(&mut self, _: &ExportPng, w: &mut Window, cx: &mut Context<Self>) {
        self.export_image(ImageKind::Png, w, cx);
    }

    pub(super) fn export_jpeg(&mut self, _: &ExportJpeg, w: &mut Window, cx: &mut Context<Self>) {
        self.export_image(ImageKind::Jpeg, w, cx);
    }

    pub(super) fn export_svg(&mut self, _: &ExportSvg, w: &mut Window, cx: &mut Context<Self>) {
        self.export_image(ImageKind::Svg, w, cx);
    }

    pub(super) fn export_sql_postgres(
        &mut self,
        _: &ExportSqlPostgres,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_sql(dbml_analysis::SqlDialect::Postgres, w, cx);
    }

    pub(super) fn export_sql_mysql(
        &mut self,
        _: &ExportSqlMysql,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_sql(dbml_analysis::SqlDialect::Mysql, w, cx);
    }

    pub(super) fn export_sql_sqlite(
        &mut self,
        _: &ExportSqlSqlite,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_sql(dbml_analysis::SqlDialect::Sqlite, w, cx);
    }

    pub(super) fn export_sql_sqlserver(
        &mut self,
        _: &ExportSqlSqlServer,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_sql(dbml_analysis::SqlDialect::SqlServer, w, cx);
    }

    pub(super) fn export_sql_oracle(
        &mut self,
        _: &ExportSqlOracle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_sql(dbml_analysis::SqlDialect::Oracle, w, cx);
    }

    pub(super) fn resolve_export_dir(
        project: Option<&PathBuf>,
        home: Option<&std::ffi::OsStr>,
        userprofile: Option<&std::ffi::OsStr>,
    ) -> PathBuf {
        project
            .cloned()
            .or_else(|| home.or(userprofile).map(PathBuf::from))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn linux_save_dialog_fallback(default_path: &std::path::Path) -> Option<PathBuf> {
        let default_str = default_path.to_string_lossy();
        if let Ok(out) = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                &format!("--filename={default_str}"),
            ])
            .output()
            && out.status.success()
        {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args(["--getsavefilename", &default_str, "*.sql|SQL files"])
            .output()
            && out.status.success()
        {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        None
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn linux_save_dialog_fallback(_default_path: &std::path::Path) -> Option<PathBuf> {
        None
    }
}

pub(super) fn export_write_hint(error: &std::io::Error) -> &'static str {
    if file_in_use(error) {
        return "O arquivo está em uso. Feche-o no outro aplicativo ou exporte com outro nome.";
    }
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "Sem permissão para gravar neste local. Escolha outra pasta."
        }
        std::io::ErrorKind::StorageFull => {
            "O disco está cheio. Libere espaço ou escolha outra pasta."
        }
        _ => "Não foi possível gravar o arquivo. Tente outro nome ou outra pasta.",
    }
}

pub(super) fn embed_svg_fonts(mut svg: String) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::fmt::Write as _;

    let mut style = String::from("<style>");
    for ((family, weight), font) in [
        ("Geist", 400),
        ("Geist", 500),
        ("Geist", 600),
        ("Geist Mono", 400),
        ("Geist Mono", 500),
    ]
    .into_iter()
    .zip(crate::FONTS)
    {
        let data = STANDARD.encode(font);
        let _ = write!(
            style,
            "@font-face{{font-family:'{family}';font-weight:{weight};src:url(data:font/ttf;base64,{data}) format('truetype')}}"
        );
    }
    style.push_str("</style>");
    if let Some((root, _)) = svg.split_once('>') {
        svg.insert_str(root.len() + 1, &style);
    }
    svg
}

/// Formatos de exportação de imagem.
#[derive(Clone, Copy)]
pub(super) enum ImageKind {
    Png,
    Jpeg,
    Svg,
}

impl ImageKind {
    const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Svg => "svg",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Svg => "SVG",
        }
    }
}
