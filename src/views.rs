//! Toda a parte visual do Covil (egui).

use crate::account::{self, SoundClip, Vault};
use crate::app::*;
use crate::protocol::*;
use crate::theme::{c as rgb, Theme};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Key, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, Vec2,
};
use regex::Regex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

const QUICK_REACTIONS: [&str; 10] = ["👍", "😂", "❤", "🔥", "😮", "😢", "🎮", "💀", "👀", "✅"];
const EMOJI_PICK: [&str; 40] = [
    "😀", "😁", "😂", "🤣", "😅", "😊", "😍", "😎", "🤔", "😐", "🙄", "😴", "😭", "😡", "🤯", "🥳",
    "😈", "💀", "👻", "🤡", "👍", "👎", "👏", "🙏", "💪", "🤝", "✌", "🔥", "✨", "💯", "❤", "💔",
    "🎮", "🕹", "🏆", "🎉", "🍕", "☕", "🚀", "⚡",
];

/// Perfil visual do DJ Covil (dourado).
pub fn dj_profile() -> Profile {
    Profile {
        display_name: "DJ Covil".into(),
        name_color: [255, 196, 0],
        avatar_ring_on: true,
        avatar_ring: [255, 196, 0],
        ..Profile::default()
    }
}

pub enum Action {
    Watch(String),
    React(u64, String, bool),
    Reply(u64),
    Edit(u64, String),
    Delete(u64),
    Download(Attachment),
    Profile(UserKey),
    Url(String),
    OpenPath(PathBuf),
    Copy(String),
}

fn token_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r":([a-z0-9_]{2,32}):|https?://[^\s<>]+").unwrap())
}

fn fmt_time(ts: i64, h24: bool) -> String {
    use chrono::{Local, TimeZone};
    match Local.timestamp_opt(ts, 0).single() {
        Some(t) => {
            let today = Local::now().date_naive() == t.date_naive();
            let hm = if h24 {
                t.format("%H:%M").to_string()
            } else {
                t.format("%I:%M %p").to_string()
            };
            if today {
                format!("Hoje às {hm}")
            } else {
                format!("{} {hm}", t.format("%d/%m/%Y"))
            }
        }
        None => String::new(),
    }
}

fn presence_color(p: Presence) -> Color32 {
    match p {
        Presence::Online => Color32::from_rgb(35, 165, 90),
        Presence::Idle => Color32::from_rgb(240, 178, 50),
        Presence::DoNotDisturb => Color32::from_rgb(242, 63, 67),
        Presence::Invisible => Color32::from_rgb(128, 132, 142),
    }
}

/// Avatar redondo com moldura opcional, bolinha de status e anel de fala.
pub fn avatar(
    ui: &mut egui::Ui,
    tex: &mut Textures,
    theme: &Theme,
    p: &Profile,
    size: f32,
    speaking: bool,
    show_presence: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let painter = ui.painter_at(rect.expand(4.0));
    let center = rect.center();
    let r = size / 2.0;
    if p.avatar_ring_on {
        painter.circle_stroke(center, r + 1.5, Stroke::new(2.5_f32, rgb(p.avatar_ring)));
    }
    if speaking {
        painter.circle_stroke(
            center,
            r + 2.0,
            Stroke::new(2.5_f32, Color32::from_rgb(35, 165, 90)),
        );
    }
    let texture = p.avatar_png.as_ref().and_then(|b| tex.get(b));
    match texture {
        Some(t) => {
            egui::Image::new(&t)
                .corner_radius(CornerRadius::same((r.min(127.0)) as u8))
                .paint_at(ui, rect);
        }
        None => {
            painter.circle_filled(center, r, theme.accent());
            let initial = p
                .display_name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            painter.text(
                center,
                Align2::CENTER_CENTER,
                initial,
                FontId::proportional(size * 0.45),
                Color32::WHITE,
            );
        }
    }
    if show_presence {
        let dot = egui::pos2(rect.right() - size * 0.14, rect.bottom() - size * 0.14);
        painter.circle_filled(dot, size * 0.16, theme.sidebar());
        painter.circle_filled(dot, size * 0.11, presence_color(p.presence));
    }
    resp
}

pub fn gradient(painter: &egui::Painter, rect: egui::Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// Cartão de perfil (igual ao popout do Discord, com tudo do Nitro).
pub fn profile_card(
    ui: &mut egui::Ui,
    tex: &mut Textures,
    theme: &Theme,
    p: &Profile,
    key: Option<&UserKey>,
    width: f32,
) {
    let banner_h = 96.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, banner_h), Sense::hover());
    match p.banner_png.as_ref().and_then(|b| tex.get(b)) {
        Some(t) => {
            egui::Image::new(&t)
                .corner_radius(CornerRadius::same(theme.corner_radius))
                .paint_at(ui, rect);
        }
        None => gradient(ui.painter(), rect, rgb(p.banner_top), rgb(p.banner_bottom)),
    }
    ui.add_space(-34.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        avatar(ui, tex, theme, p, 68.0, false, true);
    });
    ui.add_space(4.0);
    ui.label(
        RichText::new(&p.display_name)
            .size(20.0)
            .strong()
            .color(rgb(p.name_color)),
    );
    if !p.pronouns.is_empty() {
        ui.label(RichText::new(&p.pronouns).small().color(theme.muted()));
    }
    if !p.status_text.is_empty() || !p.status_emoji.is_empty() {
        ui.label(format!("{} {}", p.status_emoji, p.status_text));
    }
    ui.label(
        RichText::new(format!("• {}", p.presence.label()))
            .small()
            .color(presence_color(p.presence)),
    );
    if !p.bio.is_empty() {
        ui.separator();
        ui.label(
            RichText::new("SOBRE MIM")
                .small()
                .strong()
                .color(theme.muted()),
        );
        ui.label(&p.bio);
    }
    if let Some(k) = key {
        ui.separator();
        ui.label(RichText::new(format!("🔑 ID verificado: {}", short_key(k))).small().color(theme.muted()))
            .on_hover_text("Identidade criptográfica (Ed25519). Ninguém consegue se passar por essa pessoa sem a conta dela.");
    }
}

fn rich_text(
    ui: &mut egui::Ui,
    tex: &mut Textures,
    theme: &Theme,
    emojis: &std::collections::BTreeMap<String, CustomEmoji>,
    text: &str,
    actions: &mut Vec<Action>,
) {
    let re = token_re();
    // Mensagem só de emojis personalizados = emojis grandes.
    let only_emojis = {
        let rest = re.replace_all(text, |c: &regex::Captures| {
            if c.get(1).is_some_and(|n| emojis.contains_key(n.as_str())) {
                String::new()
            } else {
                c[0].to_string()
            }
        });
        rest.trim().is_empty() && re.is_match(text)
    };
    let esize = if only_emojis { 44.0 } else { 22.0 };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut last = 0;
        for m in re.captures_iter(text) {
            let whole = m.get(0).unwrap();
            if whole.start() > last {
                ui.label(&text[last..whole.start()]);
            }
            last = whole.end();
            if let Some(name) = m.get(1) {
                if let Some(e) = emojis.get(name.as_str()) {
                    if let Some(t) = tex.get(&e.png) {
                        ui.add(egui::Image::new(&t).fit_to_exact_size(Vec2::splat(esize)))
                            .on_hover_text(format!(":{}:", e.name));
                        continue;
                    }
                }
                ui.label(whole.as_str());
            } else {
                let url = whole.as_str().to_string();
                let r = ui.add(
                    egui::Label::new(RichText::new(&url).color(theme.accent()).underline())
                        .sense(Sense::click()),
                );
                if r.on_hover_text("Abrir no navegador").clicked() {
                    actions.push(Action::Url(url));
                }
            }
        }
        if last < text.len() {
            ui.label(&text[last..]);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn message_ui(
    ui: &mut egui::Ui,
    tex: &mut Textures,
    theme: &Theme,
    conn: &Conn,
    msg: &ChatMessage,
    grouped: bool,
    my_key: &UserKey,
    downloaded: &HashMap<u64, PathBuf>,
    actions: &mut Vec<Action>,
) {
    let author = conn.member_by_key(&msg.author_key);
    let fallback: Option<Profile>;
    let profile: &Profile = if msg.author_key == BOT_KEY {
        fallback = Some(dj_profile());
        fallback.as_ref().unwrap()
    } else if let Some(a) = author {
        &a.profile
    } else {
        fallback = Some(Profile {
            display_name: msg.author_name.clone(),
            ..Profile::default()
        });
        fallback.as_ref().unwrap()
    };
    let mine = &msg.author_key == my_key;
    let avatar_size = if theme.compact_messages { 26.0 } else { 40.0 };
    let resp = ui
        .horizontal(|ui| {
            ui.set_width(ui.available_width());
            if theme.show_avatars {
                if grouped {
                    ui.add_space(avatar_size + 16.0);
                } else {
                    let r = avatar(ui, tex, theme, profile, avatar_size, false, false);
                    if r.clicked() {
                        actions.push(Action::Profile(msg.author_key));
                    }
                    ui.add_space(8.0);
                }
            }
            ui.vertical(|ui| {
                if !grouped {
                    ui.horizontal(|ui| {
                        let name = ui.add(
                            egui::Label::new(
                                RichText::new(&profile.display_name)
                                    .strong()
                                    .color(rgb(profile.name_color)),
                            )
                            .sense(Sense::click()),
                        );
                        if name.clicked() {
                            actions.push(Action::Profile(msg.author_key));
                        }
                        if author.is_some_and(|a| a.is_host) {
                            ui.label(RichText::new("👑").small())
                                .on_hover_text("Anfitrião do Covil");
                        }
                        ui.label(
                            RichText::new(fmt_time(msg.ts, theme.time_24h))
                                .small()
                                .color(theme.muted()),
                        );
                    });
                }
                if let Some(rid) = msg.reply_to {
                    let preview = conn
                        .messages
                        .iter()
                        .find(|m| m.id == rid)
                        .map(|m| {
                            format!(
                                "↪ {}: {}",
                                m.author_name,
                                m.text.chars().take(80).collect::<String>()
                            )
                        })
                        .unwrap_or_else(|| "↪ mensagem apagada".into());
                    ui.label(
                        RichText::new(preview)
                            .small()
                            .italics()
                            .color(theme.muted()),
                    );
                }
                match &msg.kind {
                    MessageKind::Stream { url } => {
                        let live = conn
                            .members
                            .values()
                            .any(|m| m.live.as_ref().is_some_and(|l| &l.url == url));
                        egui::Frame::NONE
                            .fill(theme.panel())
                            .stroke(Stroke::new(
                                1.0_f32,
                                if live {
                                    crate::views_call::LIVE.gamma_multiply(0.8)
                                } else {
                                    Color32::from_white_alpha(18)
                                },
                            ))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if live {
                                        crate::views_call::live_badge(ui, false);
                                    } else {
                                        ui.label(
                                            RichText::new("ENCERRADA").small().color(theme.muted()),
                                        );
                                    }
                                    ui.label(
                                        RichText::new(format!("Tela de {}", profile.display_name))
                                            .font(crate::theme::bold_font(14.0)),
                                    );
                                });
                                if !msg.text.is_empty() {
                                    ui.label(RichText::new(&msg.text).color(theme.muted()));
                                }
                                if live {
                                    ui.add_space(2.0);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("▶  Assistir na ligação")
                                                        .font(crate::theme::bold_font(13.5))
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(theme.accent()),
                                            )
                                            .clicked()
                                        {
                                            actions.push(Action::Watch(url.clone()));
                                        }
                                        if ui.small_button("🌐 No navegador").clicked() {
                                            actions.push(Action::Url(url.clone()));
                                        }
                                        if ui.small_button("📋 Copiar link").clicked() {
                                            actions.push(Action::Copy(url.clone()));
                                        }
                                    });
                                }
                            });
                    }
                    MessageKind::System => {
                        ui.label(RichText::new(&msg.text).italics().color(theme.muted()));
                    }
                    MessageKind::Normal => {
                        if !msg.text.is_empty() {
                            rich_text(ui, tex, theme, &conn.emojis, &msg.text, actions);
                        }
                        if msg.edited {
                            ui.label(RichText::new("(editado)").small().color(theme.muted()));
                        }
                    }
                }
                for a in &msg.attachments {
                    if let Some(t) = a.thumb_png.as_ref().and_then(|b| tex.get(b)) {
                        let r = ui.add(
                            egui::Image::new(&t)
                                .max_size(Vec2::new(360.0, 280.0))
                                .corner_radius(CornerRadius::same(theme.corner_radius))
                                .sense(Sense::click()),
                        );
                        if r.on_hover_text("Clique para baixar o original").clicked() {
                            actions.push(Action::Download(a.clone()));
                        }
                    }
                    egui::Frame::NONE
                        .fill(theme.panel())
                        .corner_radius(CornerRadius::same(theme.corner_radius))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("📄").size(20.0));
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&a.name).strong());
                                    ui.label(
                                        RichText::new(human_size(a.size))
                                            .small()
                                            .color(theme.muted()),
                                    );
                                });
                                if let Some(p) = downloaded.get(&a.file_id) {
                                    if ui.button("📂 Abrir pasta").clicked() {
                                        actions.push(Action::OpenPath(p.clone()));
                                    }
                                } else if ui.button("⬇ Baixar").clicked() {
                                    actions.push(Action::Download(a.clone()));
                                }
                            });
                        });
                }
                if !msg.reactions.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for (emoji, who) in &msg.reactions {
                            let me_too = who.contains(my_key);
                            let label =
                                match emoji.strip_prefix(':').and_then(|s| s.strip_suffix(':')) {
                                    Some(_) => format!("{emoji} {}", who.len()),
                                    None => format!("{emoji} {}", who.len()),
                                };
                            let names: Vec<String> = who
                                .iter()
                                .map(|k| {
                                    conn.member_by_key(k)
                                        .map(|m| m.profile.display_name.clone())
                                        .unwrap_or_else(|| short_key(k))
                                })
                                .collect();
                            let r = ui
                                .add(egui::Button::new(label).selected(me_too))
                                .on_hover_text(names.join(", "));
                            if r.clicked() {
                                actions.push(Action::React(msg.id, emoji.clone(), !me_too));
                            }
                        }
                    });
                }
            });
        })
        .response;
    let id = msg.id;
    let text = msg.text.clone();
    resp.context_menu(|ui| {
        ui.horizontal_wrapped(|ui| {
            for e in QUICK_REACTIONS {
                if ui.button(e).clicked() {
                    actions.push(Action::React(id, e.to_string(), true));
                    ui.close_menu();
                }
            }
        });
        if !conn.emojis.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for e in conn.emojis.values().take(24) {
                    if let Some(t) = tex.get(&e.png) {
                        if ui
                            .add(egui::ImageButton::new(
                                egui::Image::new(&t).fit_to_exact_size(Vec2::splat(20.0)),
                            ))
                            .clicked()
                        {
                            actions.push(Action::React(id, format!(":{}:", e.name), true));
                            ui.close_menu();
                        }
                    }
                }
            });
        }
        ui.separator();
        if ui.button("↩ Responder").clicked() {
            actions.push(Action::Reply(id));
            ui.close_menu();
        }
        if mine && msg.kind == MessageKind::Normal && ui.button("✏ Editar").clicked() {
            actions.push(Action::Edit(id, text.clone()));
            ui.close_menu();
        }
        if ui.button("📋 Copiar texto").clicked() {
            actions.push(Action::Copy(text.clone()));
            ui.close_menu();
        }
        if (mine || conn.am_host())
            && ui
                .button(RichText::new("🗑 Apagar").color(Color32::from_rgb(242, 63, 67)))
                .clicked()
        {
            actions.push(Action::Delete(id));
            ui.close_menu();
        }
    });
}

impl App {
    // =============================== LOGIN ===============================

    pub fn ui_login(&mut self, ctx: &egui::Context) {
        let theme = crate::theme::Theme::default();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme.background()))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                // brilho de brasa no fundo
                let t = ui.input(|i| i.time) as f32;
                let p = ui.painter();
                for (i, (dx, dy, r, a)) in [
                    (-0.28f32, -0.2f32, 380.0f32, 0.05f32),
                    (0.32, 0.35, 320.0, 0.04),
                    (0.0, 0.5, 520.0, 0.03),
                ]
                .iter()
                .enumerate()
                {
                    let wob = (t * 0.4 + i as f32 * 2.1).sin() * 18.0;
                    let c = full.center()
                        + Vec2::new(dx * full.width() + wob, dy * full.height() - wob * 0.5);
                    for k in 0..24 {
                        p.circle_filled(
                            c,
                            r * (1.0 - k as f32 * 0.036),
                            theme.accent().gamma_multiply(a * 0.16),
                        );
                    }
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    ui.add_space((ui.available_height() * 0.10).max(10.0));
                    let appear = crate::views_call::anim(ctx, "login-in", 1.0, 0.6);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(120.0, 100.0), Sense::hover());
                    crate::views_call::logo(
                        ui.painter(),
                        r.center() + Vec2::new(0.0, (1.0 - appear) * 20.0),
                        84.0,
                        theme.accent(),
                        0.7 + 0.3 * (t * 1.5).sin().abs(),
                    );
                    ui.label(
                        RichText::new("Covil")
                            .font(crate::theme::title_font(46.0))
                            .color(Color32::WHITE),
                    );
                    ui.label(
                        RichText::new(
                            "A toca da sua galera: chat, voz e tela compartilhada pra jogar junto.",
                        )
                        .color(theme.muted()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let items = [
                            "🔒 Conta só no seu PC",
                            "🌐 Sem servidor central",
                            "🎁 Tudo grátis",
                        ];
                        let w: f32 = 3.0 * 150.0;
                        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                        for it in items {
                            egui::Frame::NONE
                                .fill(Color32::from_white_alpha(8))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(10, 4))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(it).small().color(theme.text()));
                                });
                        }
                    });
                    ui.add_space(22.0);
                    egui::Frame::NONE
                        .fill(theme.panel())
                        .corner_radius(CornerRadius::same(18))
                        .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(14)))
                        .shadow(egui::Shadow {
                            offset: [0, 14],
                            blur: 40,
                            spread: 0,
                            color: Color32::from_black_alpha(150),
                        })
                        .inner_margin(Margin::same(24))
                        .show(ui, |ui| {
                            ui.set_width(360.0);
                            ui.with_layout(Layout::top_down(Align::Min), |ui| self.login_form(ui));
                        });
                });
            });
    }

    fn login_form(&mut self, ui: &mut egui::Ui) {
        let mut next: Option<LoginStep> = None;
        let mut done: Option<(Vault, Option<String>, PathBuf)> = None;
        match &mut self.login {
            LoginStep::Pick => {
                ui.label(RichText::new("Quem vai entrar?").font(crate::theme::title_font(18.0)));
                ui.add_space(6.0);
                for (name, path, enc) in account::list_accounts() {
                    let label = if enc {
                        format!("🔒 {name}")
                    } else {
                        format!("👤 {name}")
                    };
                    if ui
                        .add_sized(
                            [360.0, 40.0],
                            egui::Button::new(
                                RichText::new(label).font(crate::theme::bold_font(15.0)),
                            ),
                        )
                        .clicked()
                    {
                        if enc {
                            next = Some(LoginStep::Unlock {
                                path,
                                name,
                                password: String::new(),
                                error: String::new(),
                            });
                        } else {
                            match account::load(&path, None) {
                                Ok(v) => done = Some((v, None, path)),
                                Err(e) => self.toasts.push(Toast {
                                    text: format!("{e:#}"),
                                    at: std::time::Instant::now(),
                                }),
                            }
                        }
                    }
                }
                ui.add_space(10.0);
                if ui.button("➕ Criar nova conta local").clicked() {
                    next = Some(LoginStep::Create {
                        name: String::new(),
                        password: String::new(),
                        confirm: String::new(),
                        error: String::new(),
                    });
                }
            }
            LoginStep::Unlock {
                path,
                name,
                password,
                error,
            } => {
                ui.label(
                    RichText::new(format!("Oi de novo, {name}!"))
                        .font(crate::theme::title_font(18.0)),
                );
                ui.label(
                    RichText::new("Digite sua senha para abrir a conta.")
                        .small()
                        .color(Color32::GRAY),
                );
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                let r = ui.add(
                    egui::TextEdit::singleline(password)
                        .password(true)
                        .hint_text("Senha")
                        .desired_width(360.0),
                );
                if ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                let go = ui
                    .add_sized(
                        [360.0, 36.0],
                        egui::Button::new(
                            RichText::new("Entrar")
                                .font(crate::theme::bold_font(15.0))
                                .color(Color32::WHITE),
                        )
                        .fill(ui.visuals().hyperlink_color),
                    )
                    .clicked()
                    || (enter && (r.has_focus() || r.lost_focus()));
                if go {
                    match account::load(path, Some(password)) {
                        Ok(v) => done = Some((v, Some(password.clone()), path.clone())),
                        Err(e) => *error = format!("{e:#}"),
                    }
                }
                if !error.is_empty() {
                    ui.colored_label(Color32::from_rgb(242, 63, 67), error.as_str());
                }
                if ui.small_button("Voltar").clicked() {
                    next = Some(LoginStep::Pick);
                }
            }
            LoginStep::Create {
                name,
                password,
                confirm,
                error,
            } => {
                ui.label(RichText::new("Criar conta local").font(crate::theme::title_font(18.0)));
                ui.label(
                    RichText::new("Fica só neste PC. Sem e-mail, sem telefone, sem servidor.")
                        .small()
                        .color(Color32::GRAY),
                );
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(name)
                        .hint_text("Nome de usuário")
                        .desired_width(360.0),
                );
                ui.add(
                    egui::TextEdit::singleline(password)
                        .password(true)
                        .hint_text("Senha (recomendado)")
                        .desired_width(360.0),
                );
                ui.add(
                    egui::TextEdit::singleline(confirm)
                        .password(true)
                        .hint_text("Confirme a senha")
                        .desired_width(360.0),
                );
                ui.label(
                    RichText::new("Com senha, o arquivo da conta é cifrado (Argon2id + XChaCha20-Poly1305). Sem a senha ninguém lê nada — nem nós. Se esquecer, não tem recuperação.")
                        .small()
                        .color(Color32::GRAY),
                );
                if ui
                    .add_sized(
                        [360.0, 36.0],
                        egui::Button::new(
                            RichText::new("Criar conta")
                                .font(crate::theme::bold_font(15.0))
                                .color(Color32::WHITE),
                        )
                        .fill(ui.visuals().hyperlink_color),
                    )
                    .clicked()
                {
                    let n = name.trim().to_string();
                    let path = account::account_path(&n);
                    if n.len() < 2 {
                        *error = "Escolha um nome com pelo menos 2 letras.".into();
                    } else if password != confirm {
                        *error = "As senhas não conferem.".into();
                    } else if path.exists() {
                        *error = "Já existe uma conta com esse nome neste PC.".into();
                    } else {
                        let v = Vault::new(&n);
                        let pw = if password.is_empty() {
                            None
                        } else {
                            Some(password.clone())
                        };
                        match account::save(&v, pw.as_deref(), &path) {
                            Ok(()) => done = Some((v, pw, path)),
                            Err(e) => *error = format!("{e:#}"),
                        }
                    }
                }
                if !error.is_empty() {
                    ui.colored_label(Color32::from_rgb(242, 63, 67), error.as_str());
                }
                if !account::list_accounts().is_empty()
                    && ui.small_button("Já tenho conta").clicked()
                {
                    next = Some(LoginStep::Pick);
                }
            }
        }
        if let Some(n) = next {
            self.login = n;
        }
        if let Some((v, pw, path)) = done {
            self.login_done(v, pw, path);
        }
    }

    // =============================== PRINCIPAL ===============================

    pub fn ui_main(&mut self, ctx: &egui::Context) {
        let theme = self.vault.as_ref().unwrap().theme.clone();

        // arquivos arrastados para a janela
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty()
            && self
                .conn
                .as_ref()
                .is_some_and(|c| c.state == ConnState::Connected)
        {
            self.upload_files(dropped);
        }

        // Tecla de falar com a janela em foco (fora do Windows a tecla global não existe).
        if let Some(v) = &self.voice {
            if self.vault.as_ref().unwrap().audio.push_to_talk && !cfg!(windows) {
                let held = ctx.input(|i| i.key_down(Key::V));
                v.send(crate::voice::AudioCmd::PttHeld(held));
            }
        }

        let rail_fill = crate::theme::shade(theme.sidebar, -6);
        egui::SidePanel::left("servers")
            .exact_width(72.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(rail_fill))
            .show(ctx, |ui| self.ui_servers(ui, &theme));
        egui::SidePanel::left("channels")
            .exact_width(244.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(theme.sidebar()))
            .show(ctx, |ui| self.ui_channels(ui, &theme));

        let wide_enough = ctx.screen_rect().width() >= 1020.0;
        let show_members = self.conn.is_some()
            && self.sidebar_members
            && !self.stage_full
            && (wide_enough || !self.call_visible());
        if show_members {
            egui::SidePanel::right("members")
                .default_width(230.0)
                .show_separator_line(false)
                .frame(
                    egui::Frame::NONE
                        .fill(theme.sidebar())
                        .inner_margin(Margin::same(12)),
                )
                .show(ctx, |ui| self.ui_members(ui, &theme));
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme.background())
                    .inner_margin(Margin::same(0)),
            )
            .show(ctx, |ui| {
                if self.conn.is_some() {
                    self.ui_chat_header(ui, &theme);
                    if self.call_visible() {
                        let avail = ui.available_height();
                        let h = if self.stage_full {
                            avail
                        } else {
                            (avail * self.stage_frac).clamp(220.0, (avail - 160.0).max(220.0))
                        };
                        self.ui_call(ui, &theme, h);
                        if !self.stage_full {
                            // divisória arrastável entre a ligação e o chat
                            let (r, resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 8.0),
                                Sense::drag(),
                            );
                            let hov = resp.hovered() || resp.dragged();
                            ui.painter().rect_filled(
                                egui::Rect::from_center_size(r.center(), Vec2::new(46.0, 4.0)),
                                CornerRadius::same(2),
                                if hov {
                                    theme.accent()
                                } else {
                                    Color32::from_white_alpha(28)
                                },
                            );
                            if hov {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                            }
                            if resp.dragged() {
                                self.stage_frac = (self.stage_frac
                                    + resp.drag_delta().y / avail.max(1.0))
                                .clamp(0.3, 0.85);
                            }
                        }
                    }
                    if !self.stage_full || !self.call_visible() {
                        self.ui_chat(ui, &theme);
                    }
                } else {
                    self.ui_home(ui, &theme);
                }
            });

        self.ui_modals(ctx, &theme);
        self.place_stages(ctx);

        // avisos
        if !self.toasts.is_empty() {
            egui::Area::new(egui::Id::new("toasts"))
                .anchor(Align2::RIGHT_BOTTOM, [-16.0, -80.0])
                .show(ctx, |ui| {
                    for t in &self.toasts {
                        let age = t.at.elapsed().as_secs_f32();
                        let a = (age / 0.25).min(1.0);
                        let a = 1.0 - (1.0 - a).powi(3);
                        if a < 1.0 {
                            ctx.request_repaint();
                        }
                        ui.add_space((1.0 - a) * 16.0);
                        ui.scope(|ui| {
                            ui.set_opacity(a);
                            egui::Frame::NONE
                                .fill(theme.panel())
                                .corner_radius(CornerRadius::same(12))
                                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(16)))
                                .shadow(egui::Shadow {
                                    offset: [0, 8],
                                    blur: 24,
                                    spread: 0,
                                    color: Color32::from_black_alpha(130),
                                })
                                .inner_margin(Margin {
                                    left: 14,
                                    right: 14,
                                    top: 10,
                                    bottom: 10,
                                })
                                .show(ui, |ui| {
                                    ui.set_max_width(320.0);
                                    let r = ui.label(&t.text);
                                    let bar = egui::Rect::from_min_size(
                                        egui::pos2(r.rect.left() - 10.0, r.rect.top()),
                                        Vec2::new(3.0, r.rect.height()),
                                    );
                                    ui.painter().rect_filled(
                                        bar,
                                        CornerRadius::same(2),
                                        theme.accent(),
                                    );
                                });
                        });
                        ui.add_space(6.0);
                    }
                });
        }
    }

    fn ui_home(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let name = self.vault.as_ref().unwrap().profile.display_name.clone();
        let mut create = false;
        let mut join = false;
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.add_space((ui.available_height() * 0.16).max(10.0));
            let (r, _) = ui.allocate_exact_size(Vec2::new(100.0, 90.0), Sense::hover());
            crate::views_call::logo(ui.painter(), r.center(), 72.0, theme.accent(), 0.8);
            ui.label(RichText::new(format!("E aí, {name}!")).font(crate::theme::title_font(30.0)));
            ui.label(
                RichText::new("Monte a toca da galera ou entre na de um amigo.")
                    .color(theme.muted()),
            );
            ui.add_space(22.0);
            ui.horizontal(|ui| {
                let w = 2.0 * 230.0 + 16.0;
                ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                ui.spacing_mut().item_spacing.x = 16.0;
                for (i, (icon, title, sub)) in [
                    (
                        "👑",
                        "Criar meu Covil",
                        "Seu PC vira o anfitrião. Chame quem quiser.",
                    ),
                    (
                        "🔗",
                        "Entrar com convite",
                        "Cole o código covil2-… que mandaram pra você.",
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(230.0, 150.0), Sense::click());
                    let h = crate::views_call::anim(
                        ui.ctx(),
                        ("home-card", i),
                        resp.hovered() as u8 as f32,
                        0.15,
                    );
                    let lift = h * 4.0;
                    let rect = rect.translate(Vec2::new(0.0, -lift));
                    let p = ui.painter();
                    let base = if i == 0 {
                        theme.accent()
                    } else {
                        theme.panel()
                    };
                    p.rect_filled(
                        rect.translate(Vec2::new(0.0, 6.0 + lift)),
                        CornerRadius::same(18),
                        Color32::from_black_alpha(60),
                    );
                    p.rect_filled(
                        rect,
                        CornerRadius::same(18),
                        crate::theme::lerp(base, Color32::WHITE, h * 0.08),
                    );
                    let fg = if i == 0 { Color32::WHITE } else { theme.text() };
                    p.text(
                        rect.left_top() + Vec2::new(20.0, 20.0),
                        Align2::LEFT_TOP,
                        icon,
                        FontId::proportional(30.0),
                        fg,
                    );
                    p.text(
                        rect.left_top() + Vec2::new(20.0, 70.0),
                        Align2::LEFT_TOP,
                        title,
                        crate::theme::title_font(17.0),
                        fg,
                    );
                    let g = p.layout(
                        sub.to_string(),
                        FontId::proportional(12.5),
                        fg.gamma_multiply(0.8),
                        190.0,
                    );
                    p.galley(rect.left_top() + Vec2::new(20.0, 100.0), g, fg);
                    if resp.clicked() {
                        if i == 0 {
                            create = true;
                        } else {
                            join = true;
                        }
                    }
                }
            });
        });
        if create {
            self.modal = Modal::CreateRoom {
                name: "Covil da galera".into(),
                history: true,
            };
        }
        if join {
            self.modal = Modal::Join {
                name: String::new(),
                code: String::new(),
                error: String::new(),
            };
        }
    }

    pub fn ui_user_panel(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let profile = self.vault.as_ref().unwrap().profile.clone();
        let (muted, deaf) = self
            .conn
            .as_ref()
            .map(|c| (c.muted, c.deafened))
            .unwrap_or((false, false));
        let speaking = self
            .voice
            .as_ref()
            .is_some_and(|v| v.status.lock().self_speaking);
        let mut toggle_mute = false;
        let mut toggle_deaf = false;
        ui.horizontal(|ui| {
            let r = avatar(ui, &mut self.tex, theme, &profile, 34.0, speaking, true);
            if r.clicked() {
                self.settings_tab = SettingsTab::Profile;
                self.modal = Modal::Settings;
            }
            let w = (ui.available_width() - 3.0 * 38.0 - 3.0 * ui.spacing().item_spacing.x - 4.0)
                .max(40.0);
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.set_max_width(w);
                ui.add(
                    egui::Label::new(
                        RichText::new(&profile.display_name)
                            .strong()
                            .color(rgb(profile.name_color)),
                    )
                    .truncate(),
                );
                let st = if profile.status_text.is_empty() {
                    profile.presence.label().to_string()
                } else {
                    format!("{} {}", profile.status_emoji, profile.status_text)
                };
                ui.add(egui::Label::new(RichText::new(st).small().color(theme.muted())).truncate());
            });
            use crate::views_call::{round_btn, Btn};
            if round_btn(
                ui,
                theme,
                30.0,
                if muted { "🔇" } else { "🎤" },
                if muted {
                    "Ligar microfone"
                } else {
                    "Mutar microfone"
                },
                Btn {
                    danger: muted,
                    ..Default::default()
                },
            )
            .clicked()
            {
                toggle_mute = true;
            }
            if round_btn(
                ui,
                theme,
                30.0,
                "🎧",
                if deaf { "Voltar a ouvir" } else { "Ensurdecer" },
                Btn {
                    danger: deaf,
                    ..Default::default()
                },
            )
            .clicked()
            {
                toggle_deaf = true;
            }
            if round_btn(ui, theme, 30.0, "⚙", "Configurações", Btn::default()).clicked() {
                self.modal = Modal::Settings;
            }
        });
        if toggle_mute {
            self.set_mute(!muted, deaf && !muted);
        }
        if toggle_deaf {
            self.set_mute(!deaf, !deaf);
        }
    }

    pub fn ui_members(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(c) = self.conn.as_ref() else { return };
        let status = self.voice.as_ref().map(|v| v.status.clone());
        let mut open: Option<u32> = None;
        let mut open_music = false;
        ScrollArea::vertical().show(ui, |ui| {
            let voice: Vec<&MemberInfo> = c.members.values().filter(|m| m.in_voice).collect();
            let dj = c.music.current.is_some() && !c.music.paused;
            if !voice.is_empty() || dj {
                ui.label(
                    RichText::new(format!("NA VOZ — {}", voice.len() + dj as usize))
                        .small()
                        .strong()
                        .color(theme.muted()),
                );
                for m in voice {
                    let speaking = if m.id == c.my_id {
                        status.as_ref().is_some_and(|s| s.lock().self_speaking)
                    } else {
                        status.as_ref().is_some_and(|s| {
                            s.lock()
                                .speaking
                                .get(&m.id)
                                .is_some_and(|t| t.elapsed().as_millis() < 300)
                        })
                    };
                    ui.horizontal(|ui| {
                        if avatar(ui, &mut self.tex, theme, &m.profile, 26.0, speaking, false)
                            .clicked()
                        {
                            open = Some(m.id);
                        }
                        ui.label(&m.profile.display_name);
                        if m.deafened {
                            ui.label("🎧̸").on_hover_text("Ensurdecido");
                        } else if m.muted {
                            ui.label("🔇");
                        }
                    });
                }
                if dj {
                    let speaking = status.as_ref().is_some_and(|s| {
                        s.lock()
                            .speaking
                            .get(&BOT_ID)
                            .is_some_and(|t| t.elapsed().as_millis() < 300)
                    });
                    let bot = dj_profile();
                    let r = ui.horizontal(|ui| {
                        let a = avatar(ui, &mut self.tex, theme, &bot, 26.0, speaking, false);
                        ui.label(
                            RichText::new("DJ Covil 🎵").color(Color32::from_rgb(255, 196, 0)),
                        );
                        a
                    });
                    if r.inner.clicked() {
                        open_music = true;
                    }
                }
                ui.add_space(8.0);
            }
            let visible: Vec<&MemberInfo> = c
                .members
                .values()
                .filter(|m| m.profile.presence != Presence::Invisible || m.id == c.my_id)
                .collect();
            ui.label(
                RichText::new(format!("ONLINE — {}", visible.len()))
                    .small()
                    .strong()
                    .color(theme.muted()),
            );
            for m in visible {
                let r = ui
                    .horizontal(|ui| {
                        let a = avatar(ui, &mut self.tex, theme, &m.profile, 32.0, false, true);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&m.profile.display_name)
                                        .color(rgb(m.profile.name_color)),
                                );
                                if m.is_host {
                                    ui.label("👑");
                                }
                            });
                            if !m.profile.status_text.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        m.profile.status_emoji, m.profile.status_text
                                    ))
                                    .small()
                                    .color(theme.muted()),
                                );
                            }
                        });
                        a
                    })
                    .inner;
                if r.clicked() {
                    open = Some(m.id);
                }
            }
        });
        if let Some(id) = open {
            self.modal = Modal::Profile { id };
        }
        if open_music {
            self.modal = Modal::Music;
        }
    }

    pub fn ui_chat_header(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let mut share = false;
        let mut watch: Option<String> = None;
        egui::Frame::NONE.fill(theme.background()).inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let call_visible = self.call_visible();
            let c = self.conn.as_ref().unwrap();
            let fingerprint = c.fingerprint.clone();
            let hosted = match &c.source { Source::Hosted(k) => Some(k.clone()), _ => None };
            let other_live = c.members.values().find(|m| m.live.is_some() && m.id != c.my_id).map(|m| (m.profile.display_name.clone(), m.live.clone().unwrap().url));
            ui.horizontal(|ui| {
                ui.label(RichText::new("#").font(crate::theme::title_font(20.0)).color(theme.muted()));
                ui.label(RichText::new("bate-papo").font(crate::theme::title_font(16.0)));
                ui.label(RichText::new(format!("🔒 {fingerprint}")).small().color(theme.muted()))
                    .on_hover_text("Conexão cifrada (QUIC + TLS 1.3) com o certificado do anfitrião fixado pelo convite. Confira esse código com o anfitrião se quiser ter certeza absoluta.");
                // aviso de transmissão ao vivo quando a ligação não está aberta
                if !call_visible {
                    if let Some((name, url)) = &other_live {
                        ui.add_space(8.0);
                        crate::views_call::live_badge(ui, false);
                        if ui.link(format!("{name} está transmitindo — assistir")).clicked() {
                            watch = Some(url.clone());
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.selectable_label(self.sidebar_members, "👥").on_hover_text("Membros").clicked() {
                        self.sidebar_members = !self.sidebar_members;
                    }
                    if ui.button("❓").on_hover_text("Guia do Covil").clicked() {
                        self.modal = Modal::Guide { page: 0 };
                    }
                    if ui.button("😀").on_hover_text("Emojis do Covil").clicked() {
                        self.modal = Modal::Emojis { name: String::new(), error: String::new() };
                    }
                    if ui.button("🎵 DJ").clicked() {
                        self.modal = Modal::Music;
                    }
                    if !call_visible
                        && ui
                            .button("📺 Transmitir")
                            .on_hover_text("Mostrar sua tela na ligação")
                            .clicked()
                    {
                        share = true;
                    }
                    if let Some(k) = &hosted {
                        if ui.add(egui::Button::new(RichText::new("📨 Convidar").color(Color32::WHITE)).fill(theme.accent())).clicked() {
                            self.modal = Modal::Invite { key: k.clone() };
                        }
                    }
                });
            });
        });
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
        ui.painter()
            .rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(80));
        if share {
            self.start_share();
        }
        if let Some(u) = watch {
            self.watch_stream(&u);
        }
    }

    fn ui_chat(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let my_key = self.vault.as_ref().unwrap().public_key();
        let mut actions: Vec<Action> = Vec::new();
        let mut retry = false;

        let state_msg = match &self.conn.as_ref().unwrap().state {
            ConnState::Connected => None,
            ConnState::Connecting(s) => Some((s.clone(), false)),
            ConnState::Failed(s) => Some((s.clone(), true)),
        };
        if let Some((s, failed)) = state_msg {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                if failed {
                    ui.label(RichText::new("Desconectado").size(22.0).strong());
                    ui.label(RichText::new(s).color(theme.muted()));
                    ui.add_space(8.0);
                    if ui.button("🔄 Tentar de novo").clicked() {
                        retry = true;
                    }
                } else {
                    ui.spinner();
                    ui.label(s);
                }
            });
            if retry {
                let src = self.conn.as_ref().unwrap().source.clone();
                self.connect_source(src);
            }
            return;
        }

        // ----- compositor + digitação + transferências fixos no rodapé -----
        egui::TopBottomPanel::bottom("chat_bottom_bar")
            .frame(egui::Frame::NONE.fill(theme.background()))
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                let c = self.conn.as_ref().unwrap();
                let typing: Vec<String> = c
                    .typing
                    .keys()
                    .filter(|id| **id != c.my_id)
                    .filter_map(|id| c.members.get(id).map(|m| m.profile.display_name.clone()))
                    .collect();
                if !typing.is_empty() || !self.transfers.is_empty() {
                    egui::Frame::NONE
                        .inner_margin(Margin::symmetric(14, 2))
                        .show(ui, |ui| {
                            if !typing.is_empty() {
                                let t = match typing.len() {
                                    1 => format!("{} está digitando…", typing[0]),
                                    _ => format!("{} estão digitando…", typing.join(", ")),
                                };
                                ui.label(RichText::new(t).small().color(theme.muted()));
                            }
                            for t in self.transfers.values() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} {}",
                                            if t.upload { "⬆" } else { "⬇" },
                                            t.name
                                        ))
                                        .small(),
                                    );
                                    let f = if t.total > 0 {
                                        t.done as f32 / t.total as f32
                                    } else {
                                        0.0
                                    };
                                    ui.add(
                                        egui::ProgressBar::new(f)
                                            .desired_width(200.0)
                                            .show_percentage(),
                                    );
                                });
                            }
                        });
                }
                self.ui_composer(ui, theme);
            });

        // ----- mensagens -----
        let c = self.conn.as_ref().unwrap();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.add_space(8.0);
                egui::Frame::NONE
                    .inner_margin(Margin::symmetric(14, 0))
                    .show(ui, |ui| {
                        if c.messages.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "Este é o começo de #{}. Diga oi!",
                                    c.room_name
                                ))
                                .color(theme.muted()),
                            );
                        }
                        let start = c.messages.len().saturating_sub(250);
                        let mut prev: Option<&ChatMessage> = None;
                        for m in &c.messages[start..] {
                            let grouped = prev.is_some_and(|p| {
                                p.author_key == m.author_key
                                    && m.ts - p.ts < 300
                                    && m.reply_to.is_none()
                                    && p.kind == m.kind
                                    && !matches!(m.kind, MessageKind::Stream { .. })
                            });
                            if !grouped {
                                ui.add_space(if theme.compact_messages { 4.0 } else { 10.0 });
                            }
                            message_ui(
                                ui,
                                &mut self.tex,
                                theme,
                                c,
                                m,
                                grouped,
                                &my_key,
                                &self.downloaded,
                                &mut actions,
                            );
                            prev = Some(m);
                        }
                        ui.add_space(6.0);
                    });
            });

        self.apply_actions(actions, ui.ctx());
    }

    fn ui_composer(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        egui::Frame::NONE.inner_margin(Margin { left: 14, right: 14, top: 0, bottom: 12 }).show(ui, |ui| {
            if let Some(rid) = self.reply_to {
                let who = self.conn.as_ref().and_then(|c| c.messages.iter().find(|m| m.id == rid)).map(|m| m.author_name.clone()).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("↩ Respondendo a {who}")).small().color(theme.muted()));
                    if ui.small_button("✖").clicked() {
                        self.reply_to = None;
                    }
                });
            }
            if self.editing.is_some() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("✏ Editando mensagem").small().color(theme.muted()));
                    if ui.small_button("✖").clicked() {
                        self.editing = None;
                        self.composer.clear();
                    }
                });
            }
            egui::Frame::NONE
                .fill(theme.panel())
                .corner_radius(CornerRadius::same(theme.corner_radius))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("📎").on_hover_text("Enviar arquivos (sem limite de tamanho)").clicked() {
                            self.pick_files_async();
                        }
                        let id = egui::Id::new("composer");
                        let focused = ui.memory(|m| m.has_focus(id));
                        let enter = focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
                        let room = self.conn.as_ref().map(|c| c.room_name.clone()).unwrap_or_default();
                        let before = self.composer.len();
                        let r = ui.add(
                            egui::TextEdit::multiline(&mut self.composer)
                                .id(id)
                                .desired_rows(1)
                                .desired_width((ui.available_width() - 114.0).max(80.0))
                                .hint_text(format!("Conversar em #{room}"))
                                .frame(false),
                        );
                        if self.composer.len() != before && self.last_typing.elapsed().as_secs() >= 3 {
                            self.last_typing = std::time::Instant::now();
                            self.send(ClientMsg::Typing);
                        }
                        let pid = ui.make_persistent_id("emoji_popup");
                        let er = ui.button("😀");
                        if er.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(pid));
                        }
                        let has_text = !self.composer.trim().is_empty();
                        let send_btn = if has_text {
                            egui::Button::new(RichText::new("Enviar").color(Color32::WHITE))
                                .fill(theme.accent())
                        } else {
                            egui::Button::new(RichText::new("Enviar").color(theme.muted()))
                        };
                        let send_clicked = ui.add_enabled(has_text, send_btn).clicked();
                        if enter || send_clicked {
                            self.send_composer();
                            r.request_focus();
                        }
                        let mut insert: Option<String> = None;
                        if ui.memory(|m| m.is_popup_open(pid)) {
                            let emojis: Vec<CustomEmoji> = self.conn.as_ref().map(|c| c.emojis.values().cloned().collect()).unwrap_or_default();
                            egui::popup_above_or_below_widget(ui, pid, &er, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                                ui.set_width(300.0);
                                if !emojis.is_empty() {
                                    ui.label(RichText::new("Deste covil").small().strong());
                                    ui.horizontal_wrapped(|ui| {
                                        for e in &emojis {
                                            if let Some(t) = self.tex.get(&e.png) {
                                                if ui.add(egui::ImageButton::new(egui::Image::new(&t).fit_to_exact_size(Vec2::splat(24.0)))).on_hover_text(format!(":{}:", e.name)).clicked() {
                                                    insert = Some(format!(":{}:", e.name));
                                                }
                                            }
                                        }
                                    });
                                    ui.separator();
                                }
                                ui.horizontal_wrapped(|ui| {
                                    for e in EMOJI_PICK {
                                        if ui.button(RichText::new(e).size(18.0)).clicked() {
                                            insert = Some(e.to_string());
                                        }
                                    }
                                });
                            });
                        }
                        if let Some(s) = insert {
                            self.composer.push_str(&s);
                        }
                    });
                });
        });
    }

    fn apply_actions(&mut self, actions: Vec<Action>, ctx: &egui::Context) {
        for a in actions {
            match a {
                Action::React(id, e, on) => self.send(ClientMsg::React { id, emoji: e, on }),
                Action::Reply(id) => {
                    self.reply_to = Some(id);
                    self.editing = None;
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new("composer")));
                }
                Action::Edit(id, text) => {
                    self.editing = Some((id, text.clone()));
                    self.reply_to = None;
                    self.composer = text;
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new("composer")));
                }
                Action::Delete(id) => self.send(ClientMsg::Delete { id }),
                Action::Download(att) => self.download(&att),
                Action::Profile(key) => {
                    if let Some(m) = self.conn.as_ref().and_then(|c| c.member_by_key(&key)) {
                        self.modal = Modal::Profile { id: m.id };
                    } else {
                        self.toast("Essa pessoa não está online agora.");
                    }
                }
                Action::Url(u) => open_url(&u),
                Action::Watch(u) => self.watch_stream(&u),
                Action::OpenPath(p) => open_folder(&p),
                Action::Copy(t) => {
                    ctx.copy_text(t);
                    self.toast("Copiado!");
                }
            }
        }
    }

    // =============================== JANELAS ===============================

    fn ui_modals(&mut self, ctx: &egui::Context, theme: &Theme) {
        let mut close = false;
        let mut modal = std::mem::replace(&mut self.modal, Modal::None);
        let mut open = true;
        match &mut modal {
            Modal::None => {}
            Modal::CreateRoom { name, history } => {
                window(ctx, "Criar Covil", &mut open, 420.0).show(ctx, |ui| {
                    ui.label("Nome do Covil");
                    ui.text_edit_singleline(name);
                    ui.checkbox(history, "Guardar histórico do chat (cifrado na sua conta)");
                    ui.label(
                        RichText::new("Seu PC vira o anfitrião: o Covil fica online enquanto o app estiver aberto. A rede integrada conecta amigos de qualquer casa sozinha: não precisa abrir porta nem instalar VPN.")
                            .small()
                            .color(theme.muted()),
                    );
                    if ui.button("Criar").clicked() {
                        match self.create_room(name.clone(), *history) {
                            Ok(()) => close = true,
                            Err(e) => self.toast(e),
                        }
                    }
                });
            }
            Modal::Join { name, code, error } => {
                window(ctx, "Entrar com convite", &mut open, 460.0).show(ctx, |ui| {
                    ui.label("Cole o convite que seu amigo mandou (começa com covil2-)");
                    ui.add(
                        egui::TextEdit::multiline(code)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    ui.label("Apelido para este Covil (opcional)");
                    ui.text_edit_singleline(name);
                    if let Ok(inv) = crate::invite::Invite::decode(code) {
                        ui.label(
                            RichText::new(format!(
                                "✔ Convite para \"{}\" — código de segurança {}",
                                inv.room_name,
                                inv.fingerprint()
                            ))
                            .small()
                            .color(Color32::from_rgb(35, 165, 90)),
                        );
                    }
                    if ui.button("Entrar").clicked() {
                        match self.join_invite(name.clone(), code.clone()) {
                            Ok(()) => close = true,
                            Err(e) => *error = e,
                        }
                    }
                    if !error.is_empty() {
                        ui.colored_label(Color32::from_rgb(242, 63, 67), error.as_str());
                    }
                });
            }
            Modal::Invite { key } => {
                let key = key.clone();
                let info = self.host_invite(&key);
                let mut revoke = false;
                window(ctx, "Convidar amigos", &mut open, 520.0).show(ctx, |ui| match &info {
                    None => {
                        ui.label("Este Covil está fechado. Abra-o primeiro (botão direito → Abrir Covil).");
                    }
                    Some((inv, online)) => {
                        let code = inv.encode();
                        ui.label("Mande este convite para os amigos (WhatsApp, etc.). Ele já leva a identidade criptográfica do seu Covil.");
                        ui.add(egui::TextEdit::multiline(&mut code.as_str()).desired_rows(3).desired_width(f32::INFINITY));
                        if ui.button("📋 Copiar convite").clicked() {
                            ui.ctx().copy_text(code.clone());
                            self.toasts.push(Toast { text: "Convite copiado!".into(), at: std::time::Instant::now() });
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("Código de segurança: {}", inv.fingerprint())).strong());
                        ui.label(RichText::new("O amigo vê o mesmo código ao entrar. Se bater, ninguém está no meio.").small().color(theme.muted()));
                        ui.separator();
                        if *online {
                            ui.label(RichText::new("• Alcançável pela internet: amigos de qualquer casa conseguem entrar.").color(Color32::from_rgb(35, 165, 90)));
                        } else {
                            ui.label(RichText::new("• Ainda procurando a internet… por enquanto só quem está na sua rede local entra. Espere alguns segundos e copie de novo.").color(Color32::from_rgb(240, 178, 50)));
                        }
                        ui.label(
                            RichText::new("A rede integrada tenta ligar vocês direto. Se o roteador de alguém não deixar, a conexão passa por um servidor de retransmissão que só repassa dados cifrados.")
                                .small()
                                .color(theme.muted()),
                        );
                        ui.separator();
                        if ui.button("🔁 Revogar e gerar novo convite").clicked() {
                            revoke = true;
                        }
                    }
                });
                if revoke {
                    let nk = self.revoke_invite(&key);
                    modal = Modal::Invite { key: nk };
                }
            }
            Modal::ConfirmDeleteRoom { key } => {
                let key = key.clone();
                window(ctx, "Excluir Covil?", &mut open, 360.0).show(ctx, |ui| {
                    ui.label("O histórico, os emojis e o convite deste Covil serão apagados para sempre.");
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new("Excluir").color(Color32::from_rgb(242, 63, 67))).clicked() {
                            self.delete_room(&key);
                            close = true;
                        }
                        if ui.button("Cancelar").clicked() {
                            close = true;
                        }
                    });
                });
            }
            Modal::Profile { id } => {
                let id = *id;
                let member = self.conn.as_ref().and_then(|c| c.members.get(&id).cloned());
                let am_host = self.conn.as_ref().is_some_and(|c| c.am_host());
                let my_id = self.conn.as_ref().map(|c| c.my_id).unwrap_or(0);
                match member {
                    None => close = true,
                    Some(m) => {
                        let mut kick = false;
                        window(ctx, "Perfil", &mut open, 320.0).show(ctx, |ui| {
                            profile_card(ui, &mut self.tex, theme, &m.profile, Some(&m.key), 300.0);
                            if m.id != my_id {
                                ui.separator();
                                let vault = self.vault.as_mut().unwrap();
                                let mut vol = vault.user_volume(&m.key);
                                if ui
                                    .add(
                                        egui::Slider::new(&mut vol, 0.0..=2.0)
                                            .text("Volume")
                                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                                    )
                                    .changed()
                                {
                                    vault.set_user_volume(m.key, vol);
                                    self.dirty = true;
                                    if let Some(v) = &self.voice {
                                        v.send(crate::voice::AudioCmd::UserVolume(m.id, vol));
                                    }
                                }
                                if am_host
                                    && ui
                                        .button(
                                            RichText::new("🚫 Expulsar e banir")
                                                .color(Color32::from_rgb(242, 63, 67)),
                                        )
                                        .clicked()
                                {
                                    kick = true;
                                }
                            }
                        });
                        if kick {
                            self.send(ClientMsg::Kick { id: m.id });
                            close = true;
                        }
                    }
                }
            }
            Modal::Emojis { name, error } => {
                let emojis: Vec<CustomEmoji> = self
                    .conn
                    .as_ref()
                    .map(|c| c.emojis.values().cloned().collect())
                    .unwrap_or_default();
                let my_key = self.vault.as_ref().unwrap().public_key();
                let am_host = self.conn.as_ref().is_some_and(|c| c.am_host());
                let mut remove: Option<String> = None;
                let mut add: Option<(String, Vec<u8>)> = None;
                window(ctx, "Emojis personalizados", &mut open, 440.0).show(ctx, |ui| {
                    ui.label(
                        RichText::new(
                            "Grátis e ilimitados (até 250 por Covil). Use :nome: no chat.",
                        )
                        .small()
                        .color(theme.muted()),
                    );
                    ui.horizontal(|ui| {
                        ui.label("Nome:");
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text("gg_ez")
                                .desired_width(140.0),
                        );
                        if ui.button("Escolher imagem e adicionar").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter("Imagem", &["png", "jpg", "jpeg", "gif", "webp"])
                                .pick_file()
                            {
                                match image_to_png(&p, 128, 128, false) {
                                    Ok(png) => {
                                        let n = if name.trim().is_empty() {
                                            p.file_stem()
                                                .map(|s| s.to_string_lossy().to_lowercase())
                                                .unwrap_or_default()
                                        } else {
                                            name.trim().to_lowercase()
                                        };
                                        add = Some((n, png));
                                        name.clear();
                                        error.clear();
                                    }
                                    Err(e) => *error = e,
                                }
                            }
                        }
                    });
                    if !error.is_empty() {
                        ui.colored_label(Color32::from_rgb(242, 63, 67), error.as_str());
                    }
                    ui.separator();
                    ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for e in &emojis {
                            ui.horizontal(|ui| {
                                if let Some(t) = self.tex.get(&e.png) {
                                    ui.add(
                                        egui::Image::new(&t).fit_to_exact_size(Vec2::splat(28.0)),
                                    );
                                }
                                ui.label(format!(":{}:", e.name));
                                if (e.added_by == my_key || am_host)
                                    && ui.small_button("🗑").clicked()
                                {
                                    remove = Some(e.name.clone());
                                }
                            });
                        }
                    });
                });
                if let Some((n, png)) = add {
                    self.send(ClientMsg::AddEmoji { name: n, png });
                }
                if let Some(n) = remove {
                    self.send(ClientMsg::RemoveEmoji { name: n });
                }
            }
            Modal::Music => {
                egui::Window::new("🎵 DJ Covil")
                    .open(&mut open)
                    .collapsible(false)
                    .resizable(false)
                    .fixed_size([520.0, 560.0])
                    .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| self.ui_music(ui, theme));
            }
            Modal::Guide { page } => {
                let mut p = *page;
                if self.ui_guide(ctx, theme, &mut p, &mut open) {
                    close = true;
                }
                *page = p;
                if close || !open {
                    if let Some(v) = self.vault.as_mut() {
                        if !v.seen_guide {
                            v.seen_guide = true;
                            self.dirty = true;
                        }
                    }
                }
            }
            Modal::SharePicker => {
                self.ui_share_picker(ctx, theme, &mut open);
                if !open {
                    self.cancel_share();
                }
            }
            Modal::Settings => {
                egui::Window::new("Configurações")
                    .open(&mut open)
                    .collapsible(false)
                    .resizable(false)
                    .fixed_size([760.0, 560.0])
                    .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| self.ui_settings(ui, theme));
            }
        }
        if !open || close {
            modal = Modal::None;
            self.profile_draft = None;
        }
        if matches!(self.modal, Modal::None) {
            self.modal = modal;
        }
    }

    // =============================== CONFIGURAÇÕES ===============================

    fn ui_settings(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(150.0);
                for (tab, label) in [
                    (SettingsTab::Profile, "👤 Perfil"),
                    (SettingsTab::Appearance, "🎨 Aparência"),
                    (SettingsTab::Voice, "🎤 Voz e áudio"),
                    (SettingsTab::Soundboard, "🔊 Soundboard"),
                    (SettingsTab::Stream, "📺 Transmissão"),
                    (SettingsTab::Music, "🎵 Música"),
                    (SettingsTab::Account, "🔐 Conta e privacidade"),
                ] {
                    if ui
                        .selectable_label(self.settings_tab == tab, label)
                        .clicked()
                    {
                        self.settings_tab = tab;
                        if tab == SettingsTab::Voice {
                            self.devices = crate::voice::list_devices();
                        }
                    }
                }
            });
            ui.separator();
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(480.0);
                        ui.set_max_width(560.0);
                        match self.settings_tab {
                            SettingsTab::Profile => self.settings_profile(ui, theme),
                            SettingsTab::Appearance => self.settings_appearance(ui),
                            SettingsTab::Voice => self.settings_voice(ui, theme),
                            SettingsTab::Soundboard => self.settings_soundboard(ui, theme),
                            SettingsTab::Stream => self.settings_stream(ui, theme),
                            SettingsTab::Music => self.settings_music(ui, theme),
                            SettingsTab::Account => self.settings_account(ui, theme),
                        }
                    })
                });
        });
    }

    fn settings_profile(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        if self.profile_draft.is_none() {
            self.profile_draft = Some(self.vault.as_ref().unwrap().profile.clone());
        }
        let mut draft = self.profile_draft.take().unwrap();
        let mut save = false;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(250.0);
                ui.label("Nome de exibição");
                ui.add(egui::TextEdit::singleline(&mut draft.display_name).char_limit(32));
                ui.label("Pronomes");
                ui.add(egui::TextEdit::singleline(&mut draft.pronouns).char_limit(40));
                ui.label("Status personalizado");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.status_emoji)
                            .desired_width(32.0)
                            .char_limit(4),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.status_text)
                            .char_limit(128)
                            .hint_text("Jogando…"),
                    );
                });
                egui::ComboBox::from_label("Presença")
                    .selected_text(draft.presence.label())
                    .show_ui(ui, |ui| {
                        for p in Presence::ALL {
                            ui.selectable_value(&mut draft.presence, p, p.label());
                        }
                    });
                ui.label("Sobre mim");
                ui.add(
                    egui::TextEdit::multiline(&mut draft.bio)
                        .desired_rows(4)
                        .char_limit(1000),
                );
                ui.horizontal(|ui| {
                    ui.label("Cor do nome");
                    ui.color_edit_button_srgb(&mut draft.name_color);
                });
                ui.horizontal(|ui| {
                    ui.label("Banner (degradê)");
                    ui.color_edit_button_srgb(&mut draft.banner_top);
                    ui.color_edit_button_srgb(&mut draft.banner_bottom);
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut draft.avatar_ring_on, "Moldura no avatar");
                    ui.color_edit_button_srgb(&mut draft.avatar_ring);
                });
                ui.horizontal(|ui| {
                    if ui.button("🖼 Avatar…").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Imagem", &["png", "jpg", "jpeg", "gif", "webp"])
                            .pick_file()
                        {
                            match image_to_png(&p, 256, 256, true) {
                                Ok(b) => draft.avatar_png = Some(b),
                                Err(e) => self.toast(e),
                            }
                        }
                    }
                    if draft.avatar_png.is_some() && ui.small_button("remover").clicked() {
                        draft.avatar_png = None;
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("🌄 Imagem de banner…").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Imagem", &["png", "jpg", "jpeg", "gif", "webp"])
                            .pick_file()
                        {
                            match image_to_png(&p, 900, 300, true) {
                                Ok(b) => draft.banner_png = Some(b),
                                Err(e) => self.toast(e),
                            }
                        }
                    }
                    if draft.banner_png.is_some() && ui.small_button("remover").clicked() {
                        draft.banner_png = None;
                    }
                });
                ui.add_space(8.0);
                let changed = Some(&draft) != self.vault.as_ref().map(|v| &v.profile);
                if ui
                    .add_enabled(changed, egui::Button::new("💾 Salvar perfil"))
                    .clicked()
                {
                    save = true;
                }
            });
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("PRÉVIA")
                        .small()
                        .strong()
                        .color(theme.muted()),
                );
                egui::Frame::NONE
                    .fill(theme.sidebar())
                    .corner_radius(CornerRadius::same(theme.corner_radius))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(260.0);
                        let key = self.vault.as_ref().unwrap().public_key();
                        profile_card(ui, &mut self.tex, theme, &draft, Some(&key), 260.0);
                    });
            });
        });
        if save {
            self.update_profile(draft.clone());
            self.toast("Perfil salvo!");
        }
        self.profile_draft = Some(draft);
    }

    fn settings_appearance(&mut self, ui: &mut egui::Ui) {
        let v = self.vault.as_mut().unwrap();
        let before = v.theme.clone();
        ui.label(RichText::new("Temas prontos").strong());
        ui.horizontal_wrapped(|ui| {
            for p in Theme::presets() {
                let r = ui.add(
                    egui::Button::new(RichText::new(&p.preset).color(rgb(p.text)))
                        .fill(rgb(p.background))
                        .stroke(Stroke::new(2.0_f32, rgb(p.accent))),
                );
                if r.clicked() {
                    let keep = (
                        v.theme.ui_scale,
                        v.theme.compact_messages,
                        v.theme.show_avatars,
                        v.theme.time_24h,
                        v.theme.corner_radius,
                    );
                    v.theme = p;
                    (
                        v.theme.ui_scale,
                        v.theme.compact_messages,
                        v.theme.show_avatars,
                        v.theme.time_24h,
                        v.theme.corner_radius,
                    ) = keep;
                }
            }
        });
        ui.separator();
        ui.label(RichText::new("Cores").strong());
        egui::Grid::new("cores").num_columns(2).show(ui, |ui| {
            for (label, c) in [
                ("Destaque", &mut v.theme.accent),
                ("Fundo do chat", &mut v.theme.background),
                ("Painéis", &mut v.theme.panel),
                ("Barras laterais", &mut v.theme.sidebar),
                ("Texto", &mut v.theme.text),
            ] {
                ui.label(label);
                ui.color_edit_button_srgb(c);
                ui.end_row();
            }
        });
        ui.checkbox(&mut v.theme.dark, "Base escura");
        ui.separator();
        ui.add(egui::Slider::new(&mut v.theme.ui_scale, 0.7..=1.6).text("Tamanho da interface"));
        ui.add(egui::Slider::new(&mut v.theme.corner_radius, 0..=18).text("Arredondamento"));
        ui.checkbox(&mut v.theme.compact_messages, "Mensagens compactas");
        ui.checkbox(&mut v.theme.show_avatars, "Mostrar avatares no chat");
        ui.checkbox(&mut v.theme.time_24h, "Relógio de 24 horas");
        if v.theme != before {
            v.theme.preset = if Theme::presets().iter().any(|p| *p == v.theme) {
                v.theme.preset.clone()
            } else {
                "Personalizado".into()
            };
            self.dirty = true;
        }
    }

    fn settings_voice(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let level = self
            .voice
            .as_ref()
            .map(|v| v.status.lock().input_level)
            .unwrap_or(0.0);
        let running = self.voice.as_ref().is_some_and(|v| v.status.lock().running);
        let (ins, outs) = self.devices.clone();
        let v = self.vault.as_mut().unwrap();
        let before = v.audio.clone();
        let a = &mut v.audio;
        egui::ComboBox::from_label("Microfone")
            .width(300.0)
            .selected_text(
                a.input_device
                    .clone()
                    .unwrap_or_else(|| "Padrão do sistema".into()),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut a.input_device, None, "Padrão do sistema");
                for d in &ins {
                    ui.selectable_value(&mut a.input_device, Some(d.clone()), d);
                }
            });
        egui::ComboBox::from_label("Saída")
            .width(300.0)
            .selected_text(
                a.output_device
                    .clone()
                    .unwrap_or_else(|| "Padrão do sistema".into()),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut a.output_device, None, "Padrão do sistema");
                for d in &outs {
                    ui.selectable_value(&mut a.output_device, Some(d.clone()), d);
                }
            });
        ui.add(egui::Slider::new(&mut a.input_gain, 0.0..=3.0).text("Ganho do microfone"));
        ui.add(egui::Slider::new(&mut a.output_volume, 0.0..=2.0).text("Volume geral"));
        ui.separator();
        ui.horizontal(|ui| {
            ui.radio_value(&mut a.push_to_talk, false, "Detecção de voz");
            ui.radio_value(&mut a.push_to_talk, true, "Aperte para falar");
        });
        if a.push_to_talk {
            let keys: [(u32, &str); 12] = [
                (0x56, "V"),
                (0x42, "B"),
                (0x43, "C"),
                (0x54, "T"),
                (0x46, "F"),
                (0x14, "Caps Lock"),
                (0xC0, "` (crase)"),
                (0xA4, "Alt esquerdo"),
                (0xA2, "Ctrl esquerdo"),
                (0x05, "Botão lateral 1 do mouse"),
                (0x06, "Botão lateral 2 do mouse"),
                (0x04, "Botão do meio do mouse"),
            ];
            let cur = keys
                .iter()
                .find(|(k, _)| *k == a.ptt_key)
                .map(|(_, n)| *n)
                .unwrap_or("?");
            egui::ComboBox::from_label("Tecla")
                .selected_text(cur)
                .show_ui(ui, |ui| {
                    for (k, n) in keys {
                        ui.selectable_value(&mut a.ptt_key, k, n);
                    }
                });
            ui.label(
                RichText::new(if cfg!(windows) {
                    "Funciona mesmo com o jogo em tela cheia."
                } else {
                    "Fora do Windows, a tecla V só funciona com a janela do Covil em foco."
                })
                .small()
                .color(theme.muted()),
            );
        } else {
            ui.checkbox(&mut a.noise_gate, "Cortar ruído de fundo (portão de ruído)");
            ui.add(
                egui::Slider::new(&mut a.vad_threshold, 0.001..=0.1)
                    .logarithmic(true)
                    .text("Sensibilidade"),
            );
            let frac = (level / a.vad_threshold.max(0.0001) * 0.5).clamp(0.0, 1.0);
            ui.add(egui::ProgressBar::new(frac).desired_width(300.0).text(
                if level > a.vad_threshold {
                    "falando"
                } else {
                    "silêncio"
                },
            ));
            if !running {
                ui.label(
                    RichText::new("(o medidor funciona quando você está na sala de voz)")
                        .small()
                        .color(theme.muted()),
                );
            }
        }
        ui.separator();
        ui.add(egui::Slider::new(&mut a.bitrate_kbps, 32..=256).text("Qualidade da voz (kbps)"));
        ui.label(RichText::new("Discord grátis: 64 kbps; Nitro: até 384 só em servidores turbinados. Aqui é livre — 96 já é ótimo.").small().color(theme.muted()));
        if v.audio != before {
            self.dirty = true;
            self.push_audio_settings();
        }
    }

    fn settings_soundboard(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        ui.label(
            RichText::new(
                "Soundboard grátis e sem limite de sons. Os sons tocam para todo mundo na voz.",
            )
            .small()
            .color(theme.muted()),
        );
        let mut add: Option<SoundClip> = None;
        if ui
            .button("➕ Adicionar som (.wav ou .opus, até 15 s)")
            .clicked()
        {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("Áudio", &["wav", "opus", "ogg"])
                .pick_file()
            {
                match crate::voice::load_clip(&p) {
                    Ok(samples) => {
                        add = Some(SoundClip {
                            name: p
                                .file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_else(|| "som".into()),
                            emoji: "🔊".into(),
                            samples,
                        })
                    }
                    Err(e) => self.toast(format!("{e:#}")),
                }
            }
        }
        let v = self.vault.as_mut().unwrap();
        if let Some(c) = add {
            v.soundboard.push(c);
            self.dirty = true;
        }
        ui.add(
            egui::Slider::new(&mut v.audio.soundboard_volume, 0.0..=1.5)
                .text("Volume do soundboard"),
        );
        let mut remove: Option<usize> = None;
        let mut play: Option<Vec<f32>> = None;
        for (i, c) in v.soundboard.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut c.emoji)
                            .desired_width(30.0)
                            .char_limit(4),
                    )
                    .changed()
                {
                    self.dirty = true;
                }
                if ui
                    .add(egui::TextEdit::singleline(&mut c.name).desired_width(180.0))
                    .changed()
                {
                    self.dirty = true;
                }
                ui.label(
                    RichText::new(format!("{:.1}s", c.samples.len() as f32 / 48000.0)).small(),
                );
                if ui.button("▶").on_hover_text("Tocar na voz").clicked() {
                    play = Some(c.samples.clone());
                }
                if ui.button("🗑").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            v.soundboard.remove(i);
            self.dirty = true;
        }
        if let (Some(p), Some(voice)) = (play, &self.voice) {
            voice.send(crate::voice::AudioCmd::PlayClip(p));
            if !self.conn.as_ref().is_some_and(|c| c.in_voice) {
                self.toast("Entre na sala de voz para os amigos ouvirem.");
            }
        }
    }

    fn settings_stream(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        use crate::piik::{Mode, Piik, PIIK_VERSION};
        use crate::webwin::Kind;
        ui.label(RichText::new("Transmissão de tela").font(crate::theme::title_font(17.0)));
        ui.label(
            RichText::new("Igual no Discord: clique em 📺 na ligação, escolha a janela do jogo e pronto, sua tela aparece para a galera dentro do Covil. Por baixo, quem faz o trabalho pesado é o Piik (open source, P2P, sem limite de qualidade), mas a tela dele fica escondida.")
                .small()
                .color(theme.muted()),
        );
        ui.add_space(6.0);
        let custom = self.vault.as_ref().unwrap().piik_path.clone();
        let exe = self.piik.exe(&custom);
        let inst = self.piik.install.lock().clone();
        match &exe {
            Some(_) => {
                ui.label(
                    RichText::new(format!("✔ Piik {PIIK_VERSION} pronto"))
                        .small()
                        .color(Color32::from_rgb(35, 165, 90)),
                );
            }
            None => {
                ui.label("Para transmitir, instale o Piik uma vez (só quem transmite precisa; quem assiste não instala nada).");
            }
        }
        ui.horizontal(|ui| {
            if Piik::can_auto_install() {
                let label = if exe.is_some() {
                    format!("🔄 Reinstalar Piik {PIIK_VERSION}")
                } else {
                    format!("⬇ Instalar Piik {PIIK_VERSION} (verificado por SHA-256)")
                };
                if ui
                    .add_enabled(!inst.busy, egui::Button::new(label))
                    .clicked()
                {
                    self.piik.start_install(self.repaint.clone());
                }
            }
            if ui
                .small_button("📁 Escolher piik-app manualmente")
                .clicked()
            {
                if let Some(p) = rfd::FileDialog::new().pick_file() {
                    self.vault.as_mut().unwrap().piik_path = Some(p.to_string_lossy().to_string());
                    self.dirty = true;
                }
            }
        });
        if inst.busy {
            ui.add(
                egui::ProgressBar::new(inst.progress)
                    .desired_width(300.0)
                    .text(&inst.message),
            );
        } else if !inst.message.is_empty() {
            ui.label(RichText::new(&inst.message).small());
        }
        ui.separator();

        let running = self.piik.is_running();
        ui.add_enabled_ui(!running, |ui| {
            ui.radio_value(
                &mut self.piik_mode,
                Mode::PublicLink,
                "🌐 Amigos em qualquer lugar (recomendado)",
            );
            ui.radio_value(
                &mut self.piik_mode,
                Mode::Local,
                "🏠 Só quem está na mesma casa (abre no navegador deles)",
            );
            if self.piik_mode == Mode::Local {
                let addrs = crate::netutil::local_addrs();
                egui::ComboBox::from_label("Endereço da rede")
                    .selected_text(self.piik_lan.clone().unwrap_or_else(|| "Automático".into()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.piik_lan, None, "Automático");
                        for (label, ip) in addrs {
                            ui.selectable_value(
                                &mut self.piik_lan,
                                Some(ip.to_string()),
                                format!("{label} — {ip}"),
                            );
                        }
                    });
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let live = self.stage_host.as_ref().is_some_and(|h| h.status.sharing);
            if !running {
                if ui
                    .add_enabled(
                        exe.is_some(),
                        egui::Button::new(
                            RichText::new("📺  Transmitir agora")
                                .font(crate::theme::bold_font(14.0))
                                .color(Color32::WHITE),
                        )
                        .fill(theme.accent()),
                    )
                    .clicked()
                {
                    self.start_share();
                }
            } else {
                if ui
                    .button(
                        RichText::new("⏹ Parar transmissão").color(Color32::from_rgb(242, 63, 67)),
                    )
                    .clicked()
                {
                    self.stop_stream();
                }
                if !live && ui.button("Escolher a tela").clicked() {
                    self.start_share();
                }
                let host_url = self.piik.output.lock().host_url.clone();
                if let Some(u) = host_url {
                    if self.stage_host.is_none()
                        && !self.web.is_open(Kind::Host)
                        && ui.button("🪟 Reabrir janela do Piik").clicked()
                    {
                        let _ = self.web.open(Kind::Host, &u, self.repaint.clone());
                    }
                }
            }
        });
        if running {
            ui.add_space(4.0);
            match &self.piik_last_posted {
                Some(_) => ui.label(
                    RichText::new("🔴 Você está ao vivo na ligação.")
                        .color(Color32::from_rgb(35, 165, 90)),
                ),
                None => ui.label(
                    RichText::new("Preparando… escolha a tela no seletor do Covil.")
                        .small()
                        .color(theme.muted()),
                ),
            };
            ui.add(
                egui::TextEdit::singleline(&mut self.piik_post_title)
                    .hint_text("Título da transmissão (ex.: Elden Ring co-op)")
                    .desired_width(f32::INFINITY),
            );
            ui.collapsing("Postar um link do Piik manualmente", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.piik_post_link)
                        .hint_text("Link do convite da sala do Piik")
                        .desired_width(f32::INFINITY),
                );
                let connected = self
                    .conn
                    .as_ref()
                    .is_some_and(|c| c.state == ConnState::Connected);
                if ui
                    .add_enabled(
                        connected && !self.piik_post_link.trim().is_empty(),
                        egui::Button::new("📣 Postar no chat"),
                    )
                    .clicked()
                {
                    let url = self.piik_post_link.trim().to_string();
                    self.post_stream(url);
                }
            });
        }
        let lines: Vec<String> = self
            .piik
            .output
            .lock()
            .lines
            .iter()
            .rev()
            .take(8)
            .rev()
            .cloned()
            .collect();
        if !lines.is_empty() {
            ui.collapsing("Detalhes técnicos", |ui| {
                for l in lines {
                    ui.label(RichText::new(l).small().monospace());
                }
            });
        }
    }

    fn settings_account(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let v = self.vault.as_ref().unwrap();
        ui.label(RichText::new(format!("Conta local: {}", v.username)).strong());
        ui.label(format!("ID público: {}", short_key(&v.public_key())));
        ui.label(
            RichText::new(format!("Arquivo: {}", self.account_path.display()))
                .small()
                .color(theme.muted()),
        );
        ui.label(
            RichText::new(if self.password.is_some() {
                "🔒 Conta cifrada com senha (Argon2id + XChaCha20-Poly1305)."
            } else {
                "⚠ Conta SEM senha: qualquer um com acesso ao seu PC pode ler o arquivo."
            })
            .color(if self.password.is_some() {
                Color32::from_rgb(35, 165, 90)
            } else {
                Color32::from_rgb(240, 178, 50)
            }),
        );
        ui.separator();
        ui.label(RichText::new("Trocar / definir senha").strong());
        ui.add(
            egui::TextEdit::singleline(&mut self.new_password.0)
                .password(true)
                .hint_text("Nova senha (vazio = remover)"),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.new_password.1)
                .password(true)
                .hint_text("Confirmar"),
        );
        if ui.button("Aplicar senha").clicked() {
            if self.new_password.0 != self.new_password.1 {
                self.toast("As senhas não conferem.");
            } else {
                self.password = if self.new_password.0.is_empty() {
                    None
                } else {
                    Some(self.new_password.0.clone())
                };
                self.new_password = (String::new(), String::new());
                self.save_now(true);
                self.toast("Senha atualizada.");
            }
        }
        ui.separator();
        ui.label(RichText::new("Privacidade").strong());
        ui.label(
            RichText::new(
                "• Não existe servidor do Covil: sua conta, perfil e histórico ficam só no seu PC.\n\
                 • Conexões entre amigos são cifradas (QUIC/TLS 1.3) com certificado fixado no convite.\n\
                 • Cada pessoa tem uma chave Ed25519: ninguém consegue se passar por você.\n\
                 • O anfitrião de um Covil vê o seu IP (como em qualquer conexão P2P). Use VPN mesh se preferir.\n\
                 • Arquivos enviados ficam no PC do anfitrião só enquanto o Covil estiver aberto.",
            )
            .small(),
        );
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("💾 Fazer backup da conta…").clicked() {
                if let Some(dest) = rfd::FileDialog::new()
                    .set_file_name("minha-conta.covil")
                    .save_file()
                {
                    self.save_now(true);
                    match std::fs::copy(&self.account_path, dest) {
                        Ok(_) => self.toast("Backup salvo. Guarde a senha junto!"),
                        Err(e) => self.toast(format!("Falha no backup: {e}")),
                    }
                }
            }
            if ui.button("📥 Importar conta…").clicked() {
                if let Some(src) = rfd::FileDialog::new()
                    .add_filter("Conta do Covil", &["covil"])
                    .pick_file()
                {
                    let name = src
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "importada.covil".into());
                    let dest = account::accounts_dir().join(name);
                    if dest.exists() {
                        self.toast("Já existe uma conta com esse nome de arquivo.");
                    } else {
                        let _ = std::fs::create_dir_all(account::accounts_dir());
                        match std::fs::copy(src, dest) {
                            Ok(_) => self.toast("Conta importada: ela aparece na tela de login."),
                            Err(e) => self.toast(format!("Falha: {e}")),
                        }
                    }
                }
            }
            if ui.button("🚪 Sair da conta").clicked() {
                self.logout();
            }
        });
    }
}

fn window<'a>(
    _ctx: &egui::Context,
    title: &'a str,
    open: &'a mut bool,
    width: f32,
) -> egui::Window<'a> {
    egui::Window::new(title)
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(width)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
}
