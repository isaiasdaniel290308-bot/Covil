## Como instalar (Windows)

1. Baixe o **`Covil-Setup.exe`** aqui embaixo, em *Assets* *(recomendado — instala sem precisar de senha de administrador, cria atalho na Área de Trabalho e no Menu Iniciar)*.
   - Se preferir não instalar, você também pode baixar o **`Covil.exe`** portátil e abrir direto.
2. Se aparecer **"O Windows protegeu o computador"**, clique em **Mais informações** → **Executar assim mesmo**.
3. Na primeira vez, o Firewall do Windows pergunta se o Covil pode usar a rede: clique em **Permitir**.

## Novidades da v0.3.1

- **60 FPS muito mais liso na transmissão de tela:**
  - Compilação com vetorização SIMD total (`opt-level = 3`), captura da GPU separada da codificação em threads distintas, redimensionamento + conversão YUV fundidos em uma única passada sem alocar memória por quadro e OpenH264 multi-thread (`4 threads`).
  - Contador de **FPS real** ao vivo na barra da transmissão.
- **Som do sistema na transmissão excluindo o Covil (sem eco!):**
  - Captura nativa via **Windows WASAPI Process Loopback** excluindo o processo do próprio Covil: seus amigos ouvem o som do jogo/navegador em Opus 128 kbps sem eco da voz nem do DJ, com controle de volume independente.
- **Tela cheia verdadeira (cobrindo 100% do monitor):**
  - Clique em **Tela cheia**, dê **duplo clique no vídeo** ou aperte **F11** (e **Esc** para sair). Os controles flutuantes aparecem suavemente ao mover o mouse nas bordas.
- **Interface mais fluida e animada:**
  - Transições suaves na abertura do palco da ligação, divisória animada, fundo escurecido suave atrás dos modais e controles flutuantes com fade.

> **Importante:** todos os amigos precisam atualizar para a v0.3.1 juntos (protocolo v5).
