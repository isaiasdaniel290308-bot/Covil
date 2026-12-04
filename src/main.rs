#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Covil — chat, voz e transmissão de tela para jogar com os amigos.
//! Conta 100% local, P2P, sem servidor central, tudo grátis.

mod account;
mod app;
mod client;
mod gpu_enc;
mod host;
mod invite;
mod music;
mod netutil;
mod protocol;
mod screen;
mod spotify;
#[cfg(test)]
mod tests;
mod theme;
mod tools;
mod views;
mod views_call;
mod views_music;
mod voice;

fn main() -> eframe::Result<()> {
    let icon = app::icon();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Covil")
            .with_inner_size([1180.0, 740.0])
            .with_min_inner_size([760.0, 480.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "Covil",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
