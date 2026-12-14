# Migração SQL e drift contra o banco

Como gerar o script que leva um banco de uma versão do esquema para outra, e como
descobrir onde um banco real difere do modelo DBML. *English: [migracao-e-drift.en.md](migracao-e-drift.en.md).*

O DB Modeling **gera** o script e **lê** o catálogo. Ele nunca executa a migração nem
escreve no banco.

## Na interface

| Ação | Desktop | Web (`dbml run`) | VS Code |
|---|---|---|---|
| Comparar com um banco | palette: *Comparar com banco de dados…* | palette: *Comparar com banco de dados* | *DB Modeling: Comparar com banco…* |
| Gerar migração | botão no painel do modo Comparar ou palette | idem | *DB Modeling: Gerar migração SQL…* |
| Trazer do banco para o modelo | por item (`B`) ou tudo | por item ou tudo | lista de marcar |

- No painel, **+** só existe no modelo e **−** só existe no banco.
- No Desktop e na Web, a migração parte da comparação aberta: o `HEAD` do git ou um banco. No
  VS Code, ela parte de outro arquivo `.dbml` ou da comparação com um banco.
- **Trazer para o modelo** edita o DBML com patches mínimos e vale um único desfazer.
- A comparação usa o catálogo lido na conexão. Depois de mudar o banco, compare de novo.

## Na CLI

```bash
# Migração entre duas versões do modelo
dbml diff antes.dbml depois.dbml --format sql --dialect postgres > up.sql
dbml diff antes.dbml depois.dbml --format sql --dialect postgres --down > down.sql

# Drift: o banco está em dia com o modelo?
DBML_PASSWORD=... dbml diff schema.dbml --against postgres://app@localhost/loja

# Script que põe o banco em dia com o modelo
dbml diff schema.dbml --against postgres://app@localhost/loja --password-stdin --format sql
```

- O código de saída é `0` sem diferenças, `1` com diferenças e `2` em caso de erro.
- Sem `--schema`, só entram na comparação os schemas que o modelo usa. Tabelas de controle de
  ferramentas de migração (como `_prisma_migrations`) são ignoradas, a menos que o modelo as
  declare.
- Passe a senha por `--password-stdin` ou `DBML_PASSWORD`, não na URL. Os relatórios mostram só
  o host e o banco.
- O Oracle gera migração entre arquivos, mas ainda não pode ser lido com `--against`.

## Renomeações

Um diff não distingue "renomear" de "remover e criar". Quando parecer uma renomeação, o script
avisa. Para manter os dados, declare-a com `--rename users.name=users.full_name`, ou com
**Foi renomeado** na interface.

## Antes de executar

Leia os avisos: o script comenta cada instrução que perde dados ou pode falhar (tabela ou coluna
removida, tipo estreitado, `not null` sem default, valor de enum removido). O down recria a
estrutura, mas **não devolve os dados apagados** pelo up.

Limites por dialeto:

- **SQLite:** exige a versão 3.35 ou mais nova. Mudanças que o `ALTER TABLE` não faz recriam a
  tabela, e os triggers e índices parciais dela se perdem. Se uma linha não couber na tabela nova, a
  cópia desfaz tudo e os dados ficam como estavam. No shell, rode com `sqlite3 -bail`, para parar
  no primeiro erro.
- **MySQL e SQL Server:** recusam renomear uma coluna usada por um check, e a comparação com o banco
  não lê os checks deles. Nesse caso o aviso pede para remover o check antes.
- **Oracle:** algumas mudanças de tipo só são aceitas com a coluna vazia.
- **Auto-incremento:** nem todo dialeto o muda numa coluna existente; nesse caso o aviso pede a
  mudança manual.

## Nomes de constraint no SQL exportado

Os nomes de constraints e índices gerados na exportação de SQL **mudaram**, para que o script de
migração consiga apontar para eles. Um banco criado com o SQL de uma versão anterior tem os nomes
antigos: gere a migração a partir **do banco** (`--against` ou *Comparar com banco de dados*), que
usa os nomes reais, e não de dois arquivos.
