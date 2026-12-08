//! Constantes internas do módulo WebAssembly (`dbml-wasm`).

/// Prefixo impresso no `console.error` quando ocorre um pânico no módulo Wasm.
pub const PANIC_LOG_PREFIX: &str = "[dbml-wasm panic]";

/// Distância vertical entre o fim do cabeçalho do cartão e o topo da primeira linha de coluna.
pub const ROW_TOP_OFFSET: f32 = 4.0;
/// Folga mínima (px de mundo) entre as arestas e os cartões que elas contornam.
pub const ROUTE_GAP: f32 = 24.0;
/// Raio máximo (px de mundo) dos cantos arredondados do caminho SVG de uma aresta.
pub const EDGE_CORNER_RADIUS: f32 = 8.0;
/// Quantidade de colunas da grade onde os cartões de `Enum` são dispostos.
pub const ENUM_GRID_COLUMNS: usize = 4;
/// Espaço horizontal (px de mundo) entre cartões de `Enum` vizinhos na grade.
pub const ENUM_GAP_X: f32 = 48.0;
/// Espaço vertical (px de mundo) entre a última tabela e a primeira linha de `Enum`s.
pub const ENUM_BASE_GAP: f32 = 72.0;
