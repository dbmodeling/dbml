//! Grupos recolhidos: nós e ligações visíveis (#196).
//!
//! Função pura que transforma schema, retângulos das tabelas (já com o nível de detalhe da #15
//! aplicado) e o conjunto de grupos recolhidos em nós visíveis (tabelas e blocos) e ligações
//! visíveis. Desenho, hit-test, rotas, minimapa e export consomem este resultado, para que haja
//! uma única fonte de geometria. O recolhimento prevalece sobre o nível de detalhe da tabela, que
//! volta a valer ao expandir, e nunca move tabelas.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use schema::Schema;

use crate::{CARD_W, Rect};

/// Largura fixa do bloco de um grupo recolhido, em pixels de mundo.
pub const GROUP_BLOCK_W: f32 = CARD_W;
/// Altura fixa do bloco de um grupo recolhido, em pixels de mundo.
pub const GROUP_BLOCK_H: f32 = 96.0;

/// Identifica um nó visível: uma tabela ou o bloco de um grupo recolhido.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NodeId {
    /// Tabela visível, pelo nome qualificado (`schema.tabela` ou `tabela`).
    Table(String),
    /// Bloco de um grupo recolhido, pelo nome do grupo.
    GroupBlock(String),
}

/// Nó desenhado no canvas.
#[derive(Debug, Clone, PartialEq)]
pub enum VisibleNode {
    /// Tabela fora de qualquer grupo recolhido.
    Table {
        /// Nome qualificado da tabela.
        name: String,
        /// Retângulo da tabela no mundo.
        rect: Rect,
    },
    /// Bloco que substitui as tabelas de um grupo recolhido.
    GroupBlock {
        /// Nome do grupo.
        group: String,
        /// Retângulo do bloco: canto superior esquerdo da caixa das tabelas, tamanho fixo.
        rect: Rect,
        /// Cor do grupo (`[color: #hex]`), se houver.
        color: Option<String>,
        /// Quantidade de tabelas escondidas pelo bloco.
        table_count: usize,
    },
}

impl VisibleNode {
    /// Identificador do nó.
    #[must_use]
    pub fn id(&self) -> NodeId {
        match self {
            Self::Table { name, .. } => NodeId::Table(name.clone()),
            Self::GroupBlock { group, .. } => NodeId::GroupBlock(group.clone()),
        }
    }

    /// Retângulo do nó no mundo.
    #[must_use]
    pub const fn rect(&self) -> Rect {
        match self {
            Self::Table { rect, .. } | Self::GroupBlock { rect, .. } => *rect,
        }
    }
}

/// Significado de uma ligação visível; relações e linhagem nunca se misturam (D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LinkKind {
    /// Relação (`Ref`).
    Relation,
    /// Linhagem de dados (`Dep`).
    Lineage,
}

/// Origem de uma ligação: índice da relação ou da aresta de linhagem no schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefId {
    /// Índice em `Schema::refs`.
    Relation(usize),
    /// Aresta `edge` da declaração `dep` em `Schema::deps`.
    Lineage {
        /// Índice em `Schema::deps`.
        dep: usize,
        /// Índice em `Dep::edges`.
        edge: usize,
    },
}

/// Ligação entre dois nós visíveis.
///
/// Quando um dos lados é um bloco, as relações para o mesmo par de nós viram uma só ligação com
/// `refs.len()` como contador (D5); a ligação agrupada não mostra cardinalidade nem é editável.
/// Entre duas tabelas cada relação continua sendo uma ligação própria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleLink {
    /// Nó de origem (da primeira relação do par).
    pub from: NodeId,
    /// Nó de destino (da primeira relação do par).
    pub to: NodeId,
    /// Relação ou linhagem.
    pub kind: LinkKind,
    /// Relações ou arestas representadas por esta ligação, na ordem do schema.
    pub refs: Vec<RefId>,
}

impl VisibleLink {
    /// Número de relações agrupadas; só é exibido como contador quando maior que 1.
    #[must_use]
    pub fn count(&self) -> usize {
        self.refs.len()
    }
}

/// Resultado de [`visible_graph`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VisibleGraph {
    /// Tabelas visíveis (ordem do schema) seguidas dos blocos (ordem dos grupos).
    pub nodes: Vec<VisibleNode>,
    /// Ligações visíveis: relações primeiro, depois linhagem, cada uma na ordem do schema.
    pub links: Vec<VisibleLink>,
    owner: HashMap<String, String>,
}

impl VisibleGraph {
    /// Nó que representa `table` (nome qualificado): a própria tabela ou o bloco do grupo
    /// recolhido que a esconde. Serve a hit-test, seleção e presença.
    #[must_use]
    pub fn node_of_table(&self, table: &str) -> NodeId {
        self.owner.get(table).map_or_else(
            || NodeId::Table(table.to_owned()),
            |group| NodeId::GroupBlock(group.clone()),
        )
    }
}

/// Calcula nós e ligações visíveis.
///
/// `rects` traz o retângulo de cada tabela pelo nome qualificado; tabelas sem retângulo são
/// ignoradas. `collapsed` traz nomes de grupos: nome inexistente é ignorado e grupo sem tabelas
/// posicionadas não gera bloco (D12). Uma tabela em mais de um grupo recolhido fica com o
/// primeiro, na ordem do schema. Sem grupos recolhidos, cada tabela e cada relação ou aresta de
/// linhagem resolvida vira um nó ou uma ligação própria, sem alteração.
#[must_use]
pub fn visible_graph<S1: BuildHasher, S2: BuildHasher>(
    schema: &Schema,
    rects: &HashMap<String, Rect, S1>,
    collapsed: &HashSet<String, S2>,
) -> VisibleGraph {
    let mut owner: HashMap<String, String> = HashMap::new();
    let mut blocks: Vec<VisibleNode> = Vec::new();
    for group in schema.groups.iter().filter(|g| collapsed.contains(&g.name)) {
        let mut members: Vec<Rect> = Vec::new();
        for name in &group.tables {
            let Some(table) = schema.table(name) else {
                continue;
            };
            let qualified = table.qualified_name();
            let (Some(rect), false) = (rects.get(&qualified), owner.contains_key(&qualified))
            else {
                continue;
            };
            owner.insert(qualified, group.name.clone());
            members.push(*rect);
        }
        if members.is_empty() {
            continue;
        }
        let x = members.iter().map(|r| r.x).fold(f32::MAX, f32::min);
        let y = members.iter().map(|r| r.y).fold(f32::MAX, f32::min);
        blocks.push(VisibleNode::GroupBlock {
            group: group.name.clone(),
            rect: Rect {
                x,
                y,
                w: GROUP_BLOCK_W,
                h: GROUP_BLOCK_H,
            },
            color: group.color.clone(),
            table_count: members.len(),
        });
    }

    let mut nodes: Vec<VisibleNode> = schema
        .tables
        .iter()
        .filter_map(|t| {
            let name = t.qualified_name();
            if owner.contains_key(&name) {
                return None;
            }
            let rect = *rects.get(&name)?;
            Some(VisibleNode::Table { name, rect })
        })
        .collect();
    nodes.extend(blocks);

    let node_of = |table: &str| -> Option<NodeId> {
        let qualified = schema.table(table)?.qualified_name();
        if let Some(group) = owner.get(&qualified) {
            return Some(NodeId::GroupBlock(group.clone()));
        }
        rects
            .contains_key(&qualified)
            .then_some(NodeId::Table(qualified))
    };
    let relations = schema.refs.iter().enumerate().filter_map(|(i, r)| {
        Some((
            node_of(&r.from.qualified_table())?,
            node_of(&r.to.qualified_table())?,
            LinkKind::Relation,
            RefId::Relation(i),
        ))
    });
    let lineage = schema.deps.iter().enumerate().flat_map(|(dep, d)| {
        let node_of = &node_of;
        d.edges.iter().enumerate().filter_map(move |(edge, e)| {
            Some((
                node_of(&e.upstream.qualified_table())?,
                node_of(&e.downstream.qualified_table())?,
                LinkKind::Lineage,
                RefId::Lineage { dep, edge },
            ))
        })
    });

    let mut links: Vec<VisibleLink> = Vec::new();
    let mut merged: HashMap<(LinkKind, NodeId, NodeId), usize> = HashMap::new();
    for (from, to, kind, id) in relations.chain(lineage) {
        let has_block =
            matches!(from, NodeId::GroupBlock(_)) || matches!(to, NodeId::GroupBlock(_));
        if !has_block {
            links.push(VisibleLink {
                from,
                to,
                kind,
                refs: vec![id],
            });
            continue;
        }
        if from == to {
            continue; // interna ao grupo recolhido
        }
        let key = if from <= to {
            (kind, from.clone(), to.clone())
        } else {
            (kind, to.clone(), from.clone())
        };
        if let Some(&idx) = merged.get(&key) {
            links[idx].refs.push(id);
        } else {
            merged.insert(key, links.len());
            links.push(VisibleLink {
                from,
                to,
                kind,
                refs: vec![id],
            });
        }
    }

    VisibleGraph {
        nodes,
        links,
        owner,
    }
}

#[cfg(test)]
mod tests {
    use schema::{Dep, DepEdge, DepEndpoint, Endpoint, Group, Ref, Table};

    use super::*;

    fn table(name: &str) -> Table {
        Table {
            name: name.to_owned(),
            ..Table::default()
        }
    }

    fn endpoint(table: &str) -> Endpoint {
        Endpoint {
            table: table.to_owned(),
            column: "id".to_owned(),
            columns: vec!["id".to_owned()],
            ..Endpoint::default()
        }
    }

    fn rel(from: &str, to: &str) -> Ref {
        Ref {
            from: endpoint(from),
            to: endpoint(to),
            ..Ref::default()
        }
    }

    fn group(name: &str, tables: &[&str]) -> Group {
        Group {
            name: name.to_owned(),
            tables: tables.iter().map(|t| (*t).to_owned()).collect(),
            color: Some("#589aed".to_owned()),
            ..Group::default()
        }
    }

    fn dep(from: &str, to: &str) -> Dep {
        let ep = |t: &str| DepEndpoint {
            table: t.to_owned(),
            ..DepEndpoint::default()
        };
        Dep {
            edges: vec![DepEdge {
                upstream: ep(from),
                downstream: ep(to),
            }],
            ..Dep::default()
        }
    }

    fn layout_of(names: &[&str]) -> HashMap<String, Rect> {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                (
                    (*n).to_owned(),
                    Rect {
                        x: 100.0 + 300.0 * i as f32,
                        y: 50.0 + 10.0 * i as f32,
                        w: CARD_W,
                        h: 120.0,
                    },
                )
            })
            .collect()
    }

    fn set(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    fn schema_of(names: &[&str]) -> Schema {
        Schema {
            tables: names.iter().map(|n| table(n)).collect(),
            ..Schema::default()
        }
    }

    #[test]
    fn doze_tabelas_viram_um_bloco_com_contador() {
        let names: Vec<String> = (0..12).map(|i| format!("t{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut s = schema_of(&refs);
        s.groups = vec![group("Cobranca", &refs)];
        let g = visible_graph(&s, &layout_of(&refs), &set(&["Cobranca"]));
        assert_eq!(g.nodes.len(), 1);
        let VisibleNode::GroupBlock {
            group,
            rect,
            color,
            table_count,
        } = &g.nodes[0]
        else {
            panic!("esperava bloco");
        };
        assert_eq!(group, "Cobranca");
        assert_eq!(*table_count, 12);
        assert_eq!(color.as_deref(), Some("#589aed"));
        assert_eq!(
            *rect,
            Rect {
                x: 100.0,
                y: 50.0,
                w: GROUP_BLOCK_W,
                h: GROUP_BLOCK_H
            }
        );
    }

    #[test]
    fn tres_relacoes_para_users_viram_uma_ligacao_com_tres_refs() {
        let mut s = schema_of(&["a", "b", "c", "users"]);
        s.groups = vec![group("G", &["a", "b", "c"])];
        s.refs = vec![rel("a", "users"), rel("b", "users"), rel("users", "c")];
        let g = visible_graph(&s, &layout_of(&["a", "b", "c", "users"]), &set(&["G"]));
        assert_eq!(g.links.len(), 1);
        let l = &g.links[0];
        assert_eq!(l.count(), 3);
        assert_eq!(l.kind, LinkKind::Relation);
        assert_eq!(l.from, NodeId::GroupBlock("G".into()));
        assert_eq!(l.to, NodeId::Table("users".into()));
        assert_eq!(
            l.refs,
            vec![RefId::Relation(0), RefId::Relation(1), RefId::Relation(2)]
        );
    }

    #[test]
    fn dois_blocos_ligam_por_uma_unica_linha() {
        let mut s = schema_of(&["a", "b", "c", "d"]);
        s.groups = vec![group("G1", &["a", "b"]), group("G2", &["c", "d"])];
        s.refs = vec![rel("a", "c"), rel("d", "b")];
        let g = visible_graph(&s, &layout_of(&["a", "b", "c", "d"]), &set(&["G1", "G2"]));
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.links.len(), 1);
        assert_eq!(g.links[0].count(), 2);
    }

    #[test]
    fn relacao_interna_ao_grupo_some() {
        let mut s = schema_of(&["a", "b", "x"]);
        s.groups = vec![group("G", &["a", "b"])];
        s.refs = vec![rel("a", "b"), rel("a", "x")];
        let g = visible_graph(&s, &layout_of(&["a", "b", "x"]), &set(&["G"]));
        assert_eq!(g.links.len(), 1);
        assert_eq!(g.links[0].refs, vec![RefId::Relation(1)]);
    }

    #[test]
    fn grupo_vazio_ou_inexistente_nao_gera_bloco() {
        let mut s = schema_of(&["a"]);
        s.groups = vec![group("Vazio", &[]), group("Fantasma", &["nao_existe"])];
        let rects = layout_of(&["a"]);
        let g = visible_graph(&s, &rects, &set(&["Vazio", "Fantasma", "NaoExiste"]));
        assert_eq!(g.nodes.len(), 1);
        assert!(matches!(g.nodes[0], VisibleNode::Table { .. }));
    }

    #[test]
    fn sem_recolhidos_saida_equivale_a_entrada() {
        let mut s = schema_of(&["a", "b", "c"]);
        s.groups = vec![group("G", &["a", "b"])];
        // duas relações para o mesmo par continuam separadas entre tabelas
        s.refs = vec![rel("a", "b"), rel("a", "b"), rel("b", "c")];
        s.deps = vec![dep("a", "c")];
        let rects = layout_of(&["a", "b", "c"]);
        let g = visible_graph(&s, &rects, &HashSet::new());
        assert_eq!(g.nodes.len(), 3);
        for (node, t) in g.nodes.iter().zip(&s.tables) {
            assert_eq!(node.id(), NodeId::Table(t.name.clone()));
            assert_eq!(node.rect(), rects[&t.name]);
        }
        assert_eq!(g.links.len(), 4);
        assert!(g.links.iter().all(|l| l.count() == 1));
        assert_eq!(g.links[3].kind, LinkKind::Lineage);
        assert_eq!(g.node_of_table("a"), NodeId::Table("a".into()));
    }

    #[test]
    fn linhagem_agrupa_a_parte_das_relacoes() {
        let mut s = schema_of(&["a", "x"]);
        s.groups = vec![group("G", &["a"])];
        s.refs = vec![rel("a", "x")];
        s.deps = vec![dep("a", "x")];
        let g = visible_graph(&s, &layout_of(&["a", "x"]), &set(&["G"]));
        assert_eq!(g.links.len(), 2);
        assert_eq!(g.links[0].kind, LinkKind::Relation);
        assert_eq!(g.links[1].kind, LinkKind::Lineage);
    }

    #[test]
    fn node_of_table_aponta_para_o_bloco() {
        let mut s = schema_of(&["a", "x"]);
        s.groups = vec![group("G", &["a"])];
        let g = visible_graph(&s, &layout_of(&["a", "x"]), &set(&["G"]));
        assert_eq!(g.node_of_table("a"), NodeId::GroupBlock("G".into()));
        assert_eq!(g.node_of_table("x"), NodeId::Table("x".into()));
    }

    #[test]
    fn tabela_qualificada_e_membro_por_nome_simples() {
        let s = Schema {
            tables: vec![Table {
                name: "users".into(),
                schema: Some("auth".into()),
                ..Table::default()
            }],
            groups: vec![group("Auth", &["users"])],
            ..Schema::default()
        };
        let rects = HashMap::from([(
            "auth.users".to_owned(),
            Rect {
                x: 5.0,
                y: 6.0,
                w: CARD_W,
                h: 80.0,
            },
        )]);
        let g = visible_graph(&s, &rects, &set(&["Auth"]));
        assert_eq!(g.nodes.len(), 1);
        assert_eq!(
            g.node_of_table("auth.users"),
            NodeId::GroupBlock("Auth".into())
        );
    }
}
