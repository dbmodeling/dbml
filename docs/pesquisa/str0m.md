# Pesquisa Técnica: `str0m`, Criptografia Cross-Platform e WebCrypto P-256

Data: 2026-12-09. Objetivo: subsidiar a implementação do transporte P2P WebRTC (`crates/collab`, `crates/collab-rtc`, `packages/canvas-web`) descrita em `openspec/changes/collab-p2p-webrtc/design.md` (§7 e §9).

## Aviso de método e pontos a conferir no build

- As informações abaixo foram obtidas via busca web em documentação oficial (`docs.rs`, `crates.io`, `lib.rs`, repositório `algesten/str0m`, MDN/WebCrypto). Não foi feita leitura direta linha a linha do código-fonte publicado no crates.io.
- Pontos marcados como **[conferir no rustdoc]** (assinaturas exatas de `Reliability`, `Rtc::accepts` e método de ICE restart em `SdpApi` na versão `0.26.0`) devem ser validados imediatamente ao adicionar `str0m = "0.26.0"` ao `Cargo.toml` e rodar `cargo doc --no-deps -p str0m`.

---

## 1. Versões exatas recomendadas (crates.io)

Nosso workspace usa `edition = "2024"`, `rust-version = "1.99"`, `serde = "1.0"`, `sha2 = "=0.11.1"`, `aes-gcm = "0.10"` e `getrandom = "0.3"` (`Cargo.toml`).

| Crate | Versão estável mais recente | Features recomendadas | Notas de compatibilidade |
|---|---|---|---|
| `str0m` | **`0.26.0`** | `default-features = false, features = ["rust-crypto"]` | Edition 2024, MSRV 1.85–1.89 (compatível com nosso `1.99`). Inclui `dimpl 0.9+`, follow de nominação ICE após NAT rebinding (`#1168`) e correções de parsing SDP sem panic (`#1159`). |
| `p256` | **`0.14.0`** | `features = ["ecdsa", "sha2"]` | Compatível com `sha2 = "=0.11.1"` já pinado no workspace (a série `0.13` usava `sha2 0.10`). Verificar no `Cargo.lock` se `ecdsa-core` é habilitado transitivamente por `ecdsa`. |
| `postcard` | **`1.2.0`** | `default-features = false, features = ["alloc"]` (ou `"use-std"`) | Compatível com `serde = "1.0"`. Usar `to_allocvec` / `from_bytes` para serializar o SDP compacto (§5.1 do design). |

### Bloco recomendado para `Cargo.toml` (workspace)

```toml
# Transporte P2P WebRTC (crates/collab & crates/collab-rtc)
str0m = { version = "0.26.0", default-features = false, features = ["rust-crypto"] }
p256 = { version = "0.14.0", features = ["ecdsa", "sha2"] }
postcard = { version = "1.2.0", default-features = false, features = ["alloc"] }
```

---

## 2. Backends de criptografia do `str0m` (evitar OpenSSL no Windows/Linux/macOS)

Desde a série `0.14.x`, o `str0m` desacoplou os provedores de criptografia em sub-crates modulares, usando o crate **`dimpl`** para a camada de protocolo DTLS (1.2 e 1.3):

| Feature Flag | Sub-crate | DTLS | Dependências nativas / Build | Plataformas |
|---|---|---|---|---|
| `aws-lc-rs` *(padrão)* | `str0m-aws-lc-rs` | `dimpl` + `aws-lc-rs` | **C/C++ (MSVC/Clang) + CMake + NASM no Windows** | Todas |
| **`rust-crypto`** *(recomendado)* | `str0m-rust-crypto` | `dimpl` + `RustCrypto` | **Nenhuma (100% Rust puro)** | **Todas (Linux, macOS, Windows)** |
| `openssl` | `str0m-openssl` | OpenSSL (só DTLS 1.2) | OpenSSL de sistema / `openssl-src` | Todas |
| `openssl-dimpl` | `str0m-openssl` | `dimpl` + primitivas OpenSSL | OpenSSL de sistema / `openssl-src` | Todas |
| `wincrypto` | `str0m-wincrypto` | `dimpl` + Windows CNG/SChannel | APIs nativas do Windows | Só Windows |
| `apple-crypto` | `str0m-apple-crypto` | `dimpl` + Apple CryptoKit | Frameworks Apple | Só macOS / iOS |

### Por que escolher `rust-crypto` (e não `aws-lc-rs` nem backends por SO)

1. **Zero fricção no Windows e CI:** `aws-lc-rs` (padrão do `str0m`) exige CMake e NASM no Windows para compilar assembly/C do AWS-LC, quebrando frequentemente builds locais e runners limpos. Com `rust-crypto`, `cargo build` funciona out-of-the-box nos 3 sistemas operacionais.
2. **Sem OpenSSL de sistema:** elimina completamente `libssl-dev` / `pkg-config` / `vcpkg` no Linux, macOS e Windows.
3. **Paridade entre plataformas:** um único backend DTLS (`dimpl` + `RustCrypto`) evita divergências sutis de comportamento entre `wincrypto` (Windows), `apple-crypto` (macOS) e `rust-crypto` (Linux).
4. **Custo de CPU desprezível para o nosso caso de uso:** nosso tráfego é DBML/Yrs/awareness (poucos KB/s por sala), não vídeo SRTP em alta taxa de bits; o overhead de Rust puro vs. assembly do AWS-LC é irrelevante aqui.

### Cuidados obrigatórios com feature flags

- **Desabilitar default features:** ao definir `default-features = false`, é **obrigatório** ativar pelo menos uma feature de cripto (ex.: `features = ["rust-crypto"]`), caso contrário a compilação falha (ou o `Rtc::new` entra em pânico por ausência de provedor).
- **Ordem de prioridade automática:** se alguma dependência transitiva ativar múltiplos backends simultaneamente, o `str0m` escolhe na ordem: `aws-lc-rs` → `rust-crypto` → `openssl-dimpl` → `openssl` → `apple-crypto` → `wincrypto`. Garantir via `cargo tree` que `aws-lc-rs` não seja puxado inadvertidamente pelo `str0m`.

---

## 3. DataChannel: `sync` (confiável/ordenado) e `presence` (`ordered: false`, `maxRetransmits: 0`)

No `str0m`, canais de dados ficam no módulo `str0m::channel`:

- **`ChannelConfig`**: struct de configuração com `label: String`, `ordered: bool`, `reliability: Reliability`, `negotiated: Option<u16>`, implementando `Default` (confiável e ordenado por padrão).
- **`Reliability`**: enum que espelha a especificação WebRTC DataChannel:
  - Confiável (padrão): retransmissões ilimitadas.
  - Parcialmente confiável por tentativas: `Reliability::MaxRetransmits(0)` (ou `Reliability::Rexmit(0)` — **[conferir no rustdoc]** da `0.26.0`).
  - Parcialmente confiável por tempo: `MaxPacketLifetime` / `Timed` (mutuamente exclusivo com `MaxRetransmits`, conforme especificação WebRTC).

### Criação de canais via SDP (`SdpApi`)

Para interoperar com navegadores (`RTCPeerConnection`), usamos negociação in-band via SDP/DCEP (`SdpApi`), não `DirectApi` (que exige pré-negociação out-of-band):

```rust
use str0m::channel::{ChannelConfig, Reliability};

let mut change = rtc.sdp_api();

// Canal "sync": confiável e ordenado (padrão)
let sync_cid = change.add_channel("sync".into());

// Canal "presence": não-ordenado, sem retransmissão (maxRetransmits: 0)
let presence_cfg = ChannelConfig {
    label: "presence".into(),
    ordered: false,
    reliability: Reliability::MaxRetransmits(0), // conferir variante exata na 0.26.0
    ..Default::default()
};
let presence_cid = change.add_channel_with_config("presence".into(), presence_cfg);

let (offer, pending) = change.apply()?;
```

### Ciclo de vida e envio/recebimento

- Eventos emitidos via `rtc.poll_output()` (`Output::Event(...)`):
  - `Event::ChannelOpen(ChannelId, String)` — canal aberto (identificar `"sync"` vs `"presence"` pelo `label`).
  - `Event::ChannelData(ChannelData)` — payload recebido (`data.id`, `data.binary`, `data.data`).
  - `Event::ChannelClose(ChannelId)` — canal fechado.
- Escrita:
  ```rust
  if let Some(mut ch) = rtc.channel(channel_id) {
      // Atenção: primeiro parâmetro é `binary: bool` (true para nossos frames binários!)
      ch.write(true, &frame_bytes)?;
  }
  ```

---

## 4. Backpressure: `buffered_amount` e `buffered_amount_low`

- O `str0m` expõe `Channel::buffered_amount(&self) -> usize` (introduzido na `v0.10.0`, PR `#688`), retornando o número de bytes enfileirados na camada SCTP aguardando transmissão/ACK.
- **Caveat crítico de API:** diferentemente da API `RTCDataChannel` do navegador (que possui `bufferedAmountLowThreshold` e dispara o evento assíncrono `bufferedamountlow`), o `str0m` adota um modelo síncrono Sans-I/O e **não expõe um evento `Event::ChannelBufferedAmountLow`** (nem `set_buffered_amount_low_threshold`) segundo a documentação consultada (**[conferir no rustdoc]** da `0.26.0` se foi adicionado recentemente).

### Como implementar o `RtcWriter` (§3 / achado I3 do design)

Como o ator de cada peer em `crates/collab-rtc` já dirige o loop `handle_input` → `poll_output`:

1. Antes de puxar o próximo frame do `mpsc::Receiver<OutboundFrame>`, verificar `channel.buffered_amount() < RTC_BUFFERED_HIGH_WATER`.
2. Se estiver acima do limite, pausar a leitura do `mpsc` (não drenar mais frames para o SCTP; deixar o `mpsc` limitado absorver até sua capacidade, e se encher no produtor, acionar a queda apenas do link RTC com fallback para WS).
3. A cada iteração em que `rtc.handle_input(Input::Receive(..))` (SACKs recebidos) ou `Output::Transmit(..)` avança o SCTP, reavaliar `channel.buffered_amount() <= RTC_BUFFERED_LOW_WATER` (histerese). Quando cair abaixo da marca baixa, retomar imediatamente o dreno do `mpsc`.

Esse padrão entrega **exatamente a mesma semântica de backpressure** que `bufferedAmount` + `bufferedamountlow` no navegador, sem depender de evento dedicado na biblioteca.

---

## 5. ICE Trickle, SDP e ICE Restart

### Candidatos locais e remotos (Trickle ICE)

- **Candidatos locais:**
  - Host: `Candidate::host(local_addr, "udp")?` → `rtc.add_local_candidate(c)`.
  - Server-reflexive (descoberto pelo nosso cliente STUN mínimo no mesmo socket): `Candidate::server_reflexive(srflx_addr, local_addr, "udp")?` → `rtc.add_local_candidate(c)`.
- **Candidatos remotos (trickle):**
  - Ao receber `FRAME_SIGNAL { kind: "ice", candidate, .. }`, descartar silenciosamente se contiver `.local` (mDNS do navegador, §7 do design).
  - Caso contrário, fazer parse da string SDP do candidato (`Candidate::from_sdp_string` — **[conferir nome exato no rustdoc]**) e chamar `rtc.add_remote_candidate(c)`.
- **Modo completo (não ICE-lite):** o `Rtc::new` / `Rtc::builder()` opera em modo ICE completo por padrão (não ativar `set_ice_lite(true)`), conforme exigido pelo §7 do design porque o Host também pode estar atrás de NAT.

### Invariante de mutação única (`Single-Mutation Invariant`)

O `str0m` exige uma invariante estrita: **após toda mutação em `&mut Rtc`** (`add_local_candidate`, `add_remote_candidate`, `sdp_api().apply()`, `accept_offer`, `accept_answer`, `channel.write`, `handle_input`), **é obrigatório drenar `rtc.poll_output()` completamente até receber `Output::Timeout(next_instant)`** antes da próxima mutação. Violar isso pode deixar a máquina de estados inconsistente.

### ICE Restart

- Suportado no nível SDP desde o `str0m 0.2.0`: o offerer (convidado no modo com relay; ou qualquer lado na renegociação in-band via canal `sync` no modo direto §5.1) gera um novo offer com credenciais ICE (`ice-ufrag` / `ice-pwd`) renovadas via `SdpApi`, e o lado passivo chama `rtc.sdp_api().accept_offer(new_offer)`.
- **[Conferir no rustdoc]** da `0.26.0` qual método específico de `SdpApi` força a rotação de `ice-ufrag`/`ice-pwd` quando não há mudança de `m-line` (para o convidado Desktop/sidecar iniciando ICE restart).
- Bônus da `0.26.0`: o PR `#1168` passou a seguir nominações ICE estilo libWebRTC após NAT rebinding, o que ajuda quedas breves de rede a se recuperarem sem precisar de ICE restart completo.

---

## 6. Demux multi-`Rtc` em um único socket UDP + coexistência com STUN próprio

O Host mantém **um único `tokio::net::UdpSocket`** (dual-stack quando disponível, porta efêmera) compartilhado por até `MAX_RTC_PEERS` instâncias `Rtc` **e** pelo cliente STUN mínimo usado para descobrir `srflx` e manter o mapeamento NAT (`STUN_KEEPALIVE_MS` na sala direta).

### Caveat sobre `Rtc::accepts(&Input)`

A busca retornou indicações conflitantes sobre se `Rtc::accepts(&Input)` existe como método público em `str0m::Rtc` na `0.26.0` (**[conferir no rustdoc]**). Mesmo se existir, fazer varredura linear `O(N)` em cada pacote recebido não é o melhor caminho rápido.

### Arquitetura de demux recomendada (RFC 7983 + tabela O(1))

Ao receber um datagrama `(buf, src_addr)` no socket UDP único:

1. **Detecção de pacote STUN** (RFC 5389 / RFC 7983: primeiro byte em `0..=3`, tamanho `>= 20`, magic cookie `0x2112A442` nos bytes `4..8`):
   - **Nosso próprio STUN Binding Response** (tipo `0x0101` ou erro `0x0111`): verificar os 12 bytes de **Transaction ID** (`buf[8..20]`) no `HashMap<[u8; 12], PendingStunQuery>`. Como geramos Transaction IDs aleatórios de 96 bits para nossas consultas aos servidores STUN públicos (Cloudflare/Google), **não há nenhuma colisão** com pacotes ICE de peers. Se casar, entregar ao cliente STUN e retornar.
   - **ICE STUN Binding Request de um peer** (tipo `0x0001`): extrair o atributo `USERNAME` (tipo `0x0006`, formato `<local_ufrag>:<remote_ufrag>`). Usar `local_ufrag` para encontrar o `PeerId` / `Rtc` correspondente em `HashMap<String, PeerId>` em `O(1)`, atualizar `addr_to_peer.insert(src_addr, peer_id)` (cobrindo candidatos `prflx` e NAT rebinding!) e entregar o pacote via `Input::Receive`.
2. **Pacotes DTLS (`buf[0]` em `20..=63`, carregando SCTP/DataChannels) e STUN Binding Responses de peers:**
   - Consultar `addr_to_peer.get(&src_addr)` em `O(1)` e entregar ao `Rtc` correspondente.
   - Se `src_addr` ainda não estiver mapeado (ex.: troca de porta NAT antes do próximo Binding Request), usar `rtc.accepts(&input)` como fallback sobre os `Rtc` ativos (se disponível na `0.26.0`), ou descartar o pacote com log `trace` (o peer reenvia STUN check/DTLS).

---

## 7. Interoperabilidade com Chrome, Firefox e Safari

| Ponto de interop | Comportamento nos navegadores | Mitigação no nosso design |
|---|---|---|
| **`a=max-message-size` (SCTP)** | Chrome/Edge anunciam ~256 KiB; Firefox aceita payloads maiores; Safari é mais restrito. Mismatch causa erro ou queda silenciosa em mensagens grandes. | **Decisão D7:** ignorar `a=max-message-size` e sempre fragmentar no canal `sync` em chunks de **16 KiB** (`FRAME_CHUNK = 0x06`). Totalmente portável entre os 3 navegadores e `str0m`. |
| **Candidatos mDNS (`.local`)** | Chrome, Firefox e Safari ofuscam IPs privados como `<uuid>.local` por padrão. Parsers de IP nativos falham ao receber `.local`. | **§7 do design:** descartar silenciosamente candidatos `.local` no `collab-rtc`. A conectividade vem via `prflx` (checks do convidado) ou `srflx`. |
| **Atributo DTLS `a=setup`** | Offers usam `a=setup:actpass`. **Answers NUNCA podem usar `actpass`** — devem escolher `active` ou `passive`, senão ambos os lados aguardam o `ClientHello` DTLS indefinidamente. | Na reconstrução do **SDP compacto** (§5.1): offer sempre reconstrói `a=setup:actpass`; answer usa o bit de `setup` para emitir `a=setup:active` (0) ou `a=setup:passive` (1). |
| **Reconstrução do SDP compacto** | Unified Plan é obrigatório em todos os navegadores. Safari é rigoroso com `a=group:BUNDLE 0`, `a=mid:0`, `a=sctp-port:5000` e **`a=end-of-candidates`** no modo sem trickle (sala direta). Firefox e Safari exigem quebras de linha **`\r\n` (CRLF)** (rejeitam `\n` puro). | Template fixo com CRLF estrito, `m=application 9 UDP/DTLS/SCTP webrtc-datachannel`, `c=IN IP4 0.0.0.0`, `a=group:BUNDLE 0`, `a=mid:0`, `a=sctp-port:5000`, `a=fingerprint:sha-256 ...`, `a=ice-ufrag:...`, `a=ice-pwd:...`, `a=candidate:...` e `a=end-of-candidates`. Validar com vetor golden nos 3 navegadores. |
| **Ordem/confiabilidade de DataChannel** | `maxRetransmits` e `maxPacketLifeTime` não podem coexistir; ambos os lados devem respeitar o perfil DCEP do canal `presence`. | Criar `presence` com `{ ordered: false, maxRetransmits: 0 }` (JS) / `ordered: false, Reliability::MaxRetransmits(0)` (Rust). |

---

## 8. ECDSA P-256 no WebCrypto (`SubtleCrypto`) e interop com Rust `p256`

### Suporte geral
`SubtleCrypto.sign` e `SubtleCrypto.verify` com `{ name: "ECDSA", hash: "SHA-256" }` e chave `{ name: "ECDSA", namedCurve: "P-256" }` têm **suporte universal** em Chrome, Firefox, Safari (macOS e iOS) e Node 22 (`crypto.webcrypto.subtle`).

### Formato de assinatura: IEEE P1363 (64 bytes `r || s`) vs. ASN.1 DER
- **WebCrypto** produz e exige exclusivamente o formato **raw IEEE P1363 de 64 bytes** (`r` 32 bytes big-endian concatenado com `s` 32 bytes big-endian).
- **Rust `p256`:**
  - `signature.to_bytes()` produz exatamente os **64 bytes `r || s`** (IEEE P1363).
  - `Signature::from_slice(&bytes_64)` lê diretamente os 64 bytes do WebCrypto.
- **Regra de protocolo:** usar **sempre** os 64 bytes `r || s` em base64url no campo `sig` (nunca `to_der()`). Nenhuma conversão ASN.1 é necessária em nenhum dos lados.

### CAVEAT CRÍTICO: Chave pública comprimida (33 B) vs. descomprimida (65 B) no Safari

O design (D12) coloca a chave pública do Host no link de convite como `#h=` em formato **ponto SEC1 comprimido (33 bytes: `0x02`/`0x03 || x`, 44 chars em base64url)**.

Porém, o suporte de `crypto.subtle.importKey("raw", ...)` varia entre navegadores:

| Formato SEC1 | Tamanho | Chrome / Edge | Firefox | Safari (macOS / iOS) |
|---|---|---|---|---|
| **Descomprimido** (`0x04 \|\| x \|\| y`) | 65 bytes | Sim | Sim | **Sim (universal)** |
| **Comprimido** (`0x02`/`0x03 \|\| x`) | 33 bytes | Sim (80+) | Sim (146+) | **NÃO** (`DOMException`) |

### Solução recomendada (zero dependências externas em TypeScript)

1. **Manter `#h=` como 33 bytes comprimidos em base64url** (mantém URLs e QR codes curtos, compatível com D12).
2. **Em Rust (`p256`):** `VerifyingKey::from_sec1_bytes(&bytes_33)` aceita nativamente 33 bytes comprimidos (e `verifying_key.to_encoded_point(true).as_bytes()` gera os 33 bytes comprimidos).
3. **Em TypeScript (`packages/canvas-web`):** antes de chamar `crypto.subtle.importKey("raw", ...)`, **sempre descomprimir os 33 bytes para 65 bytes (`0x04 || x || y`)** com ~25 linhas puras de `BigInt` (sem adicionar `@noble/curves` ao bundle):

```ts
// Constantes da curva NIST P-256 (secp256r1)
const P256_P = 0xffffffff00000001000000000000000000000000ffffffffffffffffffffffffn;
const P256_B = 0x5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604bn;
// Como p ≡ 3 (mod 4), a raiz quadrada modular é y = rhs^((p + 1) / 4) mod p
const P256_SQRT_EXP = (P256_P + 1n) >> 2n;

function modPow(base: bigint, exp: bigint, mod: bigint): bigint {
  let result = 1n;
  let b = ((base % mod) + mod) % mod;
  let e = exp;
  while (e > 0n) {
    if ((e & 1n) === 1n) result = (result * b) % mod;
    b = (b * b) % mod;
    e >>= 1n;
  }
  return result;
}

export function decompressP256PublicKey(compressed: Uint8Array): Uint8Array {
  if (compressed.length !== 33 || (compressed[0] !== 0x02 && compressed[0] !== 0x03)) {
    throw new Error("Chave P-256 comprimida inválida");
  }
  let x = 0n;
  for (let i = 1; i < 33; i++) x = (x << 8n) | BigInt(compressed[i]);
  if (x >= P256_P) throw new Error("Coordenada x fora do campo P-256");

  const rhs = (((x * x) % P256_P) * x - 3n * x + P256_B) % P256_P;
  const rhsPos = (rhs + P256_P) % P256_P;
  let y = modPow(rhsPos, P256_SQRT_EXP, P256_P);
  if ((y * y) % P256_P !== rhsPos) throw new Error("Ponto fora da curva P-256");

  const wantOdd = compressed[0] === 0x03 ? 1n : 0n;
  if ((y & 1n) !== wantOdd) y = P256_P - y;

  const out = new Uint8Array(65);
  out[0] = 0x04;
  out.set(compressed.subarray(1, 33), 1);
  for (let i = 64; i >= 33; i--) {
    out[i] = Number(y & 0xffn);
    y >>= 8n;
  }
  return out;
}
```

- **Teste obrigatório (vetor golden Rust ↔ TS):** gerar um par `SigningKey` em Rust (`p256`), exportar a chave comprimida (33 B) e uma assinatura (64 B), e validar no teste unitário do `packages/canvas-web` que `decompressP256PublicKey` + `crypto.subtle.importKey("raw", ...)` + `crypto.subtle.verify(...)` retorna `true`, e que adulterar qualquer byte retorna `false`.
