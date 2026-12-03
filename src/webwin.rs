//! Janela de transmissão dentro do Covil (sem abrir o navegador).
//!
//! O Piik é um app web. Em vez de abrir uma aba no navegador, o Covil abre a
//! página do Piik numa janela própria com um navegador embutido (WebView2 no
//! Windows, WebKitGTK no Linux). A janela roda num processo separado do
//! Covil (`covil --piik-janela ...`), então um travamento dela não derruba o chat.
//!
//! Na janela do anfitrião, quando ele clica em "Copiar link de convite" no
//! Piik, o link é repassado ao Covil, que posta a transmissão no chat sozinho.

use std::io::{BufRead, Write};

pub const ARG: &str = "--piik-janela";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Host,
    Viewer,
}

impl Kind {
    pub fn arg(self) -> &'static str {
        match self {
            Kind::Host => "anfitriao",
            Kind::Viewer => "assistir",
        }
    }
    fn from_arg(s: &str) -> Option<Self> {
        match s {
            "anfitriao" => Some(Kind::Host),
            "assistir" => Some(Kind::Viewer),
            _ => None,
        }
    }
}

/// Repassa ao Covil qualquer link de sala do Piik que a página copiar.
const CLIPBOARD_HOOK: &str = r#"
(function () {
  var send = function (t) {
    try {
      t = String(t || '');
      if (/^https?:\/\/[^\s]+\/r\/[^\s]+$/.test(t)) {
        window.ipc.postMessage(JSON.stringify({ kind: 'invite', url: t }));
      }
    } catch (e) {}
  };
  try {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      var original = navigator.clipboard.writeText.bind(navigator.clipboard);
      navigator.clipboard.writeText = function (t) {
        send(t);
        return original(t).catch(function () {});
      };
    }
  } catch (e) {}
  document.addEventListener('copy', function () {
    setTimeout(function () { send(document.getSelection()); }, 0);
  }, true);
})();
"#;

/// Se o processo foi aberto como janela de transmissão, roda e nunca volta.
pub fn maybe_run_from_args() {
    let args: Vec<String> = std::env::args().collect();
    let Some(pos) = args.iter().position(|a| a == ARG) else {
        return;
    };
    let kind = args.get(pos + 1).and_then(|k| Kind::from_arg(k));
    let url = args.get(pos + 2).cloned().unwrap_or_default();
    let code = match kind {
        Some(kind) if url.starts_with("http://") || url.starts_with("https://") => {
            match run(kind, url) {
                Ok(()) => 0,
                Err(e) => {
                    println!("COVIL-WEBVIEW-ERROR {e}");
                    let _ = std::io::stdout().flush();
                    3
                }
            }
        }
        _ => 2,
    };
    std::process::exit(code);
}

enum UserEvent {
    Close,
}

fn run(kind: Kind, url: String) -> Result<(), String> {
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::{Icon, WindowBuilder};
    use wry::{NewWindowResponse, PermissionKind, PermissionResponse, WebContext, WebViewBuilder};

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let title = match kind {
        Kind::Host => "Covil — Sua transmissão",
        Kind::Viewer => "Covil — Assistindo",
    };
    let icon = crate::app::icon();
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 760.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(640.0, 400.0))
        .with_window_icon(Icon::from_rgba(icon.rgba, icon.width, icon.height).ok())
        .build(&event_loop)
        .map_err(|e| e.to_string())?;

    // Dados do navegador embutido ficam na pasta do Covil (não ao lado do .exe).
    let mut context = WebContext::new(Some(crate::account::data_dir().join("navegador")));
    let mut builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(url)
        .with_devtools(false)
        .with_permission_handler(|kind| match kind {
            // Microfone (voz da sala do Piik) e câmera (compartilhar câmera).
            PermissionKind::Microphone | PermissionKind::Camera => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        // Links de ajuda (target=_blank) abrem no navegador normal.
        .with_new_window_req_handler(|target, _features| {
            crate::app::open_url(&target);
            NewWindowResponse::Deny
        });
    if kind == Kind::Host {
        builder = builder
            .with_initialization_script(CLIPBOARD_HOOK)
            .with_ipc_handler(|req| {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(req.body()) {
                    if let Some(u) = v.get("url").and_then(|u| u.as_str()) {
                        println!("COVIL-INVITE {u}");
                        let _ = std::io::stdout().flush();
                    }
                }
            });
    }

    #[cfg(not(target_os = "linux"))]
    let _webview = builder.build(&window).map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    let _webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or("sem GTK")?;
        builder.build_gtk(vbox).map_err(|e| e.to_string())?
    };
    println!("COVIL-WEBVIEW-OK");
    let _ = std::io::stdout().flush();

    // O Covil fecha a janela mandando "fechar" (ou morrendo: fim do stdin).
    let proxy = event_loop.create_proxy();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            match line {
                Ok(l) if l.trim() == "fechar" => break,
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        let _ = proxy.send_event(UserEvent::Close);
    });

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            }
            | Event::UserEvent(UserEvent::Close) => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
