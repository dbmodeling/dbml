//! Sessão de análise: guarda o documento DBML já analisado por versão de texto.
//!
//! As funções soltas (`parse_and_analyze`, `compute_scene`) reanalisam o texto inteiro a cada
//! chamada. O workbench chamava as duas a cada edição (duas análises) e `compute_scene` a cada
//! `mousemove` durante o arrasto (parse + análise + serialização da cena toda por evento).
//! A [`Session`] analisa **uma vez por versão de texto** e reaproveita o resultado:
//!
//! - [`Session::analyze`] e [`Session::compute_scene`] só reanalisam quando o texto mudou;
//! - [`Session::route_edges`] roteia apenas as arestas com as posições dadas, sem reparse.
//!
//! A lógica vive em tipos puros ([`AnalyzedDocument`], [`SessionCore`]) testáveis sem Wasm; a
//! classe `Session` exportada só converte de/para `JsValue`. As funções soltas continuam
//! existindo por compatibilidade (VS Code embute apenas a lista antiga de exports).

use crate::line_index::LineIndex;
use crate::scene::{
    auto_layout_schema_collapsed, compute_scene_collapsed, route_edges_collapsed,
    route_grouped_links_internal, route_lineage_edges_collapsed, translate_group_positions,
};
use crate::types::{
    AnalysisResult, GroupedLink, LayoutResult, NodeCoordinate, RoutedEdge, RoutedLineageEdge,
    SceneGeometry, WasmDiagnostic,
};
use crate::{compute_scene_internal, convert_diagnostic, enum_names, to_js_json};
use schema::{DetailConfig, Schema};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use wasm_bindgen::prelude::*;

/// Documento DBML analisado (schema + diagnósticos + enums) para uma versão exata do texto.
#[derive(Debug)]
pub struct AnalyzedDocument {
    source: String,
    schema: Schema,
    /// `schema` com as colunas escondidas pelo nível de detalhe; `None` = tudo visível.
    view: Option<Schema>,
    diagnostics: Vec<WasmDiagnostic>,
    enums: Vec<String>,
    /// Grupos recolhidos (#196): valem para a cena, as rotas e o auto-layout.
    collapsed: HashSet<String>,
    /// Slots do auto-layout, calculados sob demanda para tabelas sem posição em `route_edges`.
    auto_positions: OnceCell<HashMap<String, NodeCoordinate>>,
}

impl AnalyzedDocument {
    /// Analisa `source` (uma análise + lint; os enums saem do próprio schema).
    #[must_use]
    pub fn analyze(source: &str) -> Self {
        let schema = dbml_analysis::analyze(source);
        let line_index = LineIndex::new(source);
        let diagnostics = dbml_analysis::lint(source)
            .iter()
            .map(|d| convert_diagnostic(d, &line_index, source))
            .collect();
        let enums = enum_names(&schema);
        Self {
            source: source.to_string(),
            schema,
            view: None,
            diagnostics,
            enums,
            collapsed: HashSet::new(),
            auto_positions: OnceCell::new(),
        }
    }

    /// Texto a que esta análise corresponde.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Schema semântico.
    #[must_use]
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// Schema desenhado no canvas (colunas escondidas pelo nível de detalhe fora de `columns`).
    #[must_use]
    pub fn view(&self) -> &Schema {
        self.view.as_ref().unwrap_or(&self.schema)
    }

    /// Troca o nível de detalhe dos cartões; vale para a cena e as rotas seguintes.
    pub fn set_detail(&mut self, config: &DetailConfig) {
        self.view = (!config.is_empty()).then(|| self.schema.with_detail_config(config));
        self.auto_positions = OnceCell::new();
    }

    /// Troca o conjunto de grupos recolhidos; vale para a cena e as rotas seguintes.
    pub fn set_collapsed(&mut self, groups: &HashSet<String>) {
        if self.collapsed == *groups {
            return;
        }
        self.collapsed.clone_from(groups);
        self.auto_positions = OnceCell::new();
    }

    /// Grupos recolhidos que a cena aplica.
    #[must_use]
    pub fn collapsed(&self) -> &HashSet<String> {
        &self.collapsed
    }

    /// Mesmo resultado de `parse_and_analyze`.
    #[must_use]
    pub fn analysis(&self) -> AnalysisResult {
        AnalysisResult {
            schema: self.schema.clone(),
            diagnostics: self.diagnostics.clone(),
            enums: self.enums.clone(),
        }
    }

    /// Mesmo resultado de `compute_scene`, sem reanalisar o texto.
    #[must_use]
    pub fn scene(&self, provided: Option<&HashMap<String, NodeCoordinate>>) -> SceneGeometry {
        compute_scene_collapsed(self.view(), provided, &self.collapsed)
    }

    /// A cena com todos os grupos expandidos, sem tocar no estado salvo (Modo Comparar, D9).
    #[must_use]
    pub fn scene_expanded(
        &self,
        provided: Option<&HashMap<String, NodeCoordinate>>,
    ) -> SceneGeometry {
        compute_scene_internal(self.view(), provided)
    }

    /// Auto-layout do documento: os grupos recolhidos entram como blocos (D7) e `current` guia o
    /// arranjo interno deles. Não grava nada; quem chama decide aplicar as posições.
    #[must_use]
    pub fn auto_layout(
        &self,
        current: Option<&HashMap<String, NodeCoordinate>>,
    ) -> HashMap<String, NodeCoordinate> {
        auto_layout_schema_collapsed(self.view(), &self.collapsed, current)
    }

    /// Posições com as tabelas de `group` deslocadas por `(dx, dy)` (arrasto do bloco, D4).
    #[must_use]
    pub fn translate_group(
        &self,
        positions: &HashMap<String, NodeCoordinate>,
        group: &str,
        dx: f32,
        dy: f32,
    ) -> HashMap<String, NodeCoordinate> {
        translate_group_positions(self.view(), positions, group, dx, dy)
    }

    /// Roteia só as arestas com `positions` (chamado a cada quadro do arrasto): sem reparse,
    /// sem layout, sem grupos/enums. Tabelas ausentes de `positions` usam o slot do auto-layout.
    #[must_use]
    pub fn route_edges(&self, positions: &HashMap<String, NodeCoordinate>) -> Vec<RoutedEdge> {
        route_edges_collapsed(
            self.view(),
            &self.complete_positions(positions),
            &self.collapsed,
        )
    }

    /// Ligações agrupadas que tocam os blocos (#196), nas mesmas condições de [`Self::route_edges`].
    #[must_use]
    pub fn route_grouped_links(
        &self,
        positions: &HashMap<String, NodeCoordinate>,
    ) -> Vec<GroupedLink> {
        route_grouped_links_internal(
            self.view(),
            &self.complete_positions(positions),
            &self.collapsed,
        )
    }

    /// Como [`Self::route_edges`], para as arestas de linhagem (`Dep`).
    #[must_use]
    pub fn route_lineage_edges(
        &self,
        positions: &HashMap<String, NodeCoordinate>,
    ) -> Vec<RoutedLineageEdge> {
        if self.schema.deps.is_empty() {
            return Vec::new();
        }
        route_lineage_edges_collapsed(
            self.view(),
            &self.complete_positions(positions),
            &self.collapsed,
        )
    }

    fn complete_positions<'a>(
        &self,
        positions: &'a HashMap<String, NodeCoordinate>,
    ) -> Cow<'a, HashMap<String, NodeCoordinate>> {
        let complete = self
            .schema
            .tables
            .iter()
            .all(|t| positions.contains_key(&t.qualified_name()));
        if complete {
            return Cow::Borrowed(positions);
        }
        let mut merged = self
            .auto_positions
            .get_or_init(|| auto_layout_schema_collapsed(self.view(), &self.collapsed, None))
            .clone();
        merged.extend(positions.iter().map(|(k, v)| (k.clone(), *v)));
        Cow::Owned(merged)
    }
}

/// Cache de uma versão de texto: reanalisa somente quando o texto muda.
#[derive(Debug, Default)]
pub struct SessionCore {
    doc: Option<AnalyzedDocument>,
    detail: DetailConfig,
    collapsed: HashSet<String>,
    analyses: u32,
}

impl SessionCore {
    /// Documento da versão `source`; reaproveita o anterior se o texto for idêntico.
    pub fn update(&mut self, source: &str) -> &AnalyzedDocument {
        if self.doc.as_ref().is_some_and(|d| d.source == source) {
            return self
                .doc
                .get_or_insert_with(|| AnalyzedDocument::analyze(source));
        }
        self.analyses += 1;
        let mut doc = AnalyzedDocument::analyze(source);
        doc.set_detail(&self.detail);
        doc.set_collapsed(&self.collapsed);
        self.doc.insert(doc)
    }

    /// Nível de detalhe do diagrama e exceções por tabela, mantidos entre versões do texto. Não reanalisa.
    pub fn set_detail(&mut self, mut config: DetailConfig) {
        config.normalize();
        if config == self.detail {
            return;
        }
        if let Some(doc) = &mut self.doc {
            doc.set_detail(&config);
        }
        self.detail = config;
    }

    /// Grupos recolhidos, mantidos entre versões do texto. Não reanalisa.
    pub fn set_collapsed_groups(&mut self, groups: HashSet<String>) {
        if let Some(doc) = &mut self.doc {
            doc.set_collapsed(&groups);
        }
        self.collapsed = groups;
    }

    /// Último documento analisado, se houver.
    #[must_use]
    pub fn document(&self) -> Option<&AnalyzedDocument> {
        self.doc.as_ref()
    }

    /// Quantas análises completas já foram feitas (cada versão de texto conta uma).
    #[must_use]
    pub fn analysis_count(&self) -> u32 {
        self.analyses
    }
}

/// Lê posições vindas do JS; `undefined`/`null`/inválido viram `None`.
fn positions_from_js(value: &JsValue) -> Option<HashMap<String, NodeCoordinate>> {
    if value.is_undefined() || value.is_null() {
        None
    } else {
        serde_wasm_bindgen::from_value(value.clone()).ok()
    }
}

/// Sessão Wasm: analisa o DBML uma vez por versão de texto e roteia arestas sem reparse.
///
/// O JS deve chamar `free()` quando descartar a sessão (`Workbench.destroy()`).
#[wasm_bindgen]
#[derive(Debug, Default)]
pub struct Session {
    core: SessionCore,
}

#[wasm_bindgen]
impl Session {
    /// Cria uma sessão vazia.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Session {
        Session::default()
    }

    /// Mesmo retorno de `parse_and_analyze(source)`; reanalisa só se `source` mudou.
    ///
    /// # Errors
    ///
    /// Returns a [`JsValue`] error if JSON serialization fails.
    pub fn analyze(&mut self, source: &str) -> Result<JsValue, JsValue> {
        to_js_json(&self.core.update(source).analysis())
    }

    /// Nível de detalhe dos cartões: `{ default?: "full" | "keys_only" | "collapsed", tables?: { tabela: nível } }`
    /// (aceita também o formato legado `{ tabela: "keys" | "header" }`). Vale para `compute_scene` e as rotas
    /// seguintes, sem reanalisar.
    ///
    /// # Errors
    ///
    /// Returns a [`JsValue`] error if `levels_js` cannot be deserialized as a [`DetailConfig`].
    pub fn set_detail(&mut self, levels_js: JsValue) -> Result<(), JsValue> {
        let config: DetailConfig = serde_wasm_bindgen::from_value(levels_js)
            .map_err(|e| JsValue::from_str(&format!("set_detail: {e}")))?;
        self.core.set_detail(config);
        Ok(())
    }

    /// Grupos recolhidos (`string[]` com nomes de `TableGroup`): valem para `compute_scene`, as
    /// rotas e o auto-layout seguintes, sem reanalisar. Nome inexistente é ignorado; lista vazia
    /// expande tudo. O estado salvo (sidecar) é de quem chama.
    ///
    /// # Errors
    ///
    /// Returns a [`JsValue`] error if `groups_js` is not a list of strings.
    pub fn set_collapsed_groups(&mut self, groups_js: JsValue) -> Result<(), JsValue> {
        let groups: Vec<String> = serde_wasm_bindgen::from_value(groups_js)
            .map_err(|e| JsValue::from_str(&format!("set_collapsed_groups: {e}")))?;
        self.core.set_collapsed_groups(groups.into_iter().collect());
        Ok(())
    }

    /// Como `compute_scene`, mas com todos os grupos expandidos e sem alterar o estado da sessão:
    /// o Modo Comparar nunca esconde diferenças (D9).
    ///
    /// # Errors
    ///
    /// Returns a [`JsValue`] error if JSON serialization fails.
    pub fn compute_scene_expanded(
        &mut self,
        source: &str,
        positions_js: &JsValue,
    ) -> Result<JsValue, JsValue> {
        let provided = positions_from_js(positions_js);
        to_js_json(&self.core.update(source).scene_expanded(provided.as_ref()))
    }

    /// Auto-layout (`{ positions }`) com os grupos recolhidos como blocos (D7). `positions` são as
    /// posições atuais (guiam o arranjo interno dos grupos recolhidos); não altera nada na sessão.
    ///
    /// # Errors
    ///
    /// Returns a [`JsValue`] error if JSON serialization fails.
    pub fn auto_layout(
        &mut self,
        source: &str,
        positions_js: &JsValue,
    ) -> Result<JsValue, JsValue> {
        let current = positions_from_js(positions_js);
        let positions = self.core.update(source).auto_layout(current.as_ref());
        to_js_json(&LayoutResult { positions })
    }

    /// Posições com as tabelas de `group` deslocadas por `(dx, dy)`, para arrastar o bloco de um
    /// grupo recolhido (D4).
    ///
    /// # Errors
    ///
    /// Returns a [`JsValue`] error if there is no analysed document yet, `positions_js` is not
    /// a `{name: {x, y}}` object, or JSON serialization fails.
    pub fn translate_group(
        &self,
        positions_js: &JsValue,
        group: &str,
        dx: f32,
        dy: f32,
    ) -> Result<JsValue, JsValue> {
        let doc = self
            .core
            .document()
            .ok_or_else(|| JsValue::from_str("translate_group: nenhum documento analisado"))?;
        let positions = positions_from_js(positions_js)
            .ok_or_else(|| JsValue::from_str("translate_group: posições inválidas"))?;
        to_js_json(&doc.translate_group(&positions, group, dx, dy))
    }

    /// Ligações agrupadas (`GroupedLink[]`) que tocam os blocos, para `positions`, sem reanalisar.
    /// Exige `analyze`/`compute_scene` prévio.
    ///
    /// # Errors
    ///
    /// Same as `route_edges`.
    pub fn route_grouped_links(&self, positions_js: &JsValue) -> Result<JsValue, JsValue> {
        let doc = self
            .core
            .document()
            .ok_or_else(|| JsValue::from_str("route_grouped_links: nenhum documento analisado"))?;
        let positions = positions_from_js(positions_js)
            .ok_or_else(|| JsValue::from_str("route_grouped_links: posições inválidas"))?;
        to_js_json(&doc.route_grouped_links(&positions))
    }

    /// Mesmo retorno de `compute_scene(source, positions)`, reaproveitando a análise da versão.
    ///
    /// # Errors
    ///
    /// Returns a [`JsValue`] error if JSON serialization fails.
    pub fn compute_scene(
        &mut self,
        source: &str,
        positions_js: &JsValue,
    ) -> Result<JsValue, JsValue> {
        let provided = positions_from_js(positions_js);
        to_js_json(&self.core.update(source).scene(provided.as_ref()))
    }

    /// Arestas roteadas (`RoutedEdge[]`) para `positions`, sem reanalisar. Barato o bastante
    /// para rodar a cada quadro do arrasto. Exige `analyze`/`compute_scene` prévio.
    ///
    /// # Errors
    ///
    /// Returns a [`JsValue`] error if there is no analysed document yet, `positions_js` is not
    /// a `{name: {x, y}}` object, or JSON serialization fails.
    pub fn route_edges(&self, positions_js: &JsValue) -> Result<JsValue, JsValue> {
        let doc = self
            .core
            .document()
            .ok_or_else(|| JsValue::from_str("route_edges: nenhum documento analisado"))?;
        let positions = positions_from_js(positions_js)
            .ok_or_else(|| JsValue::from_str("route_edges: posições inválidas"))?;
        to_js_json(&doc.route_edges(&positions))
    }

    /// Arestas de linhagem (`RoutedLineageEdge[]`) para `positions`, nas mesmas condições de
    /// `route_edges`.
    ///
    /// # Errors
    ///
    /// Same as `route_edges`.
    pub fn route_lineage_edges(&self, positions_js: &JsValue) -> Result<JsValue, JsValue> {
        let doc = self
            .core
            .document()
            .ok_or_else(|| JsValue::from_str("route_lineage_edges: nenhum documento analisado"))?;
        let positions = positions_from_js(positions_js)
            .ok_or_else(|| JsValue::from_str("route_lineage_edges: posições inválidas"))?;
        to_js_json(&doc.route_lineage_edges(&positions))
    }

    /// Número de análises completas feitas por esta sessão (diagnóstico/testes).
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn analysis_count(&self) -> u32 {
        self.core.analysis_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int\n}\nEnum role { admin }\nRef: posts.user_id > users.id\n";

    fn pos(entries: &[(&str, f32, f32)]) -> HashMap<String, NodeCoordinate> {
        entries
            .iter()
            .map(|(k, x, y)| ((*k).to_string(), NodeCoordinate { x: *x, y: *y }))
            .collect()
    }

    #[test]
    fn one_analysis_per_text_version() {
        let mut s = SessionCore::default();
        assert_eq!(s.analysis_count(), 0);
        let _ = s.update(SRC);
        let _ = s.update(SRC);
        let _ = s.update(SRC);
        assert_eq!(s.analysis_count(), 1, "mesmo texto reaproveita a análise");
        let _ = s.update("Table other {\n  id int\n}\n");
        assert_eq!(s.analysis_count(), 2, "texto novo reanalisa uma vez");
    }

    #[test]
    fn detail_level_shrinks_cards_and_survives_edits_without_reanalysis() {
        use schema::DetailLevel::{Full, Header, Keys};
        use schema::DetailLevels;
        let mut s = SessionCore::default();
        let positions = pos(&[("users", 0.0, 0.0), ("posts", 600.0, 0.0)]);
        let full = s.update(SRC).scene(Some(&positions));
        s.set_detail(DetailConfig {
            default: Keys,
            tables: DetailLevels::from([("posts".into(), Header)]),
        });
        assert_eq!(s.analysis_count(), 1);
        let doc = s.update(SRC);
        let scene = doc.scene(Some(&positions));
        let posts = scene.tables.iter().find(|t| t.name == "posts").unwrap();
        assert!((posts.h - layout::card_h(0)).abs() < f32::EPSILON);
        assert_eq!(posts.hidden_columns, ["id", "user_id"]);
        assert_eq!(full.edges.len(), scene.edges.len(), "relação não some");
        assert!((scene.edges[0].ay - layout::HEADER_H / 2.0).abs() < f32::EPSILON);
        assert_eq!(doc.route_edges(&positions)[0].ay, scene.edges[0].ay);
        assert_eq!(doc.analysis().schema.tables[1].columns.len(), 2);

        let edited = s.update(&format!("{SRC}\n")).scene(Some(&positions));
        assert_eq!(edited.tables[1].hidden_columns.len(), 2);
        s.set_detail(DetailConfig {
            default: Full,
            tables: DetailLevels::new(),
        });
        let reset = s.document().unwrap().scene(None);
        assert_eq!(reset.tables[1].hidden_columns.len(), 0);
    }

    #[test]
    fn analysis_matches_the_free_functions() {
        let doc = AnalyzedDocument::analyze(SRC);
        let a = doc.analysis();
        assert_eq!(a.enums, extract_enums_from_dbml_ref(SRC));
        assert_eq!(a.schema.tables.len(), 2);
        assert_eq!(a.diagnostics.len(), dbml_analysis::lint(SRC).len());
        assert_eq!(doc.source(), SRC);
    }

    fn extract_enums_from_dbml_ref(src: &str) -> Vec<String> {
        crate::extract_enums_from_dbml(src)
    }

    #[test]
    fn scene_equals_compute_scene_internal() {
        let doc = AnalyzedDocument::analyze(SRC);
        let provided = pos(&[("users", 10.0, 20.0), ("posts", 500.0, 40.0)]);
        let a = serde_json::to_value(doc.scene(Some(&provided))).unwrap();
        let schema = dbml_analysis::analyze(SRC);
        let b = serde_json::to_value(compute_scene_internal(&schema, Some(&provided))).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn route_edges_matches_scene_edges_for_complete_positions() {
        let doc = AnalyzedDocument::analyze(SRC);
        let provided = pos(&[("users", 10.0, 20.0), ("posts", 500.0, 40.0)]);
        let scene = doc.scene(Some(&provided));
        let routed = doc.route_edges(&provided);
        assert_eq!(routed.len(), 1);
        assert_eq!(
            serde_json::to_value(&routed).unwrap(),
            serde_json::to_value(&scene.edges).unwrap()
        );
    }

    #[test]
    fn route_lineage_edges_follow_new_positions() {
        let doc = AnalyzedDocument::analyze(&format!("{SRC}\nDep: users -> posts\n"));
        let provided = pos(&[("users", 0.0, 0.0), ("posts", 600.0, 0.0)]);
        let left = doc.route_lineage_edges(&provided);
        assert_eq!(
            serde_json::to_value(&left).unwrap(),
            serde_json::to_value(doc.scene(Some(&provided)).lineage_edges).unwrap()
        );
        let right = doc.route_lineage_edges(&pos(&[("users", 600.0, 0.0), ("posts", 0.0, 0.0)]));
        assert!(left[0].ax < left[0].bx && right[0].ax > right[0].bx);
    }

    #[test]
    fn route_edges_follows_new_positions() {
        let doc = AnalyzedDocument::analyze(SRC);
        let left = doc.route_edges(&pos(&[("users", 0.0, 0.0), ("posts", 600.0, 0.0)]));
        let right = doc.route_edges(&pos(&[("users", 600.0, 0.0), ("posts", 0.0, 0.0)]));
        // a aresta nasce em `posts` (origem do Ref) e termina em `users`
        assert!(left[0].ax > left[0].bx, "posts à direita de users");
        assert!(right[0].ax < right[0].bx, "posts à esquerda de users");
    }

    #[test]
    fn route_edges_tolerates_missing_positions() {
        let doc = AnalyzedDocument::analyze(SRC);
        let edges = doc.route_edges(&pos(&[("users", 5.0, 5.0)]));
        assert_eq!(edges.len(), 1);
        let none = doc.route_edges(&HashMap::new());
        assert_eq!(none.len(), 1);
    }

    #[test]
    fn route_edges_does_not_reanalyse() {
        let mut s = SessionCore::default();
        let _ = s.update(SRC);
        let provided = pos(&[("users", 0.0, 0.0), ("posts", 400.0, 0.0)]);
        for i in 0..50 {
            let mut p = provided.clone();
            p.insert(
                "users".into(),
                NodeCoordinate {
                    x: i as f32,
                    y: 0.0,
                },
            );
            let _ = s.document().unwrap().route_edges(&p);
        }
        assert_eq!(s.analysis_count(), 1);
    }

    #[test]
    fn broken_source_keeps_a_usable_document() {
        let mut s = SessionCore::default();
        let doc = s.update("Table {");
        assert_eq!(
            doc.analysis().diagnostics.len(),
            dbml_analysis::lint("Table {").len()
        );
        assert!(doc.source().len() > 3);
        assert!(doc.route_edges(&HashMap::new()).is_empty());
    }
}
