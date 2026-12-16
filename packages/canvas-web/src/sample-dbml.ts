/** Esquema de exemplo completo exibido na ação "Ver exemplo" (#227 / #228). */
export const SAMPLE_DBML = `// Exemplo: loja online
// Mostra os principais recursos do DBML. Edite à vontade: o diagrama
// acompanha o texto, e o painel Problemas avisa de erros na hora.

Project loja {
  database_type: 'PostgreSQL'
  Note: 'Loja online de exemplo: clientes, catálogo, pedidos e avaliações.'
}

// Enum: lista fechada de valores, usada como tipo de coluna
Enum order_status {
  pending [note: 'Aguardando pagamento']
  paid
  shipped
  delivered
  cancelled
}

// TablePartial: campos repetidos, injetados com ~ nas tabelas
TablePartial timestamps {
  created_at timestamp [not null, default: \`now()\`]
  updated_at timestamp
}

// Relação 1-1: cada cliente tem no máximo um perfil
Table user_profiles [headercolor: #9e87e0] {
  user_id int [pk, ref: - users.id]
  phone varchar(20)
  birth_date date
  marketing_opt_in boolean [not null, default: false]
}

Table users [headercolor: #9e87e0, note: 'Clientes da loja'] {
  id int [pk, increment]
  email varchar(255) [unique, not null, pii: true] // propriedade própria
  name varchar(120) [not null]
  ~timestamps
}

Table categories {
  id int [pk, increment]
  name varchar(80) [unique, not null]
}

Table products {
  id int [pk, increment]
  sku varchar(40) [unique, not null]
  title varchar(200) [not null]
  price decimal(10,2) [not null, check: \`price >= 0\`]
  stock int [not null, default: 0]
  ~timestamps

  indexes {
    title
    (price, stock) [name: 'products_price_stock_idx']
  }
}

// N-N: produtos e categorias, ligados por uma tabela de junção
Table product_categories {
  product_id int [pk, ref: > products.id]
  category_id int [pk, ref: > categories.id]
}

Table orders {
  id int [pk, increment]
  user_id int [not null]
  status order_status [not null, default: 'pending']
  total decimal(10,2) [not null, default: 0]
  ~timestamps

  indexes {
    (user_id, created_at) [name: 'orders_user_date_idx']
  }
}

Table order_items {
  id int [pk, increment]
  order_id int [not null]
  product_id int [not null, ref: > products.id]
  quantity int [not null, default: 1, check: \`quantity > 0\`]
  unit_price decimal(10,2) [not null, note: 'Preço no momento da compra']

  indexes {
    (order_id, product_id) [unique]
  }
}

Table reviews {
  id int [pk, increment]
  product_id int [not null]
  user_id int [not null, ref: > users.id]
  rating int [not null, check: \`rating between 1 and 5\`]
  comment text
  ~timestamps
}

// Relações nomeadas, com regra de exclusão
Ref user_orders: orders.user_id > users.id
Ref order_lines: order_items.order_id > orders.id [delete: cascade]
Ref product_reviews: reviews.product_id > products.id [delete: cascade]

// Grupos: organizam o diagrama por área
TableGroup customers [color: #9e87e0] {
  users
  user_profiles
}

TableGroup sales [color: #5e9ae7] {
  orders
  order_items
}

TableGroup catalog [color: #4ab074] {
  products
  categories
  product_categories
  reviews
}

// Registros: dados de exemplo dentro do diagrama
records categories(id, name) {
  1, 'Livros'
  2, 'Eletrônicos'
}
`;
