## Como instalar (Windows)

1. Baixe o **`Covil-Setup.exe`** aqui embaixo, em *Assets* *(recomendado — instala sem pedir senha de administrador, cria atalho na Área de Trabalho e no Menu Iniciar com o ícone do Covil)*.
   - Se preferir não instalar, você também pode baixar o **`Covil.exe`** portátil e abrir direto.
2. Se aparecer **"O Windows protegeu o computador"**, clique em **Mais informações** → **Executar assim mesmo**.
3. Na primeira vez, o Firewall do Windows pergunta se o Covil pode usar a rede: clique em **Permitir**.

## Novidades da v0.4.0

- **Codificador de vídeo 100% na GPU (NVIDIA NVENC + AMD AMF + Intel QuickSync):**
  - Usa automaticamente o chip dedicado de vídeo da placa de cada pessoa via **Windows Media Foundation** (`GPU • NVENC`, `GPU • AMF` ou `GPU • Intel`), com fallback automático para CPU caso o PC não tenha encoder de hardware.
- **60 FPS reais (corrigido o limite preso em 30–31 FPS):**
  - Removido o bloqueio de intervalo que derrubava metade dos quadros em monitores 60 Hz.
- **Tela cheia nítida e corrigida:**
  - Prévia local agora mantém a resolução real (sem borrar em 480p) e os controles flutuantes (`Sair da tela cheia (Esc)`) aparecem ao mover o mouse em qualquer lugar da tela.
- **Ícone oficial do Covil na Barra de Tarefas, no `Covil.exe` e no `Covil-Setup.exe`.**
- **Correções:**
  - Corrigido o escurecimento por cima das janelas/modais (DJ Covil, Configurações, Seletor de tela).
  - Sair da ligação agora encerra automaticamente a transmissão de tela e fecha o vídeo assistido.
