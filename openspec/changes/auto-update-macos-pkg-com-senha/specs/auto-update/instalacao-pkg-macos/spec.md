# Spec Delta

## Purpose

Define como o app Desktop instala uma atualização sobre uma instalação feita pelo pacote `.pkg` no macOS, pedindo a senha de administrador, sem mudar o dono do app instalado.

## ADDED Requirements

### Requirement: Atualização pelo pacote com senha de administrador
Numa instalação feita pelo `.pkg`, o sistema SHALL instalar a versão nova pelo pacote da mesma release, pedindo a senha de administrador pelo diálogo nativo do macOS. O app instalado MUST continuar pertencendo ao `root` e em `/Applications`.

#### Scenario: Atualização confirmada
- **WHEN** há versão nova pronta, o usuário escolhe instalar e informa a senha
- **THEN** a versão nova fica instalada em `/Applications`, o bundle continua do `root`, e a UI oferece reiniciar

#### Scenario: CLI acompanha
- **WHEN** a atualização termina
- **THEN** `dbml --version` no terminal mostra a versão nova

#### Scenario: Cópia do app em outro lugar
- **WHEN** existe outra cópia do app fora de `/Applications` (por exemplo em `~/Downloads`)
- **THEN** a atualização altera só `/Applications/DB Modeling.app` e a outra cópia fica intacta

### Requirement: Conferência da versão instalada
Depois do instalador do sistema terminar, o sistema SHALL conferir que o app em `/Applications` e o recibo do pacote estão na versão nova. Se não estiverem, MUST tratar como falha e MUST NOT oferecer reiniciar.

#### Scenario: Instalador conclui sem trocar o app
- **WHEN** o instalador do sistema termina com sucesso, mas a versão do app no disco não mudou
- **THEN** a UI mostra falha da atualização, sem "Reiniciar", e o motivo fica no log

### Requirement: Senha só quando o usuário escolhe instalar
O sistema SHALL pedir a senha só depois de o usuário escolher instalar uma atualização já baixada, pelo controle de atualização ou pela command palette. A verificação automática MUST NOT abrir o diálogo de senha, e o sistema MUST NOT instalar ao sair do app.

#### Scenario: Verificação automática
- **WHEN** a verificação automática encontra e baixa uma versão nova
- **THEN** o app avisa que a atualização está pronta para instalar, sem pedir senha

#### Scenario: Pela command palette
- **WHEN** há atualização pronta e o usuário roda o comando de instalar atualização pela command palette, só com o teclado
- **THEN** o diálogo de senha do sistema aparece

#### Scenario: Senha cancelada
- **WHEN** o usuário cancela o diálogo de senha
- **THEN** a UI mostra que a atualização foi cancelada (não "falha"), a atualização continua pronta para instalar e o diálogo não reaparece sozinho

#### Scenario: Reinício pendente preservado
- **WHEN** uma versão já instalada aguarda reinício e o usuário cancela a senha de uma versão mais nova
- **THEN** a opção de reiniciar na versão já instalada continua disponível

#### Scenario: App fechado com o diálogo aberto
- **WHEN** o usuário fecha o app enquanto o diálogo de senha está aberto
- **THEN** nada é instalado depois que o app sai

#### Scenario: Diálogo aguardando
- **WHEN** o diálogo de senha está aberto
- **THEN** a UI mostra que está aguardando a senha

### Requirement: Falhas de autorização sem repetição
Quando a autorização falha por um motivo que não é o cancelamento (por exemplo, bloqueio por gerenciamento do dispositivo), o sistema SHALL mostrar a falha, registrar o código no log e oferecer abrir o pacote no instalador do sistema. MUST NOT pedir a senha de novo sozinho.

#### Scenario: Autorização negada pelo sistema
- **WHEN** o sistema operacional recusa a elevação sem o usuário cancelar
- **THEN** a UI mostra a falha com a opção de abrir o pacote no instalador do sistema, e o código fica no log

### Requirement: Verificação feita com privilégio
O sistema SHALL conferir o SHA-256 do manifesto assinado (e o Team ID, em build assinado) numa cópia do pacote que só o administrador pode alterar, imediatamente antes de instalar. Se a conferência falhar, MUST NOT instalar.

#### Scenario: Pacote trocado com o diálogo aberto
- **WHEN** o pacote no cache do usuário é trocado enquanto o diálogo de senha está aberto
- **THEN** a conferência privilegiada falha, nada é instalado e o erro fica no log

### Requirement: Elevação isolada do ambiente do usuário
O comando elevado SHALL rodar com ambiente limpo e só com programas do sistema em caminhos absolutos. Nenhum dado vindo do app (caminhos, somas, textos) MUST ser executado como comando.

#### Scenario: Ambiente herdado do terminal
- **WHEN** o app foi aberto pelo terminal com `PATH`, `PERL5OPT` ou `DYLD_*` alterados e um `installer` falso em `~/.local/bin`
- **THEN** a instalação elevada usa só os programas do sistema e ignora essas variáveis

#### Scenario: Caminho com espaços ou aspas
- **WHEN** o caminho do cache contém espaços, aspas, `$` ou crases
- **THEN** a instalação funciona e nenhum trecho do caminho é executado como comando
