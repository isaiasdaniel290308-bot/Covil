## Como instalar (Windows)

1. Baixe o **`Covil-Setup.exe`** aqui embaixo, em *Assets* *(recomendado — instala sem precisar de senha de administrador, cria atalho na Área de Trabalho e no Menu Iniciar)*.
   - Se preferir não instalar, você também pode baixar o **`Covil.exe`** portátil e abrir direto.
2. Se aparecer **"O Windows protegeu o computador"**, clique em **Mais informações** → **Executar assim mesmo**. O aviso aparece porque o Covil é novo e não tem assinatura digital paga; o código está todo aberto aqui no GitHub.
3. Na primeira vez, o Firewall do Windows pergunta se o Covil pode usar a rede: clique em **Permitir**.

Ao abrir, um guia rápido explica tudo. Ele pode ser reaberto no botão **?** no topo do chat.

## Novidades da v0.3.0

- **Transmissão de tela 100% nativa (Windows GPU + H.264 sobre Iroh):**
  - **Adeus Piik e WebView2** — não precisa baixar nada extra e economiza ~200–300 MB de RAM.
  - Captura direta da GPU do Windows (telas inteiras, janelas e jogos) com escolha de qualidade: **720p 30 FPS (Leve)**, **720p 60 FPS (Jogos)**, **1080p 30 FPS (Nítido)** e **1080p 60 FPS (Ultra)**.
  - Proteção anti-lag: só envia vídeo para quem está assistindo e nunca acumula atraso se a internet de alguém oscilar.
- **Mais leve e fluido:** sem clonagens pesadas de avatares/emojis por frame, menos uso de CPU/GPU quando a janela está em segundo plano e aplicativo focado 100% em Windows.
- **Conta 100% local, voz Opus, DJ Covil (YouTube/Spotify) e rede P2P cifrada Iroh.**

> **Importante:** todos os amigos precisam atualizar para a v0.3.0 juntos (protocolo v4).
