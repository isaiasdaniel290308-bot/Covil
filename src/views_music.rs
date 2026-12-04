//! Telas do bot de música e do guia de boas-vindas.

use crate::app::*;
use crate::music::fmt_dur;
use crate::protocol::*;
use crate::theme::Theme;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, RichText, ScrollArea, Sense, Stroke, Vec2,
};

const GREEN: Color32 = Color32::from_rgb(35, 165, 90);
const YELLOW: Color32 = Color32::from_rgb(240, 178, 50);
const RED: Color32 = Color32::from_rgb(242, 63, 67);

impl App {
    fn send_music(&self, cmd: MusicCmd) {
        self.send(ClientMsg::Music(cmd));
    }

    /// Caixa de instalação dos componentes de música (no PC do anfitrião).
    pub fn ui_tools_installer(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let st = self.tools_install.lock().clone();
        if crate::tools::installed() && !st.busy {
            ui.label(
                RichText::new("✔ Componentes de música instalados neste PC (yt-dlp + Deno).")
                    .color(GREEN),
            );
        } else if !crate::tools::supported() {
            ui.label("A instalação automática só existe para Windows e Linux x64.");
        } else {
            ui.label("Para o DJ tocar, o PC do anfitrião precisa de dois componentes gratuitos: o yt-dlp (pega o áudio do YouTube) e o Deno (motor JavaScript que o YouTube exige). O Covil baixa os dois das páginas oficiais e confere o SHA-256.");
        }
        ui.horizontal(|ui| {
            let label = if crate::tools::installed() {
                "🔄 Atualizar componentes"
            } else {
                "⬇ Instalar componentes de música (~45 MB)"
            };
            if ui
                .add_enabled(
                    !st.busy && crate::tools::supported(),
                    egui::Button::new(label),
                )
                .clicked()
            {
                crate::tools::start_install(self.tools_install.clone(), self.repaint.clone());
            }
        });
        if st.busy {
            ui.add(
                egui::ProgressBar::new(st.progress)
                    .desired_width(320.0)
                    .text(&st.message),
            );
        } else if !st.message.is_empty() {
            ui.label(RichText::new(&st.message).small().color(theme.muted()));
        }
        ui.label(RichText::new("O YouTube muda com frequência; se o DJ parar de achar músicas, clique em Atualizar.").small().color(theme.muted()));
    }

    pub fn ui_music(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(c) = self.conn.as_ref() else {
            ui.label("Entre num Covil primeiro.");
            return;
        };
        let st = c.music.clone();
        let am_host = c.am_host();
        let in_voice = c.in_voice;

        if !st.available {
            if am_host {
                self.ui_tools_installer(ui, theme);
            } else {
                ui.label(RichText::new("O anfitrião deste Covil ainda não instalou os componentes de música. Peça para ele abrir Música e clicar em Instalar.").color(YELLOW));
            }
            ui.separator();
        }

        // ----- pedir música -----
        let mut play: Option<MusicCmd> = None;
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.music_input)
                    .hint_text("Link do YouTube, playlist do Spotify ou nome da música")
                    .desired_width(ui.available_width() - 170.0),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("▶ Tocar").clicked() || enter {
                play = Some(MusicCmd::Play(self.music_input.trim().to_string()));
            }
            if ui
                .button("⤴ A seguir")
                .on_hover_text("Toca logo depois da atual")
                .clicked()
            {
                play = Some(MusicCmd::PlayNext(self.music_input.trim().to_string()));
            }
        });
        if let Some(cmd) = play {
            if !self.music_input.trim().is_empty() {
                self.send_music(cmd);
                self.music_input.clear();
            }
        }
        if !st.status.is_empty() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&st.status);
            });
        }
        if !in_voice {
            ui.label(
                RichText::new("Entre na sala de voz para ouvir o DJ.")
                    .small()
                    .color(YELLOW),
            );
        }
        ui.add_space(6.0);

        // ----- tocando agora -----
        egui::Frame::NONE
            .fill(theme.sidebar())
            .corner_radius(CornerRadius::same(theme.corner_radius))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match &st.current {
                    None => {
                        ui.label(RichText::new("🎵 Nada tocando").strong());
                        ui.label(
                            RichText::new("Cole um link acima ou digite /tocar no chat.")
                                .small()
                                .color(theme.muted()),
                        );
                    }
                    Some(t) => {
                        ui.label(RichText::new(&t.title).strong().size(16.0));
                        if !t.artist.is_empty() {
                            ui.label(RichText::new(&t.artist).color(theme.muted()));
                        }
                        let frac = if t.duration > 0 {
                            st.position as f32 / t.duration as f32
                        } else {
                            0.0
                        };
                        let time = if t.duration > 0 {
                            format!("{} / {}", fmt_dur(st.position), fmt_dur(t.duration))
                        } else {
                            fmt_dur(st.position)
                        };
                        ui.add(egui::ProgressBar::new(frac.clamp(0.0, 1.0)).text(time));
                        ui.label(
                            RichText::new(format!("Pedida por {}", t.requested_by))
                                .small()
                                .color(theme.muted()),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    let playing = st.current.is_some();
                    if st.paused {
                        if ui
                            .add_enabled(playing, egui::Button::new("▶ Continuar"))
                            .clicked()
                        {
                            self.send_music(MusicCmd::Resume);
                        }
                    } else if ui
                        .add_enabled(playing, egui::Button::new("⏸ Pausar"))
                        .clicked()
                    {
                        self.send_music(MusicCmd::Pause);
                    }
                    if ui
                        .add_enabled(playing, egui::Button::new("⏭ Pular"))
                        .clicked()
                    {
                        self.send_music(MusicCmd::Skip);
                    }
                    if ui
                        .add_enabled(playing || st.queue_len > 0, egui::Button::new("⏹ Parar"))
                        .clicked()
                    {
                        self.send_music(MusicCmd::Stop);
                    }
                    if ui
                        .add_enabled(st.queue_len > 1, egui::Button::new("🔀 Embaralhar"))
                        .clicked()
                    {
                        self.send_music(MusicCmd::Shuffle);
                    }
                    if ui
                        .button(format!("🔁 {}", st.loop_mode.label()))
                        .on_hover_text("Repetir: desligado → fila → música")
                        .clicked()
                    {
                        self.send_music(MusicCmd::Loop(st.loop_mode.next()));
                    }
                });
            });

        // ----- volumes -----
        ui.add_space(4.0);
        let mut vol = st.volume as f32;
        let r = ui.add(
            egui::Slider::new(&mut vol, 0.0..=150.0)
                .text("Volume do DJ (para todos)")
                .integer()
                .suffix("%"),
        );
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            self.send_music(MusicCmd::Volume(vol as u8));
        }
        if let Some(v) = self.vault.as_mut() {
            let mut mine = v.music_volume;
            if ui
                .add(
                    egui::Slider::new(&mut mine, 0.0..=2.0)
                        .text("Volume do DJ só para mim")
                        .custom_formatter(|x, _| format!("{:.0}%", x * 100.0)),
                )
                .changed()
            {
                v.music_volume = mine;
                self.dirty = true;
                if let Some(voice) = &self.voice {
                    voice.send(crate::voice::AudioCmd::UserVolume(BOT_ID, mine));
                }
            }
        }

        // ----- fila -----
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("NA FILA — {}", st.queue_len))
                    .small()
                    .strong()
                    .color(theme.muted()),
            );
            if st.queue_len > 0 && ui.small_button("Limpar").clicked() {
                self.send_music(MusicCmd::Clear);
            }
        });
        let mut remove: Option<usize> = None;
        ScrollArea::vertical()
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if st.queue.is_empty() {
                    ui.label(
                        RichText::new("A fila está vazia.")
                            .small()
                            .color(theme.muted()),
                    );
                }
                for (i, t) in st.queue.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{}.", i + 1)).color(theme.muted()));
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width() - 40.0);
                            ui.add(egui::Label::new(RichText::new(&t.title)).truncate());
                            let mut sub = t.artist.clone();
                            if t.duration > 0 {
                                sub.push_str(&format!("  ·  {}", fmt_dur(t.duration)));
                            }
                            sub.push_str(&format!("  ·  {}", t.requested_by));
                            ui.add(
                                egui::Label::new(RichText::new(sub).small().color(theme.muted()))
                                    .truncate(),
                            );
                        });
                        if ui
                            .small_button("✖")
                            .on_hover_text("Tirar da fila")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                }
                if st.queue_len > st.queue.len() {
                    ui.label(
                        RichText::new(format!("…e mais {}", st.queue_len - st.queue.len()))
                            .small()
                            .color(theme.muted()),
                    );
                }
            });
        if let Some(i) = remove {
            self.send_music(MusicCmd::Remove(i));
        }
        ui.separator();
        ui.label(
            RichText::new("Também funciona pelo chat: /tocar <link ou nome>, /pular, /fila, /ajuda. Músicas do Spotify são procuradas no YouTube na hora de tocar.")
                .small()
                .color(theme.muted()),
        );
    }

    pub fn settings_music(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        ui.label(
            RichText::new("DJ Covil — bot de música")
                .strong()
                .size(16.0),
        );
        ui.label(
            RichText::new("O DJ toca na sala de voz para todo mundo, como um bot do Discord. Ele roda no PC de quem hospeda o Covil, então só o anfitrião precisa dos componentes abaixo.")
                .small()
                .color(theme.muted()),
        );
        ui.add_space(6.0);
        self.ui_tools_installer(ui, theme);
        ui.separator();
        ui.label(RichText::new("O que ele aceita").strong());
        ui.label("• Link de vídeo do YouTube (e de muitos outros sites: SoundCloud, Bandcamp…)");
        ui.label("• Playlist do YouTube (até 300 músicas por vez)");
        ui.label("• Playlist, álbum ou música do Spotify (a lista precisa ser pública)");
        ui.label("• Texto livre: \"lofi pra estudar\", \"matuê 777-666\"");
        ui.add_space(4.0);
        ui.label(RichText::new(crate::music::HELP).small().monospace());
        ui.separator();
        if let Some(v) = self.vault.as_mut() {
            let mut mine = v.music_volume;
            if ui
                .add(
                    egui::Slider::new(&mut mine, 0.0..=2.0)
                        .text("Volume do DJ só para mim")
                        .custom_formatter(|x, _| format!("{:.0}%", x * 100.0)),
                )
                .changed()
            {
                v.music_volume = mine;
                self.dirty = true;
                if let Some(voice) = &self.voice {
                    voice.send(crate::voice::AudioCmd::UserVolume(BOT_ID, mine));
                }
            }
        }
    }

    /// Guia de boas-vindas. Devolve true quando a pessoa termina.
    pub fn ui_guide(
        &mut self,
        ctx: &egui::Context,
        theme: &Theme,
        page: &mut usize,
        open: &mut bool,
    ) -> bool {
        const PAGES: usize = 6;
        let mut done = false;
        egui::Window::new("Guia do Covil")
            .open(open)
            .collapsible(false)
            .resizable(false)
            .fixed_size([600.0, 470.0])
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // indicador de páginas
                ui.horizontal(|ui| {
                    for i in 0..PAGES {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(22.0, 6.0), Sense::hover());
                        let c = if i == *page {
                            theme.accent()
                        } else {
                            theme.muted().gamma_multiply(0.4)
                        };
                        ui.painter().rect_filled(r, CornerRadius::same(3), c);
                    }
                });
                ui.add_space(8.0);
                ScrollArea::vertical()
                    .max_height(370.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| match *page {
                        0 => guide_welcome(ui, theme),
                        1 => guide_network(ui, theme),
                        2 => guide_security(ui, theme),
                        3 => guide_rooms(ui, theme),
                        4 => guide_voice_music(ui, theme),
                        _ => guide_more(ui, theme),
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if *page > 0 && ui.button("Voltar").clicked() {
                        *page -= 1;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if *page + 1 < PAGES {
                            if ui.button(RichText::new("Próximo").strong()).clicked() {
                                *page += 1;
                            }
                            if ui.small_button("Pular guia").clicked() {
                                done = true;
                            }
                        } else if ui
                            .button(RichText::new("Começar a usar").strong())
                            .clicked()
                        {
                            done = true;
                        }
                    });
                });
            });
        done
    }
}

fn title(ui: &mut egui::Ui, t: &str) {
    ui.label(RichText::new(t).size(22.0).strong());
    ui.add_space(4.0);
}

fn para(ui: &mut egui::Ui, t: &str) {
    ui.label(t);
    ui.add_space(4.0);
}

fn guide_welcome(ui: &mut egui::Ui, theme: &Theme) {
    title(ui, "Bem-vindo ao Covil");
    para(ui, "O Covil é um lugar só seu e dos seus amigos para jogar juntos: chat, sala de voz, transmissão de tela, bot de música e emojis próprios. Tudo de graça, inclusive o que no Discord é Nitro.");
    para(ui, "Não existe servidor do Covil nem cadastro. Sua conta é um arquivo neste PC, cifrado com a sua senha. Quem cria um Covil vira o anfitrião: o PC dele recebe os amigos.");
    para(ui, "Este guia leva 2 minutos. Ele explica a rede integrada (o que faz amigos de casas diferentes se conectarem sem instalar nada) e o básico do dia a dia.");
    ui.label(RichText::new("Você pode reabrir este guia quando quiser no botão ❓, no topo do chat, ou em Configurações.").small().color(theme.muted()));
}

/// Desenho: Você ⇄ Amigo direto, com a retransmissão como plano B.
fn network_diagram(ui: &mut egui::Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 150.0), Sense::hover());
    let p = ui.painter_at(rect);
    let box_w = 120.0;
    let box_h = 44.0;
    let left = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 20.0, rect.bottom() - box_h - 10.0),
        Vec2::new(box_w, box_h),
    );
    let right = egui::Rect::from_min_size(
        egui::pos2(rect.right() - box_w - 20.0, rect.bottom() - box_h - 10.0),
        Vec2::new(box_w, box_h),
    );
    let mid = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 26.0),
        Vec2::new(170.0, 40.0),
    );
    let r = CornerRadius::same(theme.corner_radius);
    let font = FontId::proportional(14.0);
    for (b, label, fill) in [
        (left, "Seu PC", theme.accent()),
        (right, "PC do amigo", theme.accent()),
    ] {
        p.rect_filled(b, r, fill);
        p.text(
            b.center(),
            Align2::CENTER_CENTER,
            label,
            font.clone(),
            Color32::WHITE,
        );
    }
    p.rect_stroke(
        mid,
        r,
        Stroke::new(1.5_f32, theme.muted()),
        egui::StrokeKind::Inside,
    );
    p.text(
        mid.center(),
        Align2::CENTER_CENTER,
        "Retransmissor (plano B)",
        FontId::proportional(13.0),
        theme.muted(),
    );
    // linha direta
    let y = left.center().y;
    p.line_segment(
        [egui::pos2(left.right(), y), egui::pos2(right.left(), y)],
        Stroke::new(3.0_f32, GREEN),
    );
    p.text(
        egui::pos2(rect.center().x, y - 12.0),
        Align2::CENTER_BOTTOM,
        "conexão direta e cifrada (~9 em 10 casos)",
        FontId::proportional(12.0),
        GREEN,
    );
    // pelo retransmissor
    let dash = Stroke::new(1.5_f32, theme.muted());
    p.add(egui::Shape::dashed_line(
        &[left.center_top(), mid.left_center()],
        dash,
        6.0,
        4.0,
    ));
    p.add(egui::Shape::dashed_line(
        &[mid.right_center(), right.center_top()],
        dash,
        6.0,
        4.0,
    ));
}

fn guide_network(ui: &mut egui::Ui, theme: &Theme) {
    title(ui, "A rede integrada: o que é");
    para(ui, "Normalmente, para jogar com amigos de outra casa, alguém precisa abrir porta no roteador ou todo mundo instala uma VPN como o Tailscale. O Covil já vem com uma rede desse tipo dentro dele, feita com o Iroh (uma biblioteca de código aberto em Rust). Não precisa instalar nada nem criar conta.");
    network_diagram(ui, theme);
    ui.add_space(6.0);
    ui.label(RichText::new("Como funciona").strong());
    para(ui, "1. Cada Covil tem uma identidade, que é uma chave criptográfica. Ela vai dentro do convite.");
    para(ui, "2. Quando seu amigo cola o convite, o app dele procura o seu pela identidade, usando servidores públicos de descoberta.");
    para(ui, "3. Os dois apps tentam se ligar direto, \"furando\" o bloqueio do roteador (NAT). Isso funciona na grande maioria das casas.");
    para(ui, "4. Se o roteador de alguém não deixar, a conexão passa por um retransmissor. Ele só repassa pacotes cifrados e não consegue ler nada. Fica um pouco mais lento, mas funciona.");
}

fn guide_security(ui: &mut egui::Ui, theme: &Theme) {
    title(ui, "Segurança e privacidade");
    para(ui, "• Tudo é cifrado de ponta a ponta (QUIC com TLS 1.3). Nem o retransmissor nem o seu provedor de internet veem as mensagens, a voz ou os arquivos.");
    para(ui, "• Ninguém consegue se passar pelo anfitrião: a conexão só fecha se do outro lado estiver quem tem a chave secreta do Covil.");
    para(ui, "• Ninguém consegue se passar por você: cada conta tem uma chave própria, e o Covil pede uma assinatura ao entrar.");
    para(ui, "• O convite é a chave da porta. Mande só para quem deve entrar. Se vazar, o anfitrião clica em \"Revogar e gerar novo convite\".");
    para(ui, "• O que fica visível para terceiros: os servidores públicos de descoberta e retransmissão (da empresa n0, que mantém o Iroh) sabem que dois endereços se conectaram, como acontece em qualquer conexão P2P. O conteúdo não.");
    ui.label(RichText::new("Código de segurança: o topo do chat mostra um código de 4 grupos. Se for igual ao que o anfitrião vê, a conexão é com ele mesmo.").small().color(theme.muted()));
}

fn guide_rooms(ui: &mut egui::Ui, theme: &Theme) {
    title(ui, "Criar e entrar num Covil");
    ui.label(RichText::new("Para criar (anfitrião)").strong());
    para(ui, "1. Clique em \"Criar Covil\" e dê um nome.");
    para(
        ui,
        "2. Clique em \"Convidar\", no topo do chat, e depois em \"Copiar convite\".",
    );
    para(ui, "3. Mande o convite (começa com covil2-) pelo WhatsApp.");
    para(ui, "O Covil fica online enquanto o seu app estiver aberto. Ao abrir o app, seus Covis abrem sozinhos.");
    ui.label(RichText::new("Para entrar (amigos)").strong());
    para(ui, "1. Clique em \"Entrar com convite\" e cole o convite.");
    para(
        ui,
        "2. Pronto: o Covil fica salvo na barra da esquerda. Nas próximas vezes é só clicar.",
    );
    ui.label(
        RichText::new(
            "A primeira conexão pode levar alguns segundos enquanto os apps se encontram.",
        )
        .small()
        .color(theme.muted()),
    );
}

fn guide_voice_music(ui: &mut egui::Ui, theme: &Theme) {
    title(ui, "Voz e música");
    para(ui, "Clique em \"Entrar na sala de voz\", embaixo à esquerda. O microfone abre sozinho quando você fala; em Configurações → Voz e áudio dá para trocar para \"Aperte para falar\" (funciona com o jogo em tela cheia).");
    ui.label(RichText::new("DJ Covil").strong());
    para(ui, "O bot de música toca na sala de voz para todo mundo. Abra \"Música\" (perto do botão de sair da voz) ou use o chat:");
    ui.label(RichText::new("/tocar https://youtube.com/…   /tocar link da playlist do Spotify   /tocar nome da música\n/pular   /pausar   /fila   /ajuda").monospace());
    ui.add_space(4.0);
    para(ui, "Na primeira vez, o anfitrião instala os componentes de música com um clique (Configurações → Música).");
    ui.label(RichText::new("Músicas do Spotify são procuradas no YouTube na hora de tocar, porque o áudio do Spotify é protegido.").small().color(theme.muted()));
}

fn guide_more(ui: &mut egui::Ui, theme: &Theme) {
    title(ui, "Mais coisas");
    para(ui, "• Transmitir tela: na ligação, clique no 📺, escolha a janela do jogo e pronto. A galera vê sua tela no palco da ligação, dentro do Covil, como no Discord (o motor é o Piik, mas a tela dele fica escondida).");
    para(
        ui,
        "• Arquivos sem limite: arraste para a janela ou use o clipe.",
    );
    para(
        ui,
        "• Emojis próprios: botão \"Emojis\" no topo; depois use :nome: no chat.",
    );
    para(
        ui,
        "• Perfil e tema: clique no seu avatar, embaixo à esquerda.",
    );
    para(
        ui,
        "• Botão direito numa mensagem: reagir, responder, editar, apagar.",
    );
    ui.add_space(6.0);
    ui.label(RichText::new("Faça um backup da sua conta em Configurações → Conta e privacidade. Sem a senha não tem recuperação.").color(RED));
    ui.label(RichText::new("Bom jogo!").small().color(theme.muted()));
}
