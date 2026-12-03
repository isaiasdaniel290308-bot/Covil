//! Temas totalmente customizáveis (no Discord, temas personalizados são Nitro).

use eframe::egui::{self, Color32, Stroke};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Theme {
    pub preset: String,
    pub dark: bool,
    pub accent: [u8; 3],
    pub background: [u8; 3],
    pub panel: [u8; 3],
    pub sidebar: [u8; 3],
    pub text: [u8; 3],
    pub corner_radius: u8,
    pub ui_scale: f32,
    pub compact_messages: bool,
    pub show_avatars: bool,
    pub time_24h: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self::presets().remove(0)
    }
}

impl Theme {
    pub fn presets() -> Vec<Theme> {
        let base = |name: &str, dark: bool, accent, background, panel, sidebar, text| Theme {
            preset: name.to_string(),
            dark,
            accent,
            background,
            panel,
            sidebar,
            text,
            corner_radius: 8,
            ui_scale: 1.0,
            compact_messages: false,
            show_avatars: true,
            time_24h: true,
        };
        vec![
            base(
                "Meia-noite",
                true,
                [124, 92, 255],
                [24, 24, 32],
                [32, 32, 42],
                [19, 19, 26],
                [228, 228, 240],
            ),
            base(
                "AMOLED",
                true,
                [0, 200, 140],
                [0, 0, 0],
                [12, 12, 12],
                [0, 0, 0],
                [235, 235, 235],
            ),
            base(
                "Sertão",
                true,
                [232, 140, 48],
                [33, 26, 22],
                [44, 35, 29],
                [26, 20, 17],
                [245, 232, 214],
            ),
            base(
                "Neon",
                true,
                [255, 46, 136],
                [14, 10, 28],
                [24, 18, 44],
                [10, 7, 20],
                [236, 226, 255],
            ),
            base(
                "Floresta",
                true,
                [94, 196, 110],
                [20, 28, 24],
                [28, 38, 33],
                [15, 21, 18],
                [222, 240, 228],
            ),
            base(
                "Claro",
                false,
                [70, 90, 230],
                [244, 245, 250],
                [255, 255, 255],
                [230, 232, 240],
                [30, 32, 40],
            ),
        ]
    }

    pub fn accent(&self) -> Color32 {
        c(self.accent)
    }
    pub fn text(&self) -> Color32 {
        c(self.text)
    }
    pub fn muted(&self) -> Color32 {
        let t = self.text;
        let b = self.background;
        c([mix(t[0], b[0]), mix(t[1], b[1]), mix(t[2], b[2])])
    }
    pub fn panel(&self) -> Color32 {
        c(self.panel)
    }
    pub fn sidebar(&self) -> Color32 {
        c(self.sidebar)
    }
    pub fn background(&self) -> Color32 {
        c(self.background)
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        let r = egui::CornerRadius::same(self.corner_radius);
        v.panel_fill = self.background();
        v.window_fill = self.panel();
        v.extreme_bg_color = shade(self.background, if self.dark { -8 } else { -12 });
        v.faint_bg_color = self.panel();
        v.override_text_color = Some(self.text());
        v.hyperlink_color = self.accent();
        v.selection.bg_fill = self.accent().gamma_multiply(0.55);
        v.selection.stroke = Stroke::new(1.0_f32, self.text());
        v.window_corner_radius = r;
        v.menu_corner_radius = r;
        v.window_stroke = Stroke::new(1.0_f32, shade(self.panel, 18));
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = r;
        }
        v.widgets.noninteractive.bg_fill = self.panel();
        v.widgets.noninteractive.weak_bg_fill = self.panel();
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, shade(self.panel, 14));
        v.widgets.inactive.bg_fill = shade(self.panel, 10);
        v.widgets.inactive.weak_bg_fill = shade(self.panel, 10);
        v.widgets.hovered.bg_fill = shade(self.panel, 24);
        v.widgets.hovered.weak_bg_fill = shade(self.panel, 24);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.accent());
        v.widgets.open.weak_bg_fill = shade(self.panel, 8);
        v.widgets.open.bg_fill = shade(self.panel, 8);
        v.widgets.active.bg_fill = self.accent();
        v.widgets.active.weak_bg_fill = self.accent();
        ctx.set_visuals(v);
        ctx.set_zoom_factor(self.ui_scale.clamp(0.6, 2.0));
        ctx.style_mut(|s| {
            s.spacing.item_spacing = egui::vec2(8.0, if self.compact_messages { 3.0 } else { 6.0 });
            s.spacing.button_padding = egui::vec2(10.0, 5.0);
        });
    }
}

fn mix(a: u8, b: u8) -> u8 {
    ((a as u16 * 6 + b as u16 * 4) / 10) as u8
}

pub fn c(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

pub fn shade(rgb: [u8; 3], amount: i16) -> Color32 {
    let f = |x: u8| (x as i16 + amount).clamp(0, 255) as u8;
    Color32::from_rgb(f(rgb[0]), f(rgb[1]), f(rgb[2]))
}
