//! Palco da ligação: o vídeo do Piik desenhado DENTRO da janela do Covil.
//!
//! O Piik continua sendo o motor (captura, WebRTC, salas), mas a interface
//! dele some: uma página web invisível roda dentro de um navegador embutido
//! "filho" da janela do Covil, e um script injetado esconde tudo menos o
//! vídeo e aperta os botões do Piik por nós. O Covil desenha o resto
//! (seletor de tela, controles, avatares), como no Discord.

use crate::webwin::Kind;
use anyhow::{anyhow, Result};
use crossbeam_channel::{unbounded, Receiver};
use eframe::egui;
use serde::Deserialize;
use std::sync::Arc;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Rect, WebContext, WebView, WebViewBuilder};

pub const INJECT: &str = include_str!("assets/piik_inject.js");

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct PageStatus {
    #[serde(default)]
    pub server: bool,
    #[serde(default)]
    pub w: u32,
    #[serde(default)]
    pub h: u32,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub sharing: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct SourceItem {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub preview: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Sources {
    #[serde(default)]
    pub tabs: Vec<String>,
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub list: Vec<SourceItem>,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub issue: String,
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Raw {
    Status(PageStatus),
    Sources(Sources),
    Invite { url: String },
}

pub enum StageEvent {
    Status(PageStatus),
    Sources(Sources),
    Invite(String),
}

pub struct StageView {
    wv: WebView,
    _web_ctx: Box<WebContext>,
    rx: Receiver<String>,
    pub opened: std::time::Instant,
    pub url: String,
    pub status: PageStatus,
    placed: Option<[i32; 4]>,
    pub ready: bool,
}

#[cfg(target_os = "linux")]
fn gtk_ready() -> Result<()> {
    use std::sync::OnceLock;
    static OK: OnceLock<bool> = OnceLock::new();
    if *OK.get_or_init(|| gtk::init().is_ok()) {
        Ok(())
    } else {
        Err(anyhow!("GTK indisponível"))
    }
}

/// Precisa ser chamado a cada quadro no Linux (o WebKitGTK usa o laço do GTK).
pub fn pump() {
    #[cfg(target_os = "linux")]
    {
        if gtk_ready().is_ok() {
            let mut n = 0;
            while gtk::events_pending() && n < 200 {
                gtk::main_iteration_do(false);
                n += 1;
            }
        }
    }
}

/// O navegador embutido dentro da janela só funciona em X11 no Linux.
pub fn supported() -> bool {
    if cfg!(target_os = "linux") {
        std::env::var_os("WAYLAND_DISPLAY").is_none() || std::env::var_os("DISPLAY").is_some()
    } else {
        cfg!(windows)
    }
}

impl StageView {
    pub fn open(
        parent: &eframe::Frame,
        _kind: Kind,
        url: &str,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        #[cfg(target_os = "linux")]
        gtk_ready()?;
        let (tx, rx) = unbounded::<String>();
        let mut web_ctx = Box::new(WebContext::new(Some(
            crate::account::data_dir().join("palco"),
        )));
        let builder = WebViewBuilder::new_with_web_context(&mut web_ctx)
            .with_url(url)
            .with_initialization_script(INJECT)
            .with_autoplay(true)
            .with_background_color((0, 0, 0, 255))
            .with_focused(false)
            .with_bounds(offscreen())
            .with_devtools(cfg!(debug_assertions))
            .with_ipc_handler(move |req: wry::http::Request<String>| {
                let _ = tx.send(req.into_body());
                repaint();
            })
            .with_permission_handler(|kind| match kind {
                // A voz é do Covil; o Piik só precisa da câmera se alguém quiser mostrá-la.
                wry::PermissionKind::Camera => wry::PermissionResponse::Allow,
                wry::PermissionKind::Microphone => wry::PermissionResponse::Deny,
                _ => wry::PermissionResponse::Default,
            })
            .with_new_window_req_handler(|u, _| {
                crate::app::open_url(&u);
                wry::NewWindowResponse::Deny
            });
        #[cfg(windows)]
        let builder = {
            use wry::WebViewBuilderExtWindows;
            builder
                .with_default_context_menus(false)
                .with_browser_accelerator_keys(false)
        };
        let wv = builder
            .build_as_child(parent)
            .map_err(|e| anyhow!("navegador embutido: {e}"))?;
        Ok(Self {
            wv,
            _web_ctx: web_ctx,
            rx,
            opened: std::time::Instant::now(),
            url: url.to_string(),
            status: PageStatus::default(),
            placed: None,
            ready: false,
        })
    }

    /// Coloca o vídeo num retângulo da tela (em pontos do egui), ou esconde.
    pub fn place(&mut self, rect: Option<egui::Rect>) {
        let r = match rect {
            Some(r) if r.width() > 8.0 && r.height() > 8.0 => [
                r.left().round() as i32,
                r.top().round() as i32,
                r.width().round() as i32,
                r.height().round() as i32,
            ],
            _ => [-6000, -6000, 640, 360],
        };
        if self.placed == Some(r) {
            return;
        }
        self.placed = Some(r);
        let _ = self.wv.set_bounds(Rect {
            position: LogicalPosition::new(r[0], r[1]).into(),
            size: LogicalSize::new(r[2].max(1) as u32, r[3].max(1) as u32).into(),
        });
    }

    pub fn js(&self, code: &str) {
        let _ = self.wv.evaluate_script(code);
    }

    pub fn poll(&mut self) -> Vec<StageEvent> {
        let mut out = Vec::new();
        while let Ok(s) = self.rx.try_recv() {
            match serde_json::from_str::<Raw>(&s) {
                Ok(Raw::Status(st)) => {
                    self.ready = true;
                    self.status = st.clone();
                    out.push(StageEvent::Status(st));
                }
                Ok(Raw::Sources(s)) => out.push(StageEvent::Sources(s)),
                Ok(Raw::Invite { url }) => out.push(StageEvent::Invite(url)),
                Err(_) => {}
            }
        }
        out
    }
}

fn offscreen() -> Rect {
    Rect {
        position: LogicalPosition::new(-6000, -6000).into(),
        size: LogicalSize::new(640u32, 360u32).into(),
    }
}

/// Converte a prévia que o Piik manda (data:image/...;base64,...) em bytes.
pub fn preview_bytes(data_url: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let (_, b64) = data_url.split_once(";base64,")?;
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}
