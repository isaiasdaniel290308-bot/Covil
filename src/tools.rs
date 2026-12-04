//! Componentes de música baixados pelo próprio Covil (só no PC do anfitrião):
//!
//! - yt-dlp (domínio público): pega o áudio do YouTube e de centenas de sites.
//! - Deno (MIT): motor JavaScript que o yt-dlp exige hoje para o YouTube.
//!
//! Os dois vêm das páginas oficiais de release no GitHub e o SHA-256 é
//! conferido com o arquivo de somas publicado na mesma release.

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

#[derive(Default, Clone)]
pub struct InstallState {
    pub busy: bool,
    pub progress: f32,
    pub message: String,
}

pub fn tools_dir() -> PathBuf {
    if let Ok(p) = std::env::var("COVIL_TOOLS_DIR") {
        return PathBuf::from(p);
    }
    crate::account::data_dir().join("ferramentas")
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

pub fn ytdlp_path() -> Option<PathBuf> {
    let p = tools_dir().join(exe("yt-dlp"));
    p.is_file().then_some(p)
}

pub fn deno_path() -> Option<PathBuf> {
    let p = tools_dir().join(exe("deno"));
    p.is_file().then_some(p)
}

pub fn ffmpeg_path() -> Option<PathBuf> {
    let p = tools_dir().join(exe("ffmpeg"));
    if p.is_file() {
        return Some(p);
    }
    // Se o usuário já tiver ffmpeg no PATH do sistema, usa direto!
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(exe("ffmpeg"));
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

pub fn ffmpeg_installed() -> bool {
    ffmpeg_path().is_some()
}

pub fn installed() -> bool {
    ytdlp_path().is_some() && deno_path().is_some()
}

pub fn supported() -> bool {
    cfg!(all(
        target_arch = "x86_64",
        any(windows, target_os = "linux")
    ))
}

struct Asset {
    url: &'static str,
    sums: &'static str,
    /// nome do arquivo dentro da lista de somas (None = arquivo .sha256sum próprio)
    sums_name: Option<&'static str>,
}

#[cfg(windows)]
const YTDLP: Asset = Asset {
    url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
    sums: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS",
    sums_name: Some("yt-dlp.exe"),
};
#[cfg(not(windows))]
const YTDLP: Asset = Asset {
    url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux",
    sums: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS",
    sums_name: Some("yt-dlp_linux"),
};
#[cfg(windows)]
const DENO: Asset = Asset {
    url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
    sums: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip.sha256sum",
    sums_name: None,
};
#[cfg(not(windows))]
const DENO: Asset = Asset {
    url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip",
    sums: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip.sha256sum",
    sums_name: None,
};

/// Acha o SHA-256 esperado num arquivo de somas (formato GNU "hash  nome" ou o
/// formato do PowerShell "Hash : HASH").
pub fn expected_hash(sums: &str, name: Option<&str>) -> Option<String> {
    let is_hash = |t: &str| t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit());
    match name {
        Some(n) => sums.lines().find_map(|l| {
            let mut parts = l.split_whitespace();
            let h = parts.next()?;
            let f = parts.next()?.trim_start_matches('*');
            (f == n && is_hash(h)).then(|| h.to_lowercase())
        }),
        None => sums
            .split(|c: char| !c.is_ascii_hexdigit())
            .find(|t| is_hash(t))
            .map(|t| t.to_lowercase()),
    }
}

fn get_text(url: &str) -> Result<String> {
    Ok(ureq::get(url)
        .call()
        .map_err(|e| anyhow!("{e}"))?
        .into_string()?)
}

fn download(
    url: &str,
    st: &Mutex<InstallState>,
    repaint: &crate::client::Repaint,
    base: f32,
    span: f32,
) -> Result<Vec<u8>> {
    let resp = ureq::get(url).call().map_err(|e| anyhow!("{e}"))?;
    let total: u64 = resp
        .header("Content-Length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut reader = resp.into_reader().take(300 * 1024 * 1024);
    let mut data = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if total > 0 {
            st.lock().progress = base + span * (data.len() as f32 / total as f32);
            repaint();
        }
    }
    Ok(data)
}

fn verify(data: &[u8], asset: &Asset) -> Result<()> {
    let sums = get_text(asset.sums).context("não consegui baixar a lista de somas SHA-256")?;
    let want = expected_hash(&sums, asset.sums_name)
        .ok_or_else(|| anyhow!("lista de somas sem o arquivo esperado"))?;
    let got = hex::encode(Sha256::digest(data));
    if got != want {
        bail!("SHA-256 não confere (esperado {want}, veio {got}). Nada foi instalado.");
    }
    Ok(())
}

fn write_exec(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("novo");
    std::fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

const FFMPEG_ZIP_URL: &str =
    "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";

fn install_ffmpeg_inner(
    st: &Mutex<InstallState>,
    repaint: &crate::client::Repaint,
    base: f32,
    span: f32,
) -> Result<()> {
    let dir = tools_dir();
    std::fs::create_dir_all(&dir)?;
    st.lock().message = "Baixando FFmpeg (motor GPU NVENC/AMF + DJ instantâneo)…".into();
    repaint();
    let data = download(FFMPEG_ZIP_URL, st, repaint, base, span * 0.85)?;
    st.lock().message = "Extraindo ffmpeg.exe…".into();
    repaint();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(data))?;
    let mut found = None;
    for i in 0..archive.len() {
        let f = archive.by_index(i)?;
        if f.name().ends_with("/bin/ffmpeg.exe") || f.name() == "ffmpeg.exe" {
            found = Some(i);
            break;
        }
    }
    let idx = found.ok_or_else(|| anyhow!("o pacote do FFmpeg não contém bin/ffmpeg.exe"))?;
    let mut f = archive.by_index(idx)?;
    let mut bin = Vec::new();
    f.read_to_end(&mut bin)?;
    write_exec(&dir.join(exe("ffmpeg")), &bin)?;
    st.lock().progress = base + span;
    repaint();
    Ok(())
}

fn install(st: &Mutex<InstallState>, repaint: &crate::client::Repaint) -> Result<()> {
    if !supported() {
        bail!("instalação automática só existe para Windows x64");
    }
    let dir = tools_dir();
    std::fs::create_dir_all(&dir)?;

    st.lock().message = "Baixando o yt-dlp…".into();
    let y = download(YTDLP.url, st, repaint, 0.0, 0.15)?;
    st.lock().message = "Conferindo o yt-dlp…".into();
    verify(&y, &YTDLP)?;
    write_exec(&dir.join(exe("yt-dlp")), &y)?;

    st.lock().message = "Baixando o Deno (motor JavaScript)…".into();
    let d = download(DENO.url, st, repaint, 0.15, 0.25)?;
    st.lock().message = "Conferindo o Deno…".into();
    verify(&d, &DENO)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(d))?;
    let mut f = zip
        .by_name(&exe("deno"))
        .context("o pacote do Deno não tem o executável")?;
    let mut bin = Vec::new();
    f.read_to_end(&mut bin)?;
    write_exec(&dir.join(exe("deno")), &bin)?;

    if !ffmpeg_installed() {
        install_ffmpeg_inner(st, repaint, 0.40, 0.60)?;
    }
    st.lock().progress = 1.0;
    Ok(())
}

pub fn start_install_ffmpeg(st: Arc<Mutex<InstallState>>, repaint: crate::client::Repaint) {
    {
        let mut s = st.lock();
        if s.busy {
            return;
        }
        *s = InstallState {
            busy: true,
            progress: 0.0,
            message: "Preparando download do FFmpeg…".into(),
        };
    }
    std::thread::spawn(move || {
        let r = install_ffmpeg_inner(&st, &repaint, 0.0, 1.0);
        let mut s = st.lock();
        s.busy = false;
        s.message = match r {
            Ok(()) => "Motor GPU (FFmpeg) instalado ✔ — pronto para 60 FPS!".into(),
            Err(e) => format!("Falha ao baixar FFmpeg: {e:#}"),
        };
        drop(s);
        repaint();
    });
}

pub fn ffmpeg_command() -> Result<Command> {
    let f = ffmpeg_path().ok_or_else(|| anyhow!("FFmpeg ainda não está instalado"))?;
    let mut cmd = Command::new(f);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    Ok(cmd)
}

pub fn start_install(st: Arc<Mutex<InstallState>>, repaint: crate::client::Repaint) {
    {
        let mut s = st.lock();
        if s.busy {
            return;
        }
        *s = InstallState {
            busy: true,
            progress: 0.0,
            message: "Preparando…".into(),
        };
    }
    std::thread::spawn(move || {
        let r = install(&st, &repaint);
        let mut s = st.lock();
        s.busy = false;
        s.message = match r {
            Ok(()) => "Componentes de música instalados e verificados ✔".into(),
            Err(e) => format!("Falha: {e:#}"),
        };
        drop(s);
        repaint();
    });
}

/// Comando do yt-dlp já configurado com o Deno e sem janela de console.
pub fn ytdlp_command() -> Result<Command> {
    let y = ytdlp_path()
        .ok_or_else(|| anyhow!("o anfitrião ainda não instalou os componentes de música"))?;
    let mut cmd = Command::new(y);
    cmd.arg("--ignore-config").arg("--no-warnings");
    if let Some(d) = deno_path() {
        cmd.arg("--js-runtimes")
            .arg(format!("deno:{}", d.display()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_sum_formats() {
        let gnu = "622ed48023cac1daa52a3bf3a6ac38f03514de214b5f0fa069389fd0f6d17e5c  yt-dlp.exe\n249ddb058234276bc449b9cd9492aad9f133bda5923c61a9e39983ae114ef17d  yt-dlp_linux\n";
        assert_eq!(
            expected_hash(gnu, Some("yt-dlp_linux")).unwrap(),
            "249ddb058234276bc449b9cd9492aad9f133bda5923c61a9e39983ae114ef17d"
        );
        let ps = "\r\nAlgorithm : SHA256\r\nHash      : CBA84B26E0DF5AE7F74FC66B86A95B866872A86292EBD84FA1E959927EDD93BF\r\nPath      : C:\\a\\deno\\deno-x86_64-pc-windows-msvc.zip\r\n";
        assert_eq!(
            expected_hash(ps, None).unwrap(),
            "cba84b26e0df5ae7f74fc66b86a95b866872a86292ebd84fa1e959927edd93bf"
        );
    }
}
