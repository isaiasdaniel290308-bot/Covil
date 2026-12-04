//! A cara nova do Covil: trilho de Covis, coluna de canais e o palco da
//! ligação (avatares grandes + transmissão do Piik embutida, como no Discord).

use crate::app::*;
use crate::protocol::*;
use crate::screen::{CaptureSource, SharedFrame, StreamPreset};
use crate::theme::{bold_font, c as rgb, lerp, title_font, Theme};
use crate::views::{avatar, dj_profile};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Vec2,
};
use std::time::Instant;

pub const GREEN: Color32 = Color32::from_rgb(46, 204, 113);
pub const RED: Color32 = Color32::from_rgb(237, 66, 69);
pub const LIVE: Color32 = Color32::from_rgb(240, 52, 72);
pub const GOLD: Color32 = Color32::from_rgb(255, 196, 0);

/// Marca do Covil: uma toca com olhos acesos.
pub fn logo(p: &egui::Painter, center: Pos2, size: f32, accent: Color32, glow: f32) {
    let r = size / 2.0;
    if glow > 0.0 {
        for i in 0..6 {
            let a = (0.10 - i as f32 * 0.015).max(0.0) * glow;
            p.circle_filled(center, r + 2.0 + i as f32 * 2.5, accent.gamma_multiply(a));
        }
    }
    p.circle_filled(center, r, accent);
    p.circle_filled(
        center + Vec2::new(-r * 0.25, -r * 0.3),
        r * 0.55,
        Color32::from_white_alpha(26),
    );
    // entrada da toca
    let w = r * 0.62;
    let top = center.y - r * 0.05;
    let bottom = center.y + r * 0.82;
    let dark = Color32::from_rgb(22, 14, 16);
    p.circle_filled(Pos2::new(center.x, top + w * 0.2), w, dark);
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(center.x - w, top + w * 0.2),
            Pos2::new(center.x + w, bottom),
        ),
        CornerRadius::ZERO,
        dark,
    );
    let eye = Color32::from_rgb(255, 214, 92);
    for dx in [-0.27f32, 0.27] {
        p.circle_filled(
            Pos2::new(center.x + dx * r, center.y + r * 0.32),
            r * 0.12,
            eye,
        );
    }
}

/// Valor animado (suaviza transições de hover, seleção, fala…).
pub fn anim(ctx: &egui::Context, id: impl std::hash::Hash, target: f32, secs: f32) -> f32 {
    ctx.animate_value_with_time(egui::Id::new(id), target, secs)
}

#[derive(Default, Clone, Copy)]
pub struct Btn {
    pub active: bool,
    pub danger: bool,
    pub live: bool,
    pub accent: bool,
}

/// Botão redondo da barra da ligação.
pub fn round_btn(
    ui: &mut egui::Ui,
    theme: &Theme,
    size: f32,
    icon: &str,
    tip: &str,
    b: Btn,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(size, size), Sense::click());
    let h = anim(ui.ctx(), (resp.id, "h"), resp.hovered() as u8 as f32, 0.12);
    let base = if b.danger {
        RED
    } else if b.live {
        LIVE
    } else if b.accent {
        theme.accent()
    } else if b.active {
        Color32::from_rgb(242, 242, 245)
    } else {
        Color32::from_rgb(44, 40, 44)
    };
    let fill = lerp(base, Color32::WHITE, h * 0.14);
    let p = ui.painter();
    let grow = h * 1.5;
    p.circle_filled(rect.center(), size / 2.0 + grow, fill);
    let fg = if b.active && !b.danger && !b.live && !b.accent {
        Color32::from_rgb(30, 26, 30)
    } else {
        Color32::WHITE
    };
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(size * 0.42),
        fg,
    );
    resp.on_hover_text(tip)
}

/// Pílula "AO VIVO" com bolinha pulsando.
pub fn live_badge(ui: &mut egui::Ui, small: bool) {
    let t = ui.input(|i| i.time) as f32;
    let pulse = 0.55 + 0.45 * (t * 3.2).sin().abs();
    let font = bold_font(if small { 10.0 } else { 11.5 });
    let galley = ui
        .painter()
        .layout_no_wrap("AO VIVO".into(), font, Color32::WHITE);
    let pad = Vec2::new(if small { 5.0 } else { 7.0 }, if small { 1.5 } else { 2.5 });
    let size = galley.size() + pad * 2.0 + Vec2::new(9.0, 0.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(5), LIVE);
    p.circle_filled(
        Pos2::new(rect.left() + pad.x + 2.5, rect.center().y),
        2.6,
        Color32::from_white_alpha((pulse * 255.0) as u8),
    );
    p.galley(
        Pos2::new(rect.left() + pad.x + 9.0, rect.top() + pad.y),
        galley,
        Color32::WHITE,
    );
    if ui.ctx().input(|i| i.focused) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(80));
    }
}

fn is_speaking(voice: Option<&crate::voice::VoiceEngine>, my_id: u32, id: u32) -> bool {
    let Some(v) = voice else { return false };
    let st = v.status.lock();
    if my_id == id {
        return st.self_speaking;
    }
    st.speaking
        .get(&id)
        .is_some_and(|t| t.elapsed().as_millis() < 300)
}

fn section(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.add_space(10.0);
    ui.label(
        RichText::new(text)
            .font(bold_font(11.0))
            .color(theme.muted()),
    );
    ui.add_space(2.0);
}

/// Linha clicável da coluna de canais, com fundo animado.
fn channel_row(
    ui: &mut egui::Ui,
    theme: &Theme,
    id: &str,
    selected: bool,
    height: f32,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    let bg = ui.painter().add(egui::Shape::Noop);
    let bar_idx = ui.painter().add(egui::Shape::Noop);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(10.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    add(&mut child);
    // a área clicável vem por último para ficar por cima do conteúdo
    let resp = ui.interact(rect, ui.id().with((id, "row-click")), Sense::click());
    let h = anim(ui.ctx(), (id, "row"), resp.hovered() as u8 as f32, 0.12);
    let s = anim(ui.ctx(), (id, "sel"), selected as u8 as f32, 0.18);
    let fill = Color32::from_white_alpha((h * 10.0 + s * 18.0) as u8);
    ui.painter().set(
        bg,
        egui::Shape::rect_filled(rect, CornerRadius::same(8), fill),
    );
    if s > 0.01 {
        let bar = Rect::from_min_size(
            Pos2::new(rect.left(), rect.center().y - 9.0 * s),
            Vec2::new(3.0, 18.0 * s),
        );
        ui.painter().set(
            bar_idx,
            egui::Shape::rect_filled(bar, CornerRadius::same(2), theme.accent()),
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

impl App {
    pub fn speaking(&self, id: u32) -> bool {
        let Some(v) = &self.voice else { return false };
        let st = v.status.lock();
        if self.conn.as_ref().is_some_and(|c| c.my_id == id) {
            return st.self_speaking;
        }
        st.speaking
            .get(&id)
            .is_some_and(|t| t.elapsed().as_millis() < 300)
    }

    // ============================ TRILHO DE COVIS ============================

    pub fn ui_servers(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let ctx = ui.ctx().clone();
        let current = self.conn.as_ref().map(|c| c.source.clone());
        let mut connect: Option<Source> = None;
        let mut invite_modal: Option<String> = None;
        let mut stop: Option<String> = None;
        let mut start: Option<String> = None;
        let mut del_room: Option<String> = None;
        let mut del_inv: Option<usize> = None;
        let mut go_home = false;

        ui.add_space(10.0);
        // logo = início
        {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(72.0, 50.0), Sense::click());
            let h = anim(&ctx, "logo-h", resp.hovered() as u8 as f32, 0.2);
            logo(
                ui.painter(),
                rect.center(),
                44.0 + h * 2.0,
                theme.accent(),
                0.4 + h * 0.6,
            );
            if resp.on_hover_text("Início").clicked() {
                go_home = true;
            }
        }
        let (r, _) = ui.allocate_exact_size(Vec2::new(72.0, 12.0), Sense::hover());
        ui.painter().line_segment(
            [
                Pos2::new(r.center().x - 14.0, r.center().y),
                Pos2::new(r.center().x + 14.0, r.center().y),
            ],
            Stroke::new(2.0_f32, Color32::from_white_alpha(22)),
        );

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                let v = self.vault.as_ref().unwrap();
                let mut items: Vec<(Source, String, Option<String>, bool, usize)> = Vec::new();
                for r in &v.rooms {
                    let key = room_key(r);
                    let running = self.hosts.get(&key);
                    items.push((
                        Source::Hosted(key.clone()),
                        r.name.clone(),
                        Some(key.clone()),
                        running.is_some(),
                        running.map(|h| h.handle.member_count()).unwrap_or(0),
                    ));
                }
                for (i, s) in v.invites.iter().enumerate() {
                    items.push((Source::Invite(i), s.name.clone(), None, true, 0));
                }
                for (src, name, host_key, online, count) in items {
                    let sel = current.as_ref() == Some(&src);
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(72.0, 56.0), Sense::click());
                    let id = format!("srv-{name}-{}", host_key.is_some());
                    let h = anim(&ctx, (&id, "h"), resp.hovered() as u8 as f32, 0.15);
                    let s = anim(&ctx, (&id, "s"), sel as u8 as f32, 0.2);
                    let morph = h.max(s);
                    let icon = Rect::from_center_size(rect.center(), Vec2::splat(48.0));
                    let radius = (24.0 - morph * 9.0) as u8;
                    let seed = crate::app::hash_bytes(name.as_bytes());
                    let hue = [
                        Color32::from_rgb(255, 112, 67),
                        Color32::from_rgb(124, 92, 255),
                        Color32::from_rgb(0, 184, 148),
                        Color32::from_rgb(253, 121, 168),
                        Color32::from_rgb(9, 132, 227),
                        Color32::from_rgb(225, 177, 44),
                    ][(seed % 6) as usize];
                    let idle = Color32::from_rgb(40, 34, 38);
                    let fill = lerp(idle, hue, morph);
                    let p = ui.painter();
                    p.rect_filled(icon, CornerRadius::same(radius), fill);
                    let initials: String = name
                        .split_whitespace()
                        .filter_map(|w| w.chars().next())
                        .take(2)
                        .collect::<String>()
                        .to_uppercase();
                    p.text(
                        icon.center(),
                        Align2::CENTER_CENTER,
                        if initials.is_empty() {
                            "?".into()
                        } else {
                            initials
                        },
                        title_font(16.0),
                        if online {
                            lerp(theme.text(), Color32::WHITE, morph)
                        } else {
                            theme.muted()
                        },
                    );
                    if host_key.is_some() {
                        // coroa = Covil que eu hospedo
                        let b = Pos2::new(icon.right() - 6.0, icon.bottom() - 6.0);
                        p.circle_filled(b, 8.0, theme.sidebar());
                        p.circle_filled(
                            b,
                            5.5,
                            if online {
                                GREEN
                            } else {
                                Color32::from_rgb(110, 104, 108)
                            },
                        );
                    }
                    // indicador à esquerda
                    let pill_h = if sel {
                        36.0
                    } else if resp.hovered() {
                        18.0
                    } else {
                        0.0
                    };
                    let ph = anim(&ctx, (&id, "pill"), pill_h, 0.18);
                    if ph > 0.5 {
                        p.rect_filled(
                            Rect::from_center_size(
                                Pos2::new(rect.left() + 1.5, rect.center().y),
                                Vec2::new(5.0, ph),
                            ),
                            CornerRadius::same(3),
                            Color32::WHITE,
                        );
                    }
                    let tip = match (&host_key, online) {
                        (Some(_), true) => format!("{name} — seu Covil, {count} online"),
                        (Some(_), false) => format!("{name} — seu Covil (fechado)"),
                        _ => format!("{name} — Covil de amigo"),
                    };
                    let resp = resp.on_hover_text(tip);
                    if resp.clicked() {
                        connect = Some(src.clone());
                    }
                    resp.context_menu(|ui| match (&src, &host_key) {
                        (Source::Hosted(_), Some(key)) => {
                            if ui.button("📨 Convidar amigos").clicked() {
                                invite_modal = Some(key.clone());
                                ui.close_menu();
                            }
                            if online {
                                if ui.button("⏹ Fechar Covil (fica offline)").clicked() {
                                    stop = Some(key.clone());
                                    ui.close_menu();
                                }
                            } else if ui.button("▶ Abrir Covil").clicked() {
                                start = Some(key.clone());
                                ui.close_menu();
                            }
                            if ui
                                .button(RichText::new("🗑 Excluir Covil").color(RED))
                                .clicked()
                            {
                                del_room = Some(key.clone());
                                ui.close_menu();
                            }
                        }
                        (Source::Invite(i), _) => {
                            if ui.button("📋 Copiar convite").clicked() {
                                if let Some(s) = self.vault.as_ref().unwrap().invites.get(*i) {
                                    ui.ctx().copy_text(s.invite.clone());
                                }
                                ui.close_menu();
                            }
                            if ui
                                .button(RichText::new("Sair deste Covil").color(RED))
                                .clicked()
                            {
                                del_inv = Some(*i);
                                ui.close_menu();
                            }
                        }
                        _ => {}
                    });
                }
                // criar / entrar
                for (icon, tip, which) in
                    [("➕", "Criar Covil", 0), ("🔗", "Entrar com convite", 1)]
                {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(72.0, 56.0), Sense::click());
                    let h = anim(&ctx, (tip, "h"), resp.hovered() as u8 as f32, 0.15);
                    let icon_r = Rect::from_center_size(rect.center(), Vec2::splat(48.0));
                    let p = ui.painter();
                    p.rect_filled(
                        icon_r,
                        CornerRadius::same((24.0 - h * 9.0) as u8),
                        lerp(Color32::from_rgb(40, 34, 38), GREEN, h),
                    );
                    p.text(
                        icon_r.center(),
                        Align2::CENTER_CENTER,
                        icon,
                        FontId::proportional(18.0),
                        lerp(GREEN, Color32::WHITE, h),
                    );
                    if resp.on_hover_text(tip).clicked() {
                        self.modal = if which == 0 {
                            Modal::CreateRoom {
                                name: "Covil da galera".into(),
                                history: true,
                            }
                        } else {
                            Modal::Join {
                                name: String::new(),
                                code: String::new(),
                                error: String::new(),
                            }
                        };
                    }
                }
            });

        if go_home {
            self.disconnect();
        }
        if let Some(s) = connect {
            if current.as_ref() != Some(&s)
                || self
                    .conn
                    .as_ref()
                    .is_some_and(|c| matches!(c.state, ConnState::Failed(_)))
            {
                self.connect_source(s);
            }
        }
        if let Some(k) = invite_modal {
            self.modal = Modal::Invite { key: k };
        }
        if let Some(k) = stop {
            self.stop_host(&k);
        }
        if let Some(k) = start {
            self.start_host(&k);
        }
        if let Some(k) = del_room {
            self.modal = Modal::ConfirmDeleteRoom { key: k };
        }
        if let Some(i) = del_inv {
            self.remove_invite(i);
        }
    }

    // ============================ COLUNA DE CANAIS ============================

    pub fn ui_channels(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        // rodapé: voz + usuário
        egui::TopBottomPanel::bottom("channels_footer")
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_black_alpha(60))
                    .inner_margin(Margin::symmetric(8, 8)),
            )
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                self.ui_voice_card(ui, theme);
                self.ui_user_panel(ui, theme);
            });

        let Some(c) = self.conn.as_ref() else {
            ui.add_space(16.0);
            ui.label(RichText::new("Seus Covis").font(title_font(17.0)));
            ui.add_space(4.0);
            ui.label(
                RichText::new("Escolha um Covil no trilho à esquerda, crie o seu (➕) ou entre com o convite de um amigo (🔗).")
                    .small()
                    .color(theme.muted()),
            );
            return;
        };

        // cabeçalho com faixa colorida
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 64.0), Sense::hover());
        crate::views::gradient(
            ui.painter(),
            rect,
            theme.accent().gamma_multiply(0.55),
            theme.sidebar().gamma_multiply(0.0),
        );
        ui.painter().text(
            rect.left_top() + Vec2::new(14.0, 14.0),
            Align2::LEFT_TOP,
            &c.room_name,
            title_font(17.0),
            Color32::WHITE,
        );
        let hosted = matches!(c.source, Source::Hosted(_));
        ui.painter().text(
            rect.left_top() + Vec2::new(14.0, 38.0),
            Align2::LEFT_TOP,
            if hosted {
                "👑 Você é o anfitrião"
            } else {
                "Covil de amigo"
            },
            FontId::proportional(11.5),
            Color32::from_white_alpha(180),
        );

        let mut join = false;
        let mut watch: Option<u32> = None;
        let mut open_profile: Option<u32> = None;
        let mut open_music = false;
        let in_voice = c.in_voice;
        let voice: Vec<MemberInfo> = c.members.values().filter(|m| m.in_voice).cloned().collect();
        let lives: Vec<MemberInfo> = c
            .members
            .values()
            .filter(|m| m.live.is_some())
            .cloned()
            .collect();
        let dj = c.music.current.is_some();
        let room = c.room_name.clone();
        let my_id = c.my_id;

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(Margin::symmetric(8, 0)).show(ui, |ui| {
                section(ui, theme, "CANAL DE TEXTO");
                channel_row(ui, theme, "chan-text", true, 32.0, |ui| {
                    ui.label(RichText::new("#").font(title_font(16.0)).color(theme.muted()));
                    ui.label(RichText::new("bate-papo").font(bold_font(14.0)));
                });

                section(ui, theme, "SALA DE VOZ");
                let r = channel_row(ui, theme, "chan-voice", in_voice, 32.0, |ui| {
                    ui.label(RichText::new("🔊").color(if in_voice { GREEN } else { theme.muted() }));
                    ui.label(RichText::new(&room).font(bold_font(14.0)));
                });
                if r.on_hover_text(if in_voice { "Você está na sala de voz" } else { "Clique para entrar na sala de voz" }).clicked() && !in_voice {
                    join = true;
                }
                for m in &voice {
                    let speaking = self.speaking(m.id);
                    let id = format!("vm-{}", m.id);
                    let r = channel_row(ui, theme, &id, false, 30.0, |ui| {
                        ui.add_space(14.0);
                        avatar(ui, &mut self.tex, theme, &m.profile, 22.0, speaking, false);
                        ui.add(egui::Label::new(
                            RichText::new(&m.profile.display_name)
                                .color(if speaking { Color32::WHITE } else { theme.muted() }),
                        ).truncate());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if m.live.is_some() {
                                live_badge(ui, true);
                            }
                            if m.deafened {
                                ui.label(RichText::new("🎧").small().color(RED));
                            } else if m.muted {
                                ui.label(RichText::new("🔇").small().color(RED));
                            }
                        });
                    });
                    if r.clicked() {
                        match &m.live {
                            Some(_) if m.id != my_id => watch = Some(m.id),
                            _ => open_profile = Some(m.id),
                        }
                    }
                }
                if dj {
                    let speaking = self.speaking(BOT_ID);
                    let r = channel_row(ui, theme, "vm-dj", false, 30.0, |ui| {
                        ui.add_space(14.0);
                        avatar(ui, &mut self.tex, theme, &dj_profile(), 22.0, speaking, false);
                        ui.label(RichText::new("DJ Covil").color(GOLD));
                        ui.label(RichText::new("🎵").small().color(GOLD));
                    });
                    if r.on_hover_text("Abrir o DJ").clicked() {
                        open_music = true;
                    }
                }

                if !lives.is_empty() {
                    section(ui, theme, "Ao vivo agora");
                    for m in &lives {
                        let l = m.live.clone().unwrap();
                        let id = format!("live-{}", m.id);
                        let watching = self.stage_focus == Some(StageFocus::Watch(m.id))
                            || (m.id == my_id && self.stage_focus == Some(StageFocus::Mine));
                        let r = channel_row(ui, theme, &id, watching, 44.0, |ui| {
                            avatar(ui, &mut self.tex, theme, &m.profile, 28.0, false, false);
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(&l.title).font(bold_font(13.0))).truncate());
                                ui.label(
                                    RichText::new(if m.id == my_id { "Sua tela".to_string() } else { m.profile.display_name.clone() })
                                        .small()
                                        .color(theme.muted()),
                                );
                            });
                        });
                        if r.on_hover_text("Assistir na ligação").clicked() {
                            watch = Some(m.id);
                        }
                    }
                }
            });
        });
        if join {
            self.join_voice();
        }
        if let Some(sid) = watch {
            self.watch_stream(sid);
        }
        if let Some(id) = open_profile {
            self.modal = Modal::Profile { id };
        }
        if open_music {
            self.modal = Modal::Music;
        }
    }

    fn ui_voice_card(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(c) = self.conn.as_ref() else { return };
        if c.state != ConnState::Connected || !c.in_voice {
            return;
        }
        let room = c.room_name.clone();
        let err = self
            .voice
            .as_ref()
            .and_then(|v| v.status.lock().error.clone());
        let live = self.capturer.is_some();
        let mut leave = false;
        let mut share = false;
        egui::Frame::NONE
            .fill(Color32::from_white_alpha(6))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        match &err {
                            Some(e) => {
                                ui.label(
                                    RichText::new("⚠ Problema no áudio")
                                        .font(bold_font(13.0))
                                        .color(RED),
                                )
                                .on_hover_text(e);
                            }
                            None => {
                                ui.label(
                                    RichText::new("Voz conectada")
                                        .font(bold_font(13.0))
                                        .color(GREEN),
                                );
                            }
                        }
                        ui.add(
                            egui::Label::new(RichText::new(&room).small().color(theme.muted()))
                                .truncate(),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if round_btn(
                            ui,
                            theme,
                            30.0,
                            "📞",
                            "Sair da voz",
                            Btn {
                                danger: true,
                                ..Default::default()
                            },
                        )
                        .clicked()
                        {
                            leave = true;
                        }
                        if round_btn(
                            ui,
                            theme,
                            30.0,
                            "📺",
                            if live {
                                "Você está ao vivo"
                            } else {
                                "Transmitir tela"
                            },
                            Btn {
                                live,
                                ..Default::default()
                            },
                        )
                        .clicked()
                        {
                            share = true;
                        }
                    });
                });
            });
        ui.add_space(6.0);
        if leave {
            self.leave_voice();
        }
        if share {
            self.start_share();
        }
    }

    // ============================== PALCO DA LIGAÇÃO ==============================

    /// Deve o palco aparecer em cima do chat?
    pub fn call_visible(&self) -> bool {
        self.conn.as_ref().is_some_and(|c| {
            c.state == ConnState::Connected && (c.in_voice || self.stage_focus.is_some())
        })
    }

    pub fn ui_call(&mut self, ui: &mut egui::Ui, theme: &Theme, height: f32) {
        let outer = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), height));
        ui.allocate_rect(outer, Sense::hover());
        let ctx = ui.ctx().clone();
        let appear = anim(&ctx, "call-appear", 1.0, 0.22);
        let stage = if self.stage_full {
            outer
        } else {
            outer.shrink(10.0)
        };
        ui.painter().rect_filled(
            stage,
            CornerRadius::same(if self.stage_full { 0 } else { 16 }),
            if self.stage_full {
                Color32::BLACK
            } else {
                Color32::from_rgb(9, 7, 8)
            },
        );
        let c = self.conn.as_ref().unwrap();
        let in_voice = c.in_voice;
        let my_id = c.my_id;
        let voice_ids: Vec<u32> = c.members.values().filter(|m| m.in_voice).map(|m| m.id).collect();
        let live_ids: Vec<u32> = c
            .members
            .values()
            .filter(|m| m.live.is_some())
            .map(|m| m.id)
            .collect();
        let dj_title: Option<String> = c.music.current.as_ref().map(|t| t.title.clone());

        // Em tela cheia com vídeo ativo, a barra de cima/baixo aparece suavemente ao mover o mouse
        // em qualquer lugar da tela e some após 2,5s parado.
        let fs_video = self.stage_full && self.stage_focus.is_some();
        let show_fs_hud = if fs_video {
            let moved = ctx.input(|i| i.pointer.delta().length_sq() > 1.0);
            let near_bar = ctx.input(|i| {
                i.pointer.hover_pos().is_some_and(|p| {
                    p.y < stage.top() + 72.0 || p.y > stage.bottom() - 96.0
                })
            });
            let last_move = ctx.data_mut(|d| {
                let id = egui::Id::new("fs-last-move");
                if moved || near_bar {
                    let now = Instant::now();
                    d.insert_temp(id, now);
                    now
                } else {
                    *d.get_temp_mut_or_insert_with(id, Instant::now)
                }
            });
            near_bar || last_move.elapsed() < std::time::Duration::from_millis(2500)
        } else {
            true
        };
        let hud_alpha = if fs_video {
            anim(&ctx, "fs-hud", show_fs_hud as u8 as f32, 0.18)
        } else {
            1.0
        };

        // barra de cima
        let top = Rect::from_min_size(
            stage.min + Vec2::new(14.0, 10.0),
            Vec2::new(stage.width() - 28.0, 28.0),
        );
        let mut close_focus = false;
        let mut toggle_full = false;
        let mut new_stream_vol: Option<f32> = None;
        let render_top = |tui: &mut egui::Ui,
                          close_focus: &mut bool,
                          toggle_full: &mut bool,
                          new_stream_vol: &mut Option<f32>| {
            tui.set_opacity(hud_alpha);
            match self.stage_focus {
                Some(f) => {
                    let (who, title, spec) = match f {
                        StageFocus::Mine => {
                            let (t, sp) = self
                                .capturer
                                .as_ref()
                                .map(|cap| {
                                    let real = cap.current_fps();
                                    let fps_txt = if real > 0 {
                                        format!("{real} FPS")
                                    } else {
                                        format!("{} FPS", cap.preset.fps())
                                    };
                                    let badge = cap.encoder_badge();
                                    (
                                        cap.title.clone(),
                                        format!("{}p • {fps_txt} • {badge}", cap.height),
                                    )
                                })
                                .unwrap_or_default();
                            ("Sua tela".to_string(), t, sp)
                        }
                        StageFocus::Watch(sid) => {
                            let real = self
                                .decoder
                                .as_ref()
                                .map(|d| d.current_fps())
                                .unwrap_or(0);
                            c.members
                                .get(&sid)
                                .and_then(|m| {
                                    m.live.as_ref().map(|l| {
                                        let sp = if real > 0 && l.height > 0 {
                                            format!("{}p • {real} FPS", l.height)
                                        } else if l.height > 0 && l.fps > 0 {
                                            format!("{}p • {} FPS", l.height, l.fps)
                                        } else {
                                            String::new()
                                        };
                                        (m.profile.display_name.clone(), l.title.clone(), sp)
                                    })
                                })
                                .unwrap_or_else(|| {
                                    ("Transmissão".into(), String::new(), String::new())
                                })
                        }
                    };
                    live_badge(tui, false);
                    tui.label(
                        RichText::new(who)
                            .font(bold_font(14.0))
                            .color(Color32::WHITE),
                    );
                    if !spec.is_empty() {
                        tui.label(
                            RichText::new(spec)
                                .small()
                                .color(Color32::from_white_alpha(185)),
                        );
                    }
                    if !title.is_empty() {
                        tui.add(
                            egui::Label::new(
                                RichText::new(title)
                                    .small()
                                    .color(Color32::from_white_alpha(140)),
                            )
                            .truncate(),
                        );
                    }
                }
                None => {
                    tui.label(RichText::new("🔊").color(GREEN));
                    tui.label(
                        RichText::new(format!("Sala de voz • {} na ligação", voice_ids.len()))
                            .font(bold_font(14.0))
                            .color(Color32::WHITE),
                    );
                }
            }
            tui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let full_label = if self.stage_full {
                    "Sair da tela cheia (Esc)"
                } else {
                    "Tela cheia"
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(full_label).small().color(Color32::WHITE))
                            .frame(false),
                    )
                    .clicked()
                {
                    *toggle_full = true;
                }
                if self.stage_focus.is_some()
                    && ui
                        .add(
                            egui::Button::new(
                                RichText::new("Fechar tela")
                                    .small()
                                    .color(Color32::WHITE),
                            )
                            .frame(false),
                        )
                        .clicked()
                {
                    *close_focus = true;
                }
                if matches!(self.stage_focus, Some(StageFocus::Watch(_))) {
                    let mut v = self.stream_volume;
                    let r = ui
                        .add(egui::Slider::new(&mut v, 0.0..=2.0).show_value(false))
                        .on_hover_text(format!("Volume do som da tela: {}%", (v * 100.0).round()));
                    ui.label(
                        RichText::new("Som")
                            .small()
                            .color(Color32::from_white_alpha(190)),
                    );
                    if r.changed() {
                        *new_stream_vol = Some(v);
                    }
                }
            });
        };
        if hud_alpha > 0.04 {
            if fs_video {
                egui::Area::new(egui::Id::new("fs_top_hud"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(top.min - Vec2::new(8.0, 4.0))
                    .show(&ctx, |ui| {
                        egui::Frame::NONE
                            .fill(Color32::from_black_alpha((hud_alpha * 180.0) as u8))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.set_min_width(top.width());
                                ui.set_max_width(top.width());
                                ui.horizontal(|ui| {
                                    render_top(
                                        ui,
                                        &mut close_focus,
                                        &mut toggle_full,
                                        &mut new_stream_vol,
                                    );
                                });
                            });
                    });
            } else {
                let mut tui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(top)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                render_top(
                    &mut tui,
                    &mut close_focus,
                    &mut toggle_full,
                    &mut new_stream_vol,
                );
            }
        }

        // área de conteúdo e barra de controles
        let controls_h = if fs_video { 0.0 } else { 64.0 };
        let content = if fs_video {
            stage
        } else {
            Rect::from_min_max(
                Pos2::new(stage.left() + 12.0, top.bottom() + 8.0),
                Pos2::new(stage.right() - 12.0, stage.bottom() - controls_h),
            )
        };

        let mut actions_watch: Option<u32> = None;
        let mut open_profile: Option<u32> = None;
        let mut open_music = false;

        // tiles: pessoas + transmissões + DJ (apenas IDs, sem clonar perfis/avatares por frame)
        enum Tile {
            Person(u32),
            Stream(u32),
            Dj,
        }
        let mut tiles: Vec<Tile> = Vec::new();
        for &id in &live_ids {
            let Some(m) = c.members.get(&id) else {
                continue;
            };
            let focused = match self.stage_focus {
                Some(StageFocus::Mine) => m.id == my_id,
                Some(StageFocus::Watch(sid)) => m.id == sid,
                None => false,
            };
            if !focused {
                tiles.push(Tile::Stream(id));
            }
        }
        for &id in &voice_ids {
            tiles.push(Tile::Person(id));
        }
        if dj_title.is_some() {
            tiles.push(Tile::Dj);
        }

        let (grid_area, video_area) = if self.stage_focus.is_some() {
            let strip = if fs_video || tiles.is_empty() {
                0.0
            } else {
                (content.height() * 0.22).clamp(70.0, 110.0)
            };
            let video = Rect::from_min_max(
                content.min,
                Pos2::new(
                    content.right(),
                    content.bottom() - strip - if strip > 0.0 { 8.0 } else { 0.0 },
                ),
            );
            let grid = Rect::from_min_max(
                Pos2::new(content.left(), content.bottom() - strip),
                content.max,
            );
            (grid, Some(video))
        } else {
            (content, None)
        };

        if let Some(v) = video_area {
            ui.painter()
                .rect_filled(v, CornerRadius::same(12), Color32::BLACK);
            let shared: Option<SharedFrame> = match self.stage_focus {
                Some(StageFocus::Mine) => self.capturer.as_ref().map(|cap| cap.preview.clone()),
                Some(StageFocus::Watch(_)) => self.decoder.as_ref().map(|dec| dec.frame.clone()),
                None => None,
            };
            let mut drew_video = false;
            if let Some(sf) = shared {
                let guard = sf.lock();
                if let Some(f) = guard.as_ref() {
                    if f.width > 0 && f.height > 0 && f.rgba.len() == f.width * f.height * 4 {
                        let need_upload = self
                            .video_tex
                            .as_ref()
                            .is_none_or(|(seq, _)| *seq != f.seq);
                        if need_upload {
                            let img = egui::ColorImage::from_rgba_unmultiplied(
                                [f.width, f.height],
                                &f.rgba,
                            );
                            match self.video_tex.as_mut() {
                                Some((seq, tex)) => {
                                    tex.set(img, egui::TextureOptions::LINEAR);
                                    *seq = f.seq;
                                }
                                None => {
                                    let tex = ctx.load_texture(
                                        "covil-live-video",
                                        img,
                                        egui::TextureOptions::LINEAR,
                                    );
                                    self.video_tex = Some((f.seq, tex));
                                }
                            }
                        }
                        if let Some((_, tex)) = &self.video_tex {
                            let aspect = f.width as f32 / f.height as f32;
                            let pad = if fs_video { 0.0 } else { 4.0 };
                            let avail_w = (v.width() - pad).max(1.0);
                            let avail_h = (v.height() - pad).max(1.0);
                            let (dw, dh) = if avail_w / avail_h > aspect {
                                (avail_h * aspect, avail_h)
                            } else {
                                (avail_w, avail_w / aspect)
                            };
                            let target = Rect::from_center_size(v.center(), Vec2::new(dw, dh));
                            egui::Image::new(tex)
                                .corner_radius(CornerRadius::same(if fs_video { 0 } else { 10 }))
                                .paint_at(ui, target);
                            let vr = ui.interact(target, ui.id().with("video-dbl"), Sense::click());
                            if vr.double_clicked() {
                                toggle_full = true;
                            }
                            drew_video = true;
                        }
                    }
                }
            }
            if !drew_video {
                let t = ui.input(|i| i.time) as f32;
                for i in 0..3 {
                    let a = ((t * 3.0 - i as f32 * 0.6).sin() * 0.5 + 0.5) * 255.0;
                    ui.painter().circle_filled(
                        v.center() + Vec2::new((i as f32 - 1.0) * 16.0, -10.0),
                        5.0,
                        theme.accent().gamma_multiply(a / 255.0),
                    );
                }
                ui.painter().text(
                    v.center() + Vec2::new(0.0, 18.0),
                    Align2::CENTER_CENTER,
                    "Aguardando vídeo…",
                    FontId::proportional(13.0),
                    Color32::from_white_alpha(170),
                );
                if self.focused {
                    ctx.request_repaint_after(std::time::Duration::from_millis(60));
                }
            }
        }

        // grade de tiles
        if !tiles.is_empty() && grid_area.height() > 20.0 {
            let n = tiles.len();
            let gap = 10.0;
            let strip_mode = video_area.is_some();
            let (cols, tw, th) = if strip_mode {
                let th = grid_area.height();
                let tw =
                    (th * 16.0 / 9.0).min((grid_area.width() - gap * (n as f32 - 1.0)) / n as f32);
                (n, tw, th)
            } else {
                let mut best = (1usize, 0.0f32, 0.0f32);
                for cols in 1..=n {
                    let rows = n.div_ceil(cols);
                    let w = (grid_area.width() - gap * (cols as f32 - 1.0)) / cols as f32;
                    let h = (grid_area.height() - gap * (rows as f32 - 1.0)) / rows as f32;
                    let (w, h) = if w / h > 16.0 / 9.0 {
                        (h * 16.0 / 9.0, h)
                    } else {
                        (w, w * 9.0 / 16.0)
                    };
                    if w > best.1 {
                        best = (cols, w, h);
                    }
                }
                best
            };
            let rows = n.div_ceil(cols);
            let total_h = rows as f32 * th + (rows as f32 - 1.0) * gap;
            for (i, tile) in tiles.iter().enumerate() {
                let row = i / cols;
                let col = i % cols;
                let in_row = if row == rows - 1 {
                    n - row * cols
                } else {
                    cols
                };
                let row_w = in_row as f32 * tw + (in_row as f32 - 1.0) * gap;
                let x0 = grid_area.center().x - row_w / 2.0 + col as f32 * (tw + gap);
                let y0 = if strip_mode {
                    grid_area.top()
                } else {
                    grid_area.center().y - total_h / 2.0
                } + row as f32 * (th + gap);
                let rect = Rect::from_min_size(Pos2::new(x0, y0), Vec2::new(tw, th));
                // entrada animada
                let key = match tile {
                    Tile::Person(id) => format!("tile-p-{id}"),
                    Tile::Stream(id) => format!("tile-s-{id}"),
                    Tile::Dj => "tile-dj".into(),
                };
                let born = ctx.data_mut(|d| {
                    *d.get_temp_mut_or_insert_with(egui::Id::new((&key, "born")), Instant::now)
                });
                let e = (born.elapsed().as_secs_f32() / 0.22).min(1.0) * appear;
                let e = 1.0 - (1.0 - e).powi(3);
                if e < 1.0 {
                    ctx.request_repaint();
                }
                let rect = Rect::from_center_size(rect.center(), rect.size() * (0.94 + 0.06 * e));
                let tile_resp = ui.interact(rect, ui.id().with((&key, "hit")), Sense::click());
                let hovered_now = tile_resp.hovered();
                let clicked = tile_resp.clicked();
                if hovered_now {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let hov = anim(&ctx, (&key, "hov"), hovered_now as u8 as f32, 0.12);
                let alpha = e;
                match tile {
                    Tile::Person(id) => {
                        let Some(m) = c.members.get(id) else {
                            continue;
                        };
                        let speaking = is_speaking(self.voice.as_ref(), my_id, m.id);
                        let sp = anim(&ctx, (&key, "sp"), speaking as u8 as f32, 0.12);
                        let top_c = rgb(m.profile.banner_top).gamma_multiply(0.55);
                        let bot_c = rgb(m.profile.banner_bottom).gamma_multiply(0.30);
                        let p = ui.painter();
                        p.rect_filled(
                            rect,
                            CornerRadius::same(14),
                            lerp(Color32::from_rgb(28, 24, 27), top_c, 0.5).gamma_multiply(alpha),
                        );
                        crate::views::gradient(
                            p,
                            rect.shrink(1.0).with_min_y(rect.center().y),
                            Color32::TRANSPARENT,
                            bot_c.gamma_multiply(alpha),
                        );
                        let border = lerp(Color32::from_white_alpha((hov * 40.0) as u8), GREEN, sp);
                        p.rect_stroke(
                            rect,
                            CornerRadius::same(14),
                            Stroke::new(1.0 + sp * 2.0, border),
                            StrokeKind::Inside,
                        );
                        let av = (th * if strip_mode { 0.5 } else { 0.38 }).clamp(28.0, 110.0);
                        let center =
                            rect.center() - Vec2::new(0.0, if strip_mode { 8.0 } else { 10.0 });
                        if sp > 0.0 {
                            let t = ui.input(|i| i.time) as f32;
                            let pulse = 0.5 + 0.5 * (t * 6.0).sin();
                            for k in 0..3 {
                                p.circle_stroke(
                                    center,
                                    av / 2.0 + 4.0 + k as f32 * 4.0 + pulse * 2.0,
                                    Stroke::new(
                                        2.0_f32,
                                        GREEN.gamma_multiply(sp * (0.55 - k as f32 * 0.17)),
                                    ),
                                );
                            }
                            if self.focused {
                                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                            }
                        }
                        let mut aui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(Rect::from_center_size(center, Vec2::splat(av))),
                        );
                        avatar(&mut aui, &mut self.tex, theme, &m.profile, av, false, false);
                        // nome
                        let name = if m.id == my_id {
                            format!("{} (você)", m.profile.display_name)
                        } else {
                            m.profile.display_name.clone()
                        };
                        let font = bold_font(if strip_mode { 11.0 } else { 13.0 });
                        let galley = ui.painter().layout_no_wrap(name, font, Color32::WHITE);
                        let mut icons = String::new();
                        if m.deafened {
                            icons.push_str(" 🎧");
                        } else if m.muted {
                            icons.push_str(" 🔇");
                        }
                        let ig =
                            ui.painter()
                                .layout_no_wrap(icons, FontId::proportional(11.0), RED);
                        let w = (galley.size().x + ig.size().x + 14.0).min(rect.width() - 12.0);
                        let pill = Rect::from_min_size(
                            rect.left_bottom() + Vec2::new(8.0, -26.0),
                            Vec2::new(w, 20.0),
                        );
                        let p = ui.painter();
                        p.rect_filled(pill, CornerRadius::same(6), Color32::from_black_alpha(150));
                        p.galley(
                            pill.left_center() + Vec2::new(7.0, -galley.size().y / 2.0),
                            galley.clone(),
                            Color32::WHITE,
                        );
                        p.galley(
                            pill.left_center()
                                + Vec2::new(7.0 + galley.size().x, -ig.size().y / 2.0),
                            ig,
                            RED,
                        );
                        if clicked {
                            open_profile = Some(m.id);
                        }
                    }
                    Tile::Stream(id) => {
                        let Some(m) = c.members.get(id) else {
                            continue;
                        };
                        let Some(l) = m.live.as_ref() else {
                            continue;
                        };
                        let p = ui.painter();
                        p.rect_filled(
                            rect,
                            CornerRadius::same(14),
                            Color32::from_rgb(20, 16, 18).gamma_multiply(alpha),
                        );
                        crate::views::gradient(
                            p,
                            rect.shrink(1.0),
                            LIVE.gamma_multiply(0.18 + hov * 0.12),
                            Color32::TRANSPARENT,
                        );
                        p.rect_stroke(
                            rect,
                            CornerRadius::same(14),
                            Stroke::new(1.0 + hov, LIVE.gamma_multiply(0.5 + hov * 0.5)),
                            StrokeKind::Inside,
                        );
                        let big = th > 120.0;
                        p.text(
                            rect.center() - Vec2::new(0.0, if big { 18.0 } else { 6.0 }),
                            Align2::CENTER_CENTER,
                            "📺",
                            FontId::proportional(if big { 34.0 } else { 20.0 }),
                            Color32::WHITE,
                        );
                        let who = if m.id == my_id {
                            "Sua tela".to_string()
                        } else {
                            format!("Tela de {}", m.profile.display_name)
                        };
                        p.text(
                            rect.center() + Vec2::new(0.0, if big { 16.0 } else { 14.0 }),
                            Align2::CENTER_CENTER,
                            who,
                            bold_font(if big { 14.0 } else { 11.0 }),
                            Color32::WHITE,
                        );
                        if big {
                            p.text(
                                rect.center() + Vec2::new(0.0, 34.0),
                                Align2::CENTER_CENTER,
                                if hov > 0.5 {
                                    "Clique para assistir".to_string()
                                } else {
                                    l.title.clone()
                                },
                                FontId::proportional(12.0),
                                Color32::from_white_alpha(170),
                            );
                        }
                        let mut bui =
                            ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(
                                rect.min + Vec2::new(8.0, 8.0),
                                Vec2::new(90.0, 20.0),
                            )));
                        live_badge(&mut bui, !big);
                        if clicked {
                            actions_watch = Some(m.id);
                        }
                    }
                    Tile::Dj => {
                        let speaking = is_speaking(self.voice.as_ref(), my_id, BOT_ID);
                        let sp = anim(&ctx, (&key, "sp"), speaking as u8 as f32, 0.12);
                        let p = ui.painter();
                        p.rect_filled(
                            rect,
                            CornerRadius::same(14),
                            Color32::from_rgb(34, 28, 14).gamma_multiply(alpha),
                        );
                        p.rect_stroke(
                            rect,
                            CornerRadius::same(14),
                            Stroke::new(1.0 + sp * 2.0, lerp(GOLD.gamma_multiply(0.3), GOLD, sp)),
                            StrokeKind::Inside,
                        );
                        // barrinhas de equalizador
                        let t = ui.input(|i| i.time) as f32;
                        let bars = 5;
                        let bw = (rect.width() * 0.05).clamp(3.0, 9.0);
                        let base_y = rect.center().y + th * 0.12;
                        for b in 0..bars {
                            let hgt = th
                                * 0.32
                                * (0.25 + 0.75 * sp * ((t * (4.0 + b as f32)).sin() * 0.5 + 0.5));
                            let x = rect.center().x + (b as f32 - 2.0) * (bw + 4.0);
                            p.rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(x - bw / 2.0, base_y - hgt),
                                    Pos2::new(x + bw / 2.0, base_y),
                                ),
                                CornerRadius::same(2),
                                GOLD,
                            );
                        }
                        if sp > 0.0 && self.focused {
                            ctx.request_repaint_after(std::time::Duration::from_millis(50));
                        }
                        let title = dj_title.as_deref().unwrap_or_default();
                        let pill = Rect::from_min_size(
                            rect.left_bottom() + Vec2::new(8.0, -26.0),
                            Vec2::new(rect.width() - 16.0, 20.0),
                        );
                        p.rect_filled(pill, CornerRadius::same(6), Color32::from_black_alpha(150));
                        let g = p.layout(
                            format!("🎵 DJ Covil — {title}"),
                            FontId::proportional(11.5),
                            GOLD,
                            pill.width() - 12.0,
                        );
                        let g = if g.rows.len() > 1 {
                            p.layout_no_wrap("🎵 DJ Covil".into(), FontId::proportional(11.5), GOLD)
                        } else {
                            g
                        };
                        p.galley(
                            pill.left_center() + Vec2::new(7.0, -g.size().y / 2.0),
                            g,
                            GOLD,
                        );
                        if clicked {
                            open_music = true;
                        }
                    }
                }
            }
        } else if video_area.is_none() {
            ui.painter().text(
                content.center(),
                Align2::CENTER_CENTER,
                "Ninguém na sala de voz ainda",
                FontId::proportional(15.0),
                Color32::from_white_alpha(140),
            );
        }

        // barra de controles (flutuante com fade em tela cheia)
        let bar = Rect::from_center_size(
            Pos2::new(
                stage.center().x,
                stage.bottom() - if fs_video { 38.0 } else { controls_h / 2.0 },
            ),
            Vec2::new(340.0, 48.0),
        );
        let mut leave = false;
        let mut join = false;
        let mut mute = false;
        let mut deaf = false;
        let mut share = false;
        let mut music = false;
        let mut stop_share = false;
        let (muted, deafened) = self
            .conn
            .as_ref()
            .map(|c| (c.muted, c.deafened))
            .unwrap_or_default();
        let live = self.capturer.is_some();
        if hud_alpha > 0.04 {
            if fs_video {
                ui.painter().rect_filled(
                    bar.expand2(Vec2::new(12.0, 6.0)),
                    CornerRadius::same(28),
                    Color32::from_black_alpha((hud_alpha * 185.0) as u8),
                );
            }
            let mut b = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(bar)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            b.set_opacity(hud_alpha);
            b.spacing_mut().item_spacing.x = 12.0;
            if in_voice {
                let w = 5.0 * 44.0 + 4.0 * 12.0;
                b.add_space((bar.width() - w) / 2.0);
                mute = round_btn(
                    &mut b,
                    theme,
                    44.0,
                    if muted { "🔇" } else { "🎤" },
                    if muted {
                        "Ligar microfone"
                    } else {
                        "Mutar microfone"
                    },
                    Btn {
                        active: !muted,
                        danger: muted,
                        ..Default::default()
                    },
                )
                .clicked();
                deaf = round_btn(
                    &mut b,
                    theme,
                    44.0,
                    "🎧",
                    if deafened {
                        "Voltar a ouvir"
                    } else {
                        "Ensurdecer"
                    },
                    Btn {
                        active: !deafened,
                        danger: deafened,
                        ..Default::default()
                    },
                )
                .clicked();
                let r = round_btn(
                    &mut b,
                    theme,
                    44.0,
                    "📺",
                    if live {
                        "Parar de transmitir"
                    } else {
                        "Transmitir tela"
                    },
                    Btn {
                        live,
                        accent: !live,
                        ..Default::default()
                    },
                );
                if r.clicked() {
                    if live {
                        stop_share = true;
                    } else {
                        share = true;
                    }
                }
                music = round_btn(&mut b, theme, 44.0, "🎵", "DJ Covil", Btn::default()).clicked();
                leave = round_btn(
                    &mut b,
                    theme,
                    44.0,
                    "📞",
                    "Sair da ligação",
                    Btn {
                        danger: true,
                        ..Default::default()
                    },
                )
                .clicked();
            } else {
                b.add_space((bar.width() - 220.0) / 2.0);
                let r = b.add_sized(
                    [220.0, 42.0],
                    egui::Button::new(
                        RichText::new("🔊  Entrar na sala de voz")
                            .font(bold_font(14.0))
                            .color(Color32::WHITE),
                    )
                    .fill(GREEN.gamma_multiply(0.85))
                    .corner_radius(CornerRadius::same(21)),
                );
                join = r.clicked();
            }
        }

        // aplica
        if let Some(v) = new_stream_vol {
            self.set_stream_volume(v);
        }
        if toggle_full {
            self.set_stage_fullscreen(&ctx, !self.stage_full);
        }
        if close_focus {
            match self.stage_focus {
                Some(StageFocus::Watch(_)) => self.close_watch(),
                _ => self.stage_focus = None,
            }
        }
        if let Some(sid) = actions_watch {
            self.watch_stream(sid);
        }
        if let Some(id) = open_profile {
            self.modal = Modal::Profile { id };
        }
        if open_music || music {
            self.modal = Modal::Music;
        }
        if mute {
            self.set_mute(!muted, deafened && !muted);
        }
        if deaf {
            self.set_mute(!deafened, !deafened);
        }
        if share {
            self.start_share();
        }
        if stop_share {
            self.stop_stream();
        }
        if leave {
            self.leave_voice();
        }
        if join {
            self.join_voice();
        }
    }

    // ============================== SELETOR DE TELA NATIVO ==============================

    pub fn ui_share_picker(&mut self, ctx: &egui::Context, theme: &Theme, open: &mut bool) {
        let mut chosen: Option<CaptureSource> = None;
        let mut refresh = false;
        let mut cancel = false;
        egui::Window::new(RichText::new("Transmitir tela").font(title_font(18.0)))
            .open(open)
            .collapsible(false)
            .resizable(false)
            .fixed_size([560.0, 500.0])
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Qualidade e fluidez (H.264 nativo, sem Piik e sem navegador)")
                        .small()
                        .color(theme.muted()),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for preset in StreamPreset::ALL {
                        let sel = self.stream_preset == preset;
                        let btn = egui::Button::new(
                            RichText::new(preset.label())
                                .small()
                                .color(if sel { Color32::WHITE } else { theme.text() }),
                        )
                        .fill(if sel {
                            theme.accent()
                        } else {
                            Color32::from_white_alpha(10)
                        })
                        .corner_radius(CornerRadius::same(14));
                        if ui.add(btn).clicked() {
                            self.stream_preset = preset;
                        }
                    }
                });
                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.share_with_audio,
                    "Compartilhar som do sistema (exclui o som do Covil, sem eco)",
                );
                ui.add_space(6.0);
                // Status do motor GPU (FFmpeg: NVIDIA NVENC / AMD AMF / Intel QSV).
                if crate::tools::ffmpeg_installed() {
                    ui.label(
                        RichText::new("✔ Motor GPU (FFmpeg) pronto — NVIDIA NVENC / AMD AMF / Intel QSV + DJ instantâneo")
                            .small()
                            .color(Color32::from_rgb(35, 165, 90)),
                    );
                } else {
                    let st = self.tools_install.lock().clone();
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(240, 178, 50, 22))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(240, 178, 50)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("⚡ Motor GPU 60 FPS não instalado")
                                            .font(bold_font(12.5))
                                            .color(Color32::from_rgb(240, 178, 50)),
                                    );
                                    ui.label(
                                        RichText::new("Instale o FFmpeg (1 clique) para 60 FPS reais na GPU NVIDIA/AMD e DJ instantâneo.")
                                            .small()
                                            .color(theme.muted()),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !st.running
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Instalar motor GPU")
                                                        .font(bold_font(12.0))
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(theme.accent())
                                                .corner_radius(CornerRadius::same(12)),
                                            )
                                            .clicked()
                                    {
                                        crate::tools::start_install_ffmpeg(
                                            self.tools_install.clone(),
                                            self.repaint.clone(),
                                        );
                                    }
                                });
                            });
                            if st.running {
                                ui.add_space(4.0);
                                ui.add(
                                    egui::ProgressBar::new(st.progress)
                                        .text(&st.step)
                                        .animate(true),
                                );
                            } else if let Some(err) = &st.error {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(format!("Erro: {err}"))
                                        .small()
                                        .color(Color32::from_rgb(242, 63, 67)),
                                );
                            }
                        });
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    for (idx, label) in [
                        (0u8, format!("Telas ({})", self.share_monitors.len())),
                        (1u8, format!("Janelas e jogos ({})", self.share_windows.len())),
                    ] {
                        let sel = self.share_tab == idx;
                        if ui
                            .add(
                                egui::Button::new(RichText::new(label).font(bold_font(13.5)))
                                    .selected(sel)
                                    .corner_radius(CornerRadius::same(14)),
                            )
                            .clicked()
                        {
                            self.share_tab = idx;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Atualizar lista").clicked() {
                            refresh = true;
                        }
                    });
                });
                ui.add_space(8.0);
                let items = if self.share_tab == 0 {
                    &self.share_monitors
                } else {
                    &self.share_windows
                };
                ScrollArea::vertical()
                    .max_height(265.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.add_space(40.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("Nenhuma fonte encontrada nesta aba.")
                                        .color(theme.muted()),
                                );
                            });
                            return;
                        }
                        for item in items {
                            let (w, h) = item.dimensions();
                            let resp = ui.add_sized(
                                [ui.available_width(), 44.0],
                                egui::Button::new(
                                    RichText::new(format!("{}   ({}×{})", item.title(), w, h))
                                        .font(bold_font(13.0)),
                                ),
                            );
                            if resp.clicked() {
                                chosen = Some(item.clone());
                            }
                            ui.add_space(4.0);
                        }
                    });
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                });
            });
        if refresh {
            self.refresh_share_sources();
        }
        if let Some(src) = chosen {
            self.begin_capture(src);
        }
        if cancel {
            *open = false;
        }
    }
}
