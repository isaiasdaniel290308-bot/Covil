# Covil

Chat, voz e transmissão de tela para jogar com os amigos. Feito em Rust, leve (um único executável de ~27 MB), sem servidor central e sem conta na nuvem.

## Por que é seguro

- **Conta 100% local.** Não existe cadastro, e-mail nem servidor do Covil. Sua conta é um arquivo `.covil` no seu PC. Com senha, ele é cifrado com Argon2id + XChaCha20-Poly1305: sem a senha é só ruído. Não tem "esqueci a senha" — guarde-a bem (e faça backup pelo app).
- **Identidade criptográfica.** Cada conta tem uma chave Ed25519. Ao entrar num Covil você assina um desafio, então ninguém consegue se passar por você, mesmo usando o mesmo nome e foto.
- **Rede integrada e cifrada.** O Covil traz a própria rede P2P (biblioteca [Iroh](https://iroh.computer), em Rust), que faz o papel do Tailscale sem instalar nada nem criar conta. Tudo trafega em QUIC/TLS 1.3. O convite carrega a identidade criptográfica do Covil: a conexão só fecha com quem tem a chave secreta dele. O "código de segurança" no topo do chat é o mesmo para todos — se bater com o do anfitrião, está tudo certo.
- **Convite revogável e banimento.** O anfitrião pode revogar o convite (quem já entrou continua) e expulsar/banir pela chave da conta.
- **O que fica visível:** o anfitrião vê o seu IP (como em qualquer conexão P2P). Os servidores públicos de descoberta e retransmissão do Iroh (empresa n0) sabem que dois endereços se conectaram, mas não leem nada.

## Recursos do Nitro, de graça

- Envio de arquivos **sem limite de tamanho** (vai direto do PC do amigo, via anfitrião), com prévia de imagens no chat.
- **Emojis personalizados** (até 250 por Covil) usados com `:nome:`, inclusive como reação. Mensagem só de emoji aparece grande.
- **Perfil completo:** avatar, imagem de banner ou banner em degradê de duas cores, cor do nome, moldura no avatar, pronomes, bio, status com emoji e presença (online/ausente/não perturbe/invisível).
- **Temas personalizados:** 6 temas prontos (Meia-noite, AMOLED, Sertão, Neon, Floresta, Claro) e todas as cores editáveis, arredondamento, tamanho da interface, modo compacto.
- **Voz em alta qualidade:** Opus até 256 kbps (Discord grátis = 64), detecção de voz ou aperte-para-falar global (funciona com o jogo em tela cheia), volume individual por amigo, mutar/ensurdecer.
- **Soundboard ilimitado:** importe `.wav` ou `.opus` (até 15 s cada) e toque na sala de voz.
- **Transmissão de tela sem limite de qualidade** via Piik (abaixo).
- **Bot de música (DJ Covil)** que toca na sala de voz: YouTube, playlists do YouTube e playlists/álbuns do Spotify (abaixo).
- Mensagens de até 20 mil caracteres, editar, apagar, responder, reagir.

## Transmissão de tela (motor do Piik, cara do Covil)

A ligação fica no topo do chat, como no Discord: avatares grandes que acendem quando a pessoa fala, e as transmissões aparecem ali mesmo, dentro da janela do Covil.

Quem faz o trabalho pesado é o [Piik](https://github.com/TNTcraftHIM/Piik) (open source, MIT): captura nativa de tela ou janela, com som, P2P e até 20 espectadores. Mas a tela do Piik não aparece: o Covil roda a página dele num navegador embutido invisível (WebView2 no Windows), esconde tudo menos o vídeo e aperta os botões por você. O seletor de janelas, os controles e o "AO VIVO" são do Covil.

Para transmitir:

1. Na primeira vez, o Covil pede para instalar o motor (Piik v2.6.1, baixado do GitHub oficial e conferido por SHA-256).
2. Na ligação, clique no **📺**. Escolha a janela do jogo ou a tela inteira no seletor do Covil.
3. Pronto: você fica **AO VIVO** e a galera vê sua tela na ligação. Clique no 📺 de novo para parar.

Para assistir: clique na transmissão no palco da ligação, em "AO VIVO AGORA" na lateral ou em **Assistir na ligação** no chat. Arraste a divisória para dar mais espaço à ligação, ou use ⛶ para a ligação ocupar a tela toda.

O modo "só quem está na mesma casa" usa um certificado próprio do Piik, por isso esse abre no navegador normal. Se o Windows não tiver o "Microsoft Edge WebView2 Runtime" (Windows muito enxuto pode vir sem), o Covil cai para a janela antiga do Piik ou para o navegador.

## Bot de música (DJ Covil)

O DJ toca na sala de voz para todo mundo. Ele roda no PC do anfitrião, que instala os componentes uma vez em **Configurações → Música** (yt-dlp + Deno, ~45 MB, baixados das páginas oficiais com SHA-256 conferido).

- Botão **Música** no topo do chat: campo para colar link ou nome, tocando agora, fila, volume para todos e volume só para você.
- Ou pelo chat: `/tocar <link ou nome>`, `/proxima`, `/pular`, `/pausar`, `/continuar`, `/parar`, `/fila`, `/remover <nº>`, `/limpar`, `/embaralhar`, `/repetir [musica|fila|off]`, `/volume <0-150>`, `/ajuda`.
- Aceita vídeo ou playlist do YouTube (até 300 músicas por vez), playlist/álbum/música do Spotify e texto livre.
- O áudio do Spotify é protegido, então o DJ lê os nomes das músicas na página pública do Spotify e procura cada uma no YouTube na hora de tocar (como os bots do Discord). A playlist precisa ser pública.
- A próxima música já é baixada enquanto a atual toca. Áudio em Opus 128 kbps.

## Como conectar os amigos

Quem cria o Covil vira o anfitrião: o Covil fica online enquanto o app dele estiver aberto (o histórico fica salvo, cifrado, na conta dele). Os outros entram colando o convite (`covil2-…`).

A rede integrada resolve o resto: os apps se acham pela identidade do convite, tentam uma conexão direta furando o NAT do roteador (funciona na grande maioria das casas) e, se não der, passam por um servidor de retransmissão que só repassa dados cifrados. Não precisa abrir porta, nem instalar Tailscale/ZeroTier, nem criar conta. Na primeira vez, o Firewall do Windows pode perguntar se o Covil pode usar a rede: permita.

Ao abrir o app pela primeira vez, um guia explica a rede integrada e o básico; ele pode ser reaberto no botão **?** no topo do chat.

## Como gerar o .exe

**Opção A — GitHub (sem instalar nada):** crie um repositório, envie esta pasta e abra a aba **Actions**. O workflow `Build` compila e roda os testes no Windows e no Linux; baixe o artefato **Covil-Windows** (o `covil.exe`).

**Opção B — no seu PC:** instale o Rust em https://rustup.rs (opções padrão) e dê dois cliques em `build-windows.bat`. O `Covil.exe` aparece na pasta. Ou, no terminal: `cargo build --release`.

## Onde ficam os dados

- Windows: `%APPDATA%\Covil\Covil\data\` (contas em `contas\`, Piik em `piik\`).
- Downloads de arquivos do chat: `Downloads\Covil\`.
- Para usar outra pasta (ex.: pen drive), defina a variável `COVIL_DATA_DIR`.

## Estrutura do código

- `src/account.rs` — conta local cifrada, configurações.
- `src/invite.rs` — convites e rede integrada (Iroh: identidade, NAT traversal, retransmissão).
- `src/host.rs` — servidor embutido do anfitrião (chat, arquivos, repasse de voz).
- `src/client.rs` — conexão do membro, envio/recebimento de arquivos.
- `src/voice.rs` — captura, Opus em Rust puro, mixagem, soundboard, aperte-para-falar.
- `src/piik.rs` — instalação verificada e controle do Piik (modo sem navegador).
- `src/stage.rs` + `src/assets/piik_inject.js` — palco da ligação: navegador embutido dentro da janela do Covil, com o script que esconde a interface do Piik e controla o motor dele.
- `src/views_call.rs` — trilho de Covis, canais, palco da ligação (avatares, transmissões, controles) e seletor de tela.
- `src/webwin.rs` — janela separada do Piik, usada só se o palco embutido não abrir.
- `src/music.rs` / `src/spotify.rs` / `src/tools.rs` — DJ Covil: fila, yt-dlp, leitura do Spotify, decodificação (symphonia/Opus) e instalação verificada do yt-dlp + Deno.
- `src/views_music.rs` — tela do DJ e guia de boas-vindas.
- `src/app.rs` / `src/views.rs` / `src/theme.rs` — interface (egui), tema Brasa e fontes (Fira Sans e Poppins, licença OFL, em `src/assets/fonts`).
- `src/tests.rs` — testes ponta a ponta pela rede de verdade: anfitrião + 2 amigos trocando chat, reação, emoji, voz e um arquivo de 3 MB; transmissão ao vivo aparecendo e encerrando; convite falso e identidade falsa recusados; e o DJ tocando na sala de voz.

Rodar os testes: `cargo test`.

## Limitações desta versão (0.1)

- O Covil só está online enquanto o anfitrião estiver com o app aberto (é o preço de não ter servidor).
- Um Covil = um canal de texto + uma sala de voz.
- Em redes muito restritas (algumas empresas/faculdades), a conexão passa pelo retransmissor: funciona, mas com um pouco mais de atraso.
- O DJ depende do yt-dlp; quando o YouTube muda, use "Atualizar componentes".
- Avatares GIF ficam estáticos.
- Supressão de ruído é um portão de ruído simples (não é IA como o Krisp).

Licença MIT. Piik © TNTcraft e contribuidores, MIT. Iroh © n0, MIT/Apache-2.0. yt-dlp: domínio público (Unlicense). Deno: MIT.
