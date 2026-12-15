# Spec Delta

## MODIFIED Requirements

### Requirement: Elegibilidade no macOS exige escrita dentro do bundle
No macOS, o sistema SHALL considerar a atualização possível pelo próprio bundle só se o processo puder escrever no bundle `.app` em execução e em cada diretório dentro dele, ou pelo pacote quando o bundle é a instalação do `.pkg` do app em `/Applications`. A verificação MUST NOT criar, alterar nem remover arquivos dentro do bundle.

#### Scenario: Bundle instalado pelo usuário
- **WHEN** o bundle e todos os seus diretórios pertencem ao usuário que roda o app
- **THEN** o sistema considera a atualização possível

#### Scenario: Pasta pai gravável não basta
- **WHEN** o usuário pode escrever em `/Applications`, mas não no bundle, e o bundle não é a instalação do `.pkg` do app
- **THEN** o sistema considera a atualização impossível

#### Scenario: Um diretório interno sem escrita
- **WHEN** o usuário pode escrever no bundle, mas um diretório dentro dele (por exemplo `Contents/MacOS`) não permite escrita
- **THEN** o sistema considera a atualização impossível

#### Scenario: Diretório gravável pelo grupo mas de outro dono
- **WHEN** um diretório do bundle (a raiz, por exemplo) é `root:admin 775`, o usuário é do grupo `admin` e o bundle não é a instalação do `.pkg` do app
- **THEN** o sistema considera a atualização impossível, porque o instalador precisa ajustar datas e permissões do diretório, e isso exige ser o dono

#### Scenario: Arquivo imutável no bundle
- **WHEN** algum item do bundle (arquivo, diretório ou link) tem a flag imutável ou só-anexar do macOS (por exemplo `chflags uchg`)
- **THEN** o sistema considera a atualização impossível

#### Scenario: A verificação não altera o bundle
- **WHEN** o sistema verifica a elegibilidade
- **THEN** o conteúdo do bundle e a assinatura de código continuam iguais

#### Scenario: Instalação pelo `.pkg` é elegível
- **WHEN** o bundle em execução é `/Applications/DB Modeling.app`, pertence ao `root` e está registrado no recibo `com.dbmodeling.app`
- **THEN** o sistema considera a atualização possível pelo pacote

#### Scenario: Usuário sem admin numa instalação pelo `.pkg`
- **WHEN** o usuário não pode escrever em `/Applications` e o bundle é a instalação do `.pkg` do app
- **THEN** o sistema considera a atualização possível pelo pacote

### Requirement: Instalação gerenciada pelo sistema no macOS
No macOS, quando o bundle pertence a outro usuário e não é a instalação do `.pkg` do app em `/Applications`, o sistema SHALL desativar a atualização pelo app com uma razão própria. A mensagem SHALL explicar como atualizar: pedir ao dono, ou reinstalar pelo `.dmg` ou pelo `.pkg`.

#### Scenario: Bundle de outro usuário
- **WHEN** o bundle pertence a outro usuário comum e não há recibo do `.pkg` para ele
- **THEN** o controle de atualização mostra a mensagem de instalação gerenciada, e não "Update failed"

#### Scenario: Cópia do root fora de `/Applications`
- **WHEN** o bundle em execução pertence ao `root`, mas não está em `/Applications/DB Modeling.app`
- **THEN** o controle mostra a mensagem de instalação gerenciada

#### Scenario: Recibo esquecido
- **WHEN** o bundle pertence ao `root` e o recibo `com.dbmodeling.app` foi removido
- **THEN** o controle mostra a mensagem de instalação gerenciada

#### Scenario: Recibo órfão
- **WHEN** o recibo existe, mas o bundle em `/Applications` foi substituído por uma cópia do usuário
- **THEN** o sistema trata o bundle como do usuário e atualiza pelo próprio bundle

#### Scenario: Mensagem traduzida
- **WHEN** o idioma da interface é inglês ou português
- **THEN** a mensagem de instalação gerenciada aparece no idioma escolhido

## ADDED Requirements

### Requirement: Cache limpo quando nenhuma atualização vai rodar
Quando nenhuma verificação vai rodar (atualização desativada, verificação automática desligada ou instalador não suportado), o sistema SHALL remover, na inicialização, as versões antigas do cache de atualizações, sem apagar o que outra instância do app estiver baixando.

#### Scenario: Versões antigas
- **WHEN** o app abre sem verificação prevista e o cache tem versões baixadas há mais de 24 horas
- **THEN** essas versões são removidas

#### Scenario: Outra instância baixando
- **WHEN** outra instância do app detém a trava de atualização
- **THEN** nada é removido do cache
