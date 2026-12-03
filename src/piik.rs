//! Transmissão de tela via Piik (open source, MIT — github.com/TNTcraftHIM/Piik).
//!
//! O Covil não reinventa a roda: ele embute o Piik App, que já faz captura
//! nativa de tela/janela com som, P2P via WebRTC e até 20 espectadores.
//! O Covil baixa a versão fixada (com SHA-256 conferido), liga e desliga o
//! Piik e posta o link da transmissão no chat com um clique.

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

pub const PIIK_VERSION: &str = "v2.6.1";
pub const PIIK_WINDOWS_URL: &str =
    "https://github.com/TNTcraftHIM/Piik/releases/download/v2.6.1/piik-app-windows-amd64.zip";
/// SHA-256 publicado na página da release v2.6.1.
pub const PIIK_WINDOWS_SHA256: &str =
    "7c25841657409cb0057ef8c541a5c31ea618ffd0807cd6c15afccf64e99240db";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Link público temporário (túnel Cloudflare). Funciona entre redes diferentes.
    PublicLink,
    /// Sala local: mesma rede ou VPN (Tailscale/ZeroTier/Radmin). Nada passa por terceiros.
    Local,
}

#[derive(Default, Clone)]
pub struct InstallState {
    pub busy: bool,
    pub progress: f32,
    pub message: String,
}

#[derive(Default)]
pub struct Output {
    pub lines: Vec<String>,
    /// Página de anfitrião (montada a partir das linhas do modo sem navegador).
    pub host_url: Option<String>,
    pub invite_url: Option<String>,
    pub certificate: Option<String>,
    control_port: Option<u16>,
    access: Option<Option<String>>,
    port: u16,
}

pub struct Piik {
    pub install: Arc<Mutex<InstallState>>,
    pub output: Arc<Mutex<Output>>,
    child: Option<Child>,
    stdin: Option<std::process::ChildStdin>,
    pub mode: Option<Mode>,
}

pub fn piik_dir() -> PathBuf {
    crate::account::data_dir().join("piik")
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "piik-app.exe"
    } else {
        "piik-app"
    }
}

fn find_exe(dir: &Path, depth: usize) -> Option<PathBuf> {
    let direct = dir.join(exe_name());
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        if e.path().is_dir() {
            if let Some(p) = find_exe(&e.path(), depth - 1) {
                return Some(p);
            }
        }
    }
    None
}

/// Porta local da página do Piik.
pub const PIIK_PORT: u16 = 8787;

impl Piik {
    pub fn new() -> Self {
        Self {
            install: Arc::new(Mutex::new(InstallState::default())),
            output: Arc::new(Mutex::new(Output::default())),
            child: None,
            stdin: None,
            mode: None,
        }
    }

    /// Caminho do Piik: escolhido pelo usuário ou o instalado pelo Covil.
    pub fn exe(&self, custom: &Option<String>) -> Option<PathBuf> {
        if let Some(c) = custom {
            let p = PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
        find_exe(&piik_dir(), 3)
    }

    pub fn can_auto_install() -> bool {
        cfg!(all(windows, target_arch = "x86_64"))
    }

    pub fn start_install(&self, repaint: crate::client::Repaint) {
        let st = self.install.clone();
        {
            let mut s = st.lock();
            if s.busy {
                return;
            }
            *s = InstallState {
                busy: true,
                progress: 0.0,
                message: "Baixando o Piik…".into(),
            };
        }
        std::thread::spawn(move || {
            let r = install(&st, &repaint);
            let mut s = st.lock();
            s.busy = false;
            s.message = match r {
                Ok(()) => format!("Piik {PIIK_VERSION} instalado e verificado ✔"),
                Err(e) => format!("Falha ao instalar o Piik: {e:#}"),
            };
            drop(s);
            repaint();
        });
    }

    pub fn is_running(&mut self) -> bool {
        match self.child.as_mut() {
            Some(c) => match c.try_wait() {
                Ok(None) => true,
                _ => {
                    self.child = None;
                    self.mode = None;
                    false
                }
            },
            None => false,
        }
    }

    pub fn start(
        &mut self,
        exe: &Path,
        mode: Mode,
        lan_address: Option<String>,
        repaint: crate::client::Repaint,
    ) -> Result<()> {
        self.stop();
        *self.output.lock() = Output {
            port: PIIK_PORT,
            ..Default::default()
        };
        let mut cmd = Command::new(exe);
        match mode {
            Mode::PublicLink => {
                cmd.arg("--link");
            }
            Mode::Local => {
                cmd.arg("--local");
                if let Some(a) = lan_address {
                    cmd.arg("--lan-address").arg(a);
                }
            }
        }
        cmd.arg("--port").arg(PIIK_PORT.to_string());
        // Modo "sem navegador" do Piik: ele não abre aba nenhuma e informa os
        // endereços em linhas simples; o Covil abre a página na janela dele.
        cmd.env("PIIK_CLIENT_GATE_NO_BROWSER", "true");
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().context("não consegui iniciar o Piik")?;
        for stream in [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let out = self.output.clone();
            let rp = repaint.clone();
            std::thread::spawn(move || read_lines(stream, out, rp));
        }
        self.stdin = child.stdin.take();
        self.child = Some(child);
        self.mode = Some(mode);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            // Pedido educado: no modo sem navegador, qualquer byte no stdin
            // encerra o Piik e o túnel dele direitinho.
            if let Some(mut stdin) = self.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(b"q\n");
                let _ = stdin.flush();
            }
            let started = std::time::Instant::now();
            while started.elapsed() < std::time::Duration::from_secs(4) {
                if let Ok(Some(_)) = c.try_wait() {
                    self.mode = None;
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // /T derruba também o túnel (cloudflared) que o Piik abriu.
                let pid = c.id().to_string();
                let _ = Command::new("taskkill")
                    .args(["/PID", pid.as_str(), "/T", "/F"])
                    .creation_flags(0x0800_0000)
                    .status();
            }
            let _ = c.kill();
            let _ = c.wait();
        }
        self.stdin = None;
        self.mode = None;
    }
}

impl Drop for Piik {
    fn drop(&mut self) {
        self.stop();
    }
}

fn form_escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Monta a página do anfitrião igual ao Piik faria (launcher.LocalEntryURL).
pub fn host_page_url(port: u16, password: Option<&str>, control_port: u16) -> String {
    let mut url = format!("http://127.0.0.1:{port}/");
    if (39721..=39730).contains(&control_port) {
        url.push_str(&format!("?piik-client-port={control_port}"));
    }
    url.push('#');
    if let Some(pw) = password {
        url.push_str(&format!("client-access={}&", form_escape(pw)));
    }
    url.push_str("piik-client=1");
    url
}

fn handle_line(o: &mut Output, clean: &str) {
    if clean.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(clean) {
            if let Some(p) = v.get("port").and_then(|p| p.as_u64()) {
                o.control_port = Some(p as u16);
            }
        }
    } else if clean == "Local access: open" {
        o.access = Some(None);
    } else if let Some(pw) = clean.strip_prefix("Local access password: ") {
        o.access = Some(Some(pw.trim().to_string()));
    } else if let Some(origin) = clean
        .strip_prefix("Public invitation origin: ")
        .or_else(|| clean.strip_prefix("LAN invitation origin: "))
    {
        o.invite_url = Some(origin.trim().to_string());
    } else if let Some(c) = clean.strip_prefix("LAN certificate SHA-256: ") {
        o.certificate = Some(c.trim().to_string());
    }
    if o.host_url.is_none() {
        if let (Some(access), Some(ctrl)) = (&o.access, o.control_port) {
            let port = if o.port == 0 { PIIK_PORT } else { o.port };
            o.host_url = Some(host_page_url(port, access.as_deref(), ctrl));
        }
    }
}

fn read_lines(
    stream: Box<dyn Read + Send>,
    out: Arc<Mutex<Output>>,
    repaint: crate::client::Repaint,
) {
    let ansi = Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07]*\x07").unwrap();
    for line in BufReader::new(stream).lines().map_while(|l| l.ok()) {
        let clean = ansi.replace_all(&line, "").trim().to_string();
        if clean.is_empty() {
            continue;
        }
        let mut o = out.lock();
        handle_line(&mut o, &clean);
        // a senha de acesso local não vai para o registro visível
        let shown = if clean.starts_with("Local access password") {
            "Local access password: ••••••".to_string()
        } else {
            clean
        };
        o.lines.push(shown);
        let n = o.lines.len();
        if n > 200 {
            o.lines.drain(..n - 200);
        }
        drop(o);
        repaint();
    }
}

// ------------------------- janelas internas -------------------------

struct WebWin {
    kind: crate::webwin::Kind,
    url: String,
    child: Child,
    stdin: Option<std::process::ChildStdin>,
}

/// Janelas de transmissão abertas pelo Covil (cada uma é um processo).
#[derive(Default)]
pub struct WebWindows {
    list: Vec<WebWin>,
    /// Links de sala copiados na janela do anfitrião.
    pub captured: Arc<Mutex<Vec<String>>>,
    /// (url, erro) quando o navegador embutido não abriu.
    pub errors: Arc<Mutex<Vec<(String, String)>>>,
}

impl WebWindows {
    fn prune(&mut self) {
        self.list
            .retain_mut(|w| matches!(w.child.try_wait(), Ok(None)));
    }

    pub fn is_open(&mut self, kind: crate::webwin::Kind) -> bool {
        self.prune();
        self.list.iter().any(|w| w.kind == kind)
    }

    pub fn open(
        &mut self,
        kind: crate::webwin::Kind,
        url: &str,
        repaint: crate::client::Repaint,
    ) -> Result<()> {
        self.prune();
        if self.list.iter().any(|w| w.kind == kind && w.url == url) {
            return Ok(()); // já está aberta
        }
        if kind == crate::webwin::Kind::Host {
            self.close(kind);
        }
        let exe = std::env::current_exe().context("não achei o próprio Covil")?;
        let mut cmd = Command::new(exe);
        cmd.arg(crate::webwin::ARG)
            .arg(kind.arg())
            .arg(url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd
            .spawn()
            .context("não consegui abrir a janela de transmissão")?;
        let stdout = child.stdout.take();
        let stdin = child.stdin.take();
        let captured = self.captured.clone();
        let errors = self.errors.clone();
        let u = url.to_string();
        if let Some(out) = stdout {
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(|l| l.ok()) {
                    if let Some(link) = line.strip_prefix("COVIL-INVITE ") {
                        captured.lock().push(link.trim().to_string());
                    } else if let Some(e) = line.strip_prefix("COVIL-WEBVIEW-ERROR ") {
                        errors.lock().push((u.clone(), e.to_string()));
                    }
                    repaint();
                }
            });
        }
        self.list.push(WebWin {
            kind,
            url: url.to_string(),
            child,
            stdin,
        });
        Ok(())
    }

    pub fn close(&mut self, kind: crate::webwin::Kind) {
        let (mine, rest): (Vec<WebWin>, Vec<WebWin>) = std::mem::take(&mut self.list)
            .into_iter()
            .partition(|w| w.kind == kind);
        self.list = rest;
        for mut w in mine {
            if let Some(mut s) = w.stdin.take() {
                use std::io::Write;
                let _ = s.write_all(b"fechar\n");
            }
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                if let Ok(None) = w.child.try_wait() {
                    let _ = w.child.kill();
                }
                let _ = w.child.wait();
            });
        }
    }

    pub fn close_all(&mut self) {
        self.close(crate::webwin::Kind::Host);
        self.close(crate::webwin::Kind::Viewer);
    }
}

/// Links do modo local usam certificado próprio do Piik, que o navegador
/// embutido recusa; esses vão para o navegador normal.
pub fn needs_system_browser(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let host = rest.split(['/', ':', '#', '?']).next().unwrap_or("");
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| !ip.is_loopback())
}

fn install(st: &Mutex<InstallState>, repaint: &crate::client::Repaint) -> Result<()> {
    if !Piik::can_auto_install() {
        bail!("instalação automática só existe para Windows x64; escolha o piik-app manualmente");
    }
    let resp = ureq::get(PIIK_WINDOWS_URL)
        .call()
        .map_err(|e| anyhow!("{e}"))?;
    let total: u64 = resp
        .header("Content-Length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut reader = resp.into_reader().take(400 * 1024 * 1024);
    let mut data = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if total > 0 {
            st.lock().progress = data.len() as f32 / total as f32;
            repaint();
        }
    }
    st.lock().message = "Conferindo a assinatura SHA-256…".into();
    let got = hex::encode(Sha256::digest(&data));
    if got != PIIK_WINDOWS_SHA256 {
        bail!(
            "SHA-256 não confere (esperado {PIIK_WINDOWS_SHA256}, veio {got}). Nada foi instalado."
        );
    }
    st.lock().message = "Extraindo…".into();
    let dir = piik_dir();
    let tmp = dir.with_extension("novo");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data))?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        // enclosed_name protege contra "zip slip" (../../)
        let Some(rel) = f.enclosed_name() else {
            continue;
        };
        let target = tmp.join(rel);
        if f.is_dir() {
            std::fs::create_dir_all(&target)?;
        } else {
            if let Some(p) = target.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut out = std::fs::File::create(&target)?;
            std::io::copy(&mut f, &mut out)?;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&tmp, &dir)?;
    if find_exe(&dir, 3).is_none() {
        bail!("o pacote não tem {}", exe_name());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_url_like_piik() {
        assert_eq!(
            host_page_url(8787, None, 39721),
            "http://127.0.0.1:8787/?piik-client-port=39721#piik-client=1"
        );
        assert_eq!(
            host_page_url(8787, Some("a b&c"), 39722),
            "http://127.0.0.1:8787/?piik-client-port=39722#client-access=a+b%26c&piik-client=1"
        );
        let mut o = Output {
            port: 8787,
            ..Default::default()
        };
        for l in [
            r#"{"url":"http://127.0.0.1:39721","host":"127.0.0.1","port":39721,"instanceToken":"x"}"#,
            "Local access: open",
            "Public invitation origin: https://abc.trycloudflare.com",
        ] {
            handle_line(&mut o, l);
        }
        assert_eq!(
            o.host_url.as_deref(),
            Some("http://127.0.0.1:8787/?piik-client-port=39721#piik-client=1")
        );
        assert_eq!(
            o.invite_url.as_deref(),
            Some("https://abc.trycloudflare.com")
        );
        assert!(needs_system_browser("https://192.168.0.5:8787/r/ABCD#v=x"));
        assert!(!needs_system_browser(
            "https://abc.trycloudflare.com/r/ABCD#v=x"
        ));
    }
    /// Roda com: PIIK_TEST_EXE=/caminho/piik-app PIIK_TEST_LAN=ip cargo test piik -- --ignored
    #[test]
    #[ignore]
    fn piik_local_room_links() {
        let exe = std::env::var("PIIK_TEST_EXE").unwrap();
        let lan = std::env::var("PIIK_TEST_LAN").ok();
        let mut p = Piik::new();
        p.start(Path::new(&exe), Mode::Local, lan, Arc::new(|| {}))
            .unwrap();
        let mut ok = false;
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let o = p.output.lock();
            if o.host_url
                .as_deref()
                .is_some_and(|u| u.contains("piik-client-port"))
                && o.invite_url.is_some()
                && o.certificate.is_some()
            {
                ok = true;
                break;
            }
        }
        let o = p.output.lock();
        eprintln!(
            "host={:?} invite={:?} cert={:?}",
            o.host_url, o.invite_url, o.certificate
        );
        drop(o);
        assert!(p.is_running());
        p.stop();
        assert!(!p.is_running());
        assert!(ok);
    }
}
