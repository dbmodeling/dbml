# Acesso remoto às Salas ao Vivo

Este guia mostra como deixar outras pessoas entrarem na sua sala ao vivo quando elas **não estão na
mesma rede** (ou nem sempre estão). Vale para as três modalidades: Desktop, Web (`dbml run`) e
VS Code. Para o desenho do protocolo, veja a ADR 0013 (salas, CRDT e E2EE) e a ADR 0014
(transporte P2P), em `openspec/adr/`.

Em qualquer modo, quem hospeda é o **Host**: só ele grava o `.dbml` e o sidecar no disco. Os
convidados entram por um link de **Editor** ou de **Viewer** (somente leitura).

## Qual modo usar

| Modo | Use quando | Precisa de | Quem vê o seu IP |
|---|---|---|---|
| **Só esta máquina** | Testar sozinho ou com outra janela na mesma máquina. | Nada. | Ninguém. |
| **Rede local / VPN** | Todos estão no mesmo Wi-Fi, escritório ou VPN (Tailscale, WireGuard). | Porta do Host liberada na rede. | Quem já está na rede. |
| **Túnel** | Convidados fora da sua rede e você não quer subir servidor. | Um túnel na frente do seu `localhost` (`cloudflared`, `ngrok`, Tailscale Funnel). | O provedor do túnel. |
| **Relay E2EE** | Convidados fora da sua rede e você (ou o time) tem um servidor com IP público. | Um `dbml relay` acessível e a URL dele. | O relay. |
| **Sala P2P (com relay de sinalização)** | Como o relay, mas você quer menos latência e menos tráfego passando pelo servidor. | Um relay (igual ao modo anterior). | Os participantes entre si, e o STUN. |
| **Sala P2P direta (sem servidor)** | Nenhum servidor disponível, ou você não quer nenhum terceiro. | Trocar um convite e um código de resposta com cada convidado. | Os participantes entre si, e o STUN. |

Os quatro primeiros modos funcionam exatamente como na v0.6: não abrem conexão direta e não mostram
nenhum aviso novo. **P2P é uma opção a mais**, que você escolhe ao hospedar.

Em todos os modos o conteúdo (texto, posições, cursores) é cifrado de ponta a ponta com
AES-256-GCM. Relay e túnel nunca veem o schema em claro (veja [Privacidade](#privacidade)).

## Como hospedar, por modalidade

### Desktop

1. Abra o schema e clique em **Ao vivo** (ilha de ferramentas do canvas, ou `Ctrl+K` e "Colaboração").
2. Em **Hospedar sala**, escolha o modo:
   - **Só esta máquina** ou **Rede local** (porta do Desktop escuta em todas as interfaces);
   - **Relay E2EE**: informe a URL do relay (e o segredo, se o relay exigir);
   - **Sala P2P (com relay de sinalização)**: informe a URL do relay;
   - **Sala P2P direta (sem servidor)**: não pede URL.
3. Clique em **Iniciar sala**, depois copie o link de Editor ou de Viewer.
4. Para túnel, rode o `cloudflared`/`ngrok` apontando para a porta mostrada no link local e envie o
   link com o endereço público do túnel no lugar do endereço local, mantendo o `#...` do final.

Entrar numa sala: **Colaboração: entrar em sala** na paleta (ou o campo de colar link no popover).

### Web (`dbml run`)

```bash
# Rede local / VPN: escuta em todas as interfaces
dbml run schema.dbml --share --host 0.0.0.0

# Relay E2EE
dbml run schema.dbml --share --relay https://relay.exemplo.com

# Relay que exige segredo (`dbml relay --secret`): flag ou variável DBML_RELAY_SECRET
dbml run schema.dbml --share --relay https://relay.exemplo.com --relay-secret "$SEGREDO"

# Sala P2P com relay de sinalização
dbml run schema.dbml --share --relay https://relay.exemplo.com --p2p

# Sala P2P (opt-in) com STUN personalizado; "" desliga o STUN
dbml run schema.dbml --share --p2p --stun stun:stun.exemplo.com:3478
dbml run schema.dbml --share --p2p --stun ""
```

- `--share` abre a sala na subida e imprime os links de convite. Sem `--share`, use o botão
  **Ao vivo** do workbench: o popover tem o mesmo seletor de modos (**Rede local**, **Relay E2EE**,
  **Sala P2P (com relay de sinalização)** e **Sala P2P direta (sem servidor)**).
- O arquivo é opcional. A ordem do alvo é: argumento > pasta/arquivo da sessão anterior (se ainda
  existe) > diretório atual. Quem só quer **entrar** numa sala roda `dbml run` numa pasta qualquer
  (sem `.dbml`): o servidor sobe com um documento vazio **só em memória** (nada é criado no disco
  até a primeira edição, que grava `schema.dbml` na pasta), a pasta vazia não vira
  "sessão anterior", e o convite é colado no popover **Ao vivo** ou em **Colaboração: entrar em sala**.
- Sem `--p2p`, a CLI não gera o `#h=`, não anuncia `p2p-v1` e não abre porta UDP.
- Para rodar o seu próprio relay: `dbml relay --host 0.0.0.0 --port 8080` (o `--secret` opcional
  exige `Authorization: Bearer` para registrar salas). Ponha-o atrás de TLS (proxy reverso) e, se
  houver proxy, use `--trust-proxy`.
- Atrás de um túnel ou proxy reverso, o `dbml run` precisa aceitar o domínio público:
  `--allowed-host meu-app.exemplo.com`.

### VS Code

Abra um `.dbml` e use a paleta (`Ctrl+Shift+P`), comandos **DB Modeling**:

| Comando | Para quê |
|---|---|
| `Host Live Room on Local Network` | Rede local. |
| `Host Live Room via Relay` | Relay (usa `dbmodeling.collabRelayUrl`). |
| `Collaboration: Host P2P Room` (`dbmodeling.collab.hostP2p`) | Escolhe "Sala P2P (com relay de sinalização)" ou "Sala P2P direta (sem servidor)". |
| `Join Live Room with Link` | Entrar com link normal ou convite direto. |
| `Collaboration: Toggle Direct Connection (P2P)` | Liga ou desliga a conexão direta na sala atual. |
| `Collaboration: Force Relay` | Derruba a conexão direta e segue só pelo relay. |
| `Collaboration: Invite Without Server` | Gera um convite de uso único (sala direta). |
| `Collaboration: Accept Guest Answer` | Cola o código de resposta de um convidado (sala direta). |

Configurações: `dbmodeling.collabDisplayName`, `dbmodeling.collabRelayUrl`,
`dbmodeling.collab.p2p.allowAsGuest` e `dbmodeling.collab.p2p.stunServers`.

Requisitos específicos de P2P no VS Code:

- **VS Code desktop** precisa da **CLI `dbml` instalada** (ou apontada em `dbmodeling.cliPath`). A
  extensão sobe o processo auxiliar `dbml rtc-edge` (subcomando interno, não use à mão), que fala
  WebRTC pela extensão. Sem a CLI, a sala continua funcionando pelo relay (WebSocket) e a
  extensão mostra uma dica para instalar a CLI.
- **vscode.dev e VS Code para a Web** não rodam processos: ficam sempre **via relay**. Hospedar
  sala P2P ou sala direta não está disponível neles; entrar numa sala P2P funciona, só que pelo relay.
- Na extensão, o convite da sala direta vai para a **área de transferência** (não há QR).

## Sala P2P (com relay de sinalização)

O convidado entra pelo relay como em qualquer sala. Depois do primeiro sync, os dois lados
negociam uma conexão direta (WebRTC DataChannel) com o Host. Se der certo, os dados passam a ir
direto e o relay só apresenta os participantes; se der errado, **nada muda**: a sala segue pelo relay.

O status aparece no painel da sala, na barra de status e por participante:

| Status | Significado |
|---|---|
| `Via relay` | Os dados passam pelo relay (estado inicial e fallback). |
| `Conectando direto…` | Negociando a conexão direta (até 10 s por tentativa; até 3 tentativas por sessão). |
| `Direto (P2P)` | Os dados vão direto entre você e o Host. |

Se a conexão direta cair, os dados voltam ao relay sozinhos, sem perder edições. O botão **Forçar
via relay** (ou o comando `Colaboração: forçar via relay`) volta ao relay manualmente.

Topologia: é uma estrela. Cada convidado se liga **só ao Host**, e o Host repassa o tráfego aos
outros. Convidados que ficaram só no relay (por exemplo, vscode.dev) e convidados diretos
convivem na mesma sala.

## Sala P2P direta (sem servidor)

Não há relay nem WebSocket: o convidado e o Host trocam dois textos por qualquer canal (chat,
e-mail, QR).

1. **Host:** escolha **Sala P2P direta (sem servidor)** e **Iniciar sala**. Depois use
   **Convidar sem servidor** (**Convidar Editor** ou **Convidar Viewer**). O painel mostra o convite
   (texto e QR) e o tempo de validade.
2. **Host:** envie o convite ao convidado.
3. **Convidado:** cole o convite em **Entrar em sala**. O app verifica a assinatura do Host e mostra um
   **código de resposta** (`dbml-answer:...`, texto e QR).
4. **Convidado:** devolva o código de resposta ao Host.
5. **Host:** cole o código em **Colar código de resposta** e clique em **Aceitar resposta**
   (VS Code: `Collaboration: Accept Guest Answer`). A conexão sobe e o convidado vê o documento.

Regras:

- **Uso único:** cada convite vale para **um** convidado. Para cada pessoa, gere um convite novo.
  Se alguém usar o convite antes do convidado legítimo, o legítimo vê "Convite já usado"; o Host
  vê quem está conectado e pode expulsar.
- **Validade de 10 minutos:** depois disso, o Host precisa gerar outro convite ("Convite
  expirado — gere um novo"). Enquanto o convite está aberto, o Host mantém o mapeamento de NAT vivo.
- **Sem fallback:** se a conexão direta falhar (UDP bloqueado, NAT restritivo), **não existe outro
  caminho**. A interface diz isso e oferece gerar um convite novo.
- **Reconexão:** quedas curtas se recuperam sozinhas, e uma troca de rede com a conexão ainda viva
  é renegociada dentro da própria conexão.
- **Retentativas automáticas (sem trocar convite de novo):** se a conexão não abrir depois que o Host
  aceita a resposta, ou cair de vez com a conexão já aberta, o Desktop, a CLI (`dbml run`) e o VS
  Code recriam a conexão sozinhos até **3 vezes** (esperas de 2 s, 5 s e 10 s), reaproveitando o
  convite e a resposta já trocados. O convidado vê "Tentando de novo (2/3)…"; o Host vê o
  participante sair e voltar. Antes da primeira abertura, as tentativas só valem dentro da validade
  do convite. Se o convidado trocou de rede no meio, o endereço novo é descoberto de novo (STUN) e
  aceito pelo Host na primeira checagem. Se nenhuma tentativa conectar, aparece "Não foi possível
  conectar. Gere um convite novo.". Outros convites abertos não são afetados.
- **Limite das retentativas:** elas não atravessam o que impede a conexão direta. Com UDP bloqueado
  ou com os dois lados atrás de NAT simétrico/CGNAT, nenhuma tentativa conecta; nesse caso use a
  **Sala P2P com relay de sinalização** ou um relay/TURN.
- **Convidado no navegador:** o navegador não permite fixar as credenciais da conexão nem recriá-la
  sem trocar códigos de novo. Antes da primeira abertura ele espera o Host (inclusive as
  retentativas do Host) até a validade do convite, mesmo que o navegador marque a conexão como
  falha enquanto o Host ainda não colou a resposta. Depois de aberta, uma queda que não se recupere
  sozinha exige um convite novo ("Conexão perdida — peça um novo convite").
- **Limite de convites abertos:** no máximo 16 convites pendentes por sala. O limite de
  participantes da sala é 32.
- **QR:** o convite cabe num QR de tamanho comum. Se o convite ficar grande demais (muitos
  endereços de rede), use o texto.

## STUN

Para dois computadores atrás de roteadores se acharem, cada um precisa descobrir o **próprio
endereço público**. Quem faz isso é um servidor STUN.

- **Padrão:** dois servidores públicos, `stun:stun.cloudflare.com:3478` e
  `stun:stun.l.google.com:19302`.
- **O que o STUN vê:** o seu endereço IP e porta (e o de quem pergunta), e o instante da consulta.
  Ele **não vê** o conteúdo da sala, o schema ou o link de convite: o STUN só responde "seu endereço
  é X".
- **Não há TURN:** nenhum servidor retransmite dados P2P. Se a rede não permitir a conexão direta,
  a Sala P2P com relay cai para o relay e a sala direta falha.
- **Como desligar:** a lista vazia desliga o STUN. Sem STUN, o P2P só funciona quando os dois lados
  alcançam o endereço um do outro (mesma LAN/VPN).

| Onde | Como configurar |
|---|---|
| CLI | `--stun stun:host:porta` (repetível ou separado por vírgula); `--stun ""` desliga. |
| Web (workbench) | Campo **Servidores STUN** no popover da sala (um por linha; vazio desliga), em `collab.p2p.stunServers`. |
| Desktop | `collab.p2p.stunServers` em `settings.txt` (`<pasta de configuração>/db-modeling/settings.txt`): lista separada por vírgula, até 4 servidores; vazio ou `[]` desliga. |
| VS Code | `dbmodeling.collab.p2p.stunServers` (lista; `[]` desliga). |

Para entrar em salas P2P **sem** aceitar conexão direta (e ficar só no relay), desligue
`collab.p2p.allowAsGuest` (`dbmodeling.collab.p2p.allowAsGuest` no VS Code; "Permitir conexão
direta (P2P) ao entrar" no popover Web). O padrão é ligado.

## Privacidade

- **IP exposto:** numa Sala P2P (nas duas variantes), **os participantes veem o seu IP público, e
  você vê o deles**, e o servidor STUN vê o IP de ambos. Por isso o app mostra, sem modal, o aviso
  "Conexão direta: os participantes veem seu IP." ao hospedar e ao entrar. Se isso não serve para a
  sua situação, use relay ou túnel, ou **Forçar via relay**.
- **Criptografia de ponta a ponta:** o conteúdo da sala é cifrado com AES-256-GCM **por cima** da
  criptografia do WebRTC (DTLS). Os bytes enviados pela conexão direta são os mesmos do relay.
- **Onde fica a chave:** o link de convite carrega a chave da sala em `#k=` e, em Sala P2P, a chave
  pública de identidade do Host em `#h=`. Tudo depois do `#` fica no fragmento da URL, que o
  navegador não envia a nenhum servidor. O relay e o túnel nunca recebem a chave.
- **Anti-impostor:** o Host assina a resposta da conexão com a chave de `#h=`. Quem estiver entre
  você e o Host (inclusive o relay) não consegue se passar por ele.
- **Link vazado é acesso:** quem tem o link completo entra na sala com o papel dele. Trate o link
  como uma senha; para dar só leitura, envie o de **Viewer**. Na sala direta, o convite é de uso
  único, mas um convite interceptado e usado primeiro também dá acesso.
- **Sala sem `#k=`:** não é cifrada e **não** tenta P2P. Peça sempre o link completo.

## Problemas comuns

| Sintoma | Causa provável | O que fazer |
|---|---|---|
| Fica em `Via relay` e nunca vira `Direto (P2P)` | UDP bloqueado, NAT restritivo ou STUN desligado. | Nada: a sala funciona via relay. Teste outra rede, ou libere UDP de saída. |
| NAT simétrico (alguns roteadores móveis e redes corporativas) | A conexão direta não consegue abrir (não há TURN). | Sala P2P com relay: segue via relay. Sala direta: não funciona nessa rede; use relay ou túnel. |
| "sem rota de rede" no convite ou na resposta | O convite não tem nenhum endereço alcançável (sem rede, só loopback ou STUN desligado e redes diferentes). | Conecte o Host à rede, ligue o STUN (ou use a mesma LAN/VPN) e gere um convite novo. |
| "Convite expirado — gere um novo" | Passaram mais de 10 minutos. | O Host gera outro convite. |
| "Convite já usado" | O convite de uso único já foi aceito. | Gere um convite novo para esse convidado. |
| "Convite inválido ou adulterado" | Texto cortado ao colar, ou o convite foi alterado. | Copie de novo, inteiro. Confira se o chat não quebrou o texto. |
| "Conexão perdida — peça um novo convite" | A conexão direta caiu de vez (sala direta). | O Host gera um convite novo. |
| Firewall corporativo | Bloqueia UDP e/ou STUN. | Use relay ou túnel (portas 443/80 costumam passar). |
| Windows/macOS pergunta "permitir conexões de entrada" | O Host abriu uma porta UDP para a conexão direta. | Permita na rede em que você confia (privada), ou use outro modo. Negar não quebra salas via relay. |
| VS Code mostra a dica para instalar a CLI | A CLI `dbml` não foi encontrada. | Instale a CLI ou configure `dbmodeling.cliPath`. Sem ela a sala segue pelo relay. |
| Convidado no vscode.dev nunca fica direto | vscode.dev não roda processos. | Esperado: ele fica via relay, e funciona na mesma sala. |
| Relay antigo | Relays de versões anteriores ignoram o P2P. | A sala funciona igual, via relay. Atualize o relay para habilitar o P2P. |

Se nada disso resolver, **Forçar via relay** devolve a sala ao caminho que sempre funciona
(Sala P2P com relay) ou, na sala direta, gere um convite novo.
