## Como instalar (Windows)

1. Baixe o **`Covil-Setup.exe`** aqui embaixo, em *Assets* *(recomendado — instala sem pedir senha de administrador, cria atalho na Área de Trabalho e no Menu Iniciar com o ícone do Covil)*.
   - Se preferir não instalar, você também pode baixar o **`Covil.exe`** portátil e abrir direto.
2. Se aparecer **"O Windows protegeu o computador"**, clique em **Mais informações** → **Executar assim mesmo**.
3. Na primeira vez, o Firewall do Windows pergunta se o Covil pode usar a rede: clique em **Permitir**.

## Novidades da v0.5.0

- **Novo Motor de Transmissão 60 FPS na GPU (FFmpeg — NVIDIA NVENC + AMD AMF + Intel QSV):**
  - Substituímos o codificador antigo (`gpu_enc.rs`, que travava em ~20 FPS) por uma pipeline dedicada via **FFmpeg** com captura direta de tela na GPU (`ddagrab`) e codificação em hardware (`h264_nvenc` para NVIDIA, `h264_amf` para AMD e `h264_qsv` para Intel).
  - Instalação em **1 clique** dentro do próprio seletor de transmissão ou em *Configurações → Transmissão* (baixa o FFmpeg automaticamente uma única vez, igual ao `yt-dlp`).
- **DJ Covil muito mais rápido (Streaming Instantâneo):**
  - Com o FFmpeg instalado, o DJ Covil não espera mais baixar a música inteira para o disco — começa a tocar em **~2 a 3 segundos** via streaming direto com buffer de 1 segundo (e fallback automático para download se necessário).
- **Tela cheia corrigida de verdade:**
  - Corrigido o bug do `eframe`/OpenGL no Windows que borrou e quebrou a tela cheia com escala de DPI. Agora a tela cheia maximiza a janela limpa, oculta todas as barras laterais e o chat, mantendo a imagem nítida e os cliques precisos (`Esc` ou `F11` para sair).
- **Áudio do sistema sem eco (WASAPI Process Loopback):**
  - Mantém o som dos jogos e aplicativos excluindo o próprio áudio do Covil.
