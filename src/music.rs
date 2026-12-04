//! Bot de música nativo ("DJ Covil").
//!
//! Roda no PC do anfitrião e toca na sala de voz como se fosse mais um
//! participante. Aceita link do YouTube (vídeo ou playlist), link do Spotify
//! (playlist, álbum ou música) e texto livre ("lofi pra estudar").
//!
//! Fluxo: o yt-dlp baixa só o áudio (m4a/AAC ou webm/Opus) para uma pasta
//! temporária → o Covil decodifica em Rust (symphonia / opus) → reamostra
//! para 48 kHz → codifica em Opus 128 kbps → manda para quem está na voz no
//! ritmo certo (um pacote a cada 20 ms). A próxima música já vai sendo baixada
//! enquanto a atual toca.

use crate::protocol::{LoopMode, MusicCmd, MusicState, Track};
use crate::voice::{Resampler, FRAME, RATE};
use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use rand::seq::SliceRandom;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub enum MusicEvent {
    State(MusicState),
    Announce(String),
    /// [u16 seq][pacote opus]
    Audio(Vec<u8>),
}

pub type Emit = Arc<dyn Fn(MusicEvent) + Send + Sync>;

const MAX_ADD: usize = 300;
const AUDIO_FORMAT: &str = "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio";

struct Inner {
    queue: VecDeque<Track>,
    current: Option<Track>,
    position: u32,
    paused: bool,
    volume: u8,
    loop_mode: LoopMode,
    status: String,
    skip: bool,
    stop: bool,
    prefetched: HashMap<u64, PathBuf>,
    prefetching: HashSet<u64>,
    resolving: usize,
}

pub struct MusicBot {
    inner: Mutex<Inner>,
    emit: Emit,
    cache: PathBuf,
    quit: AtomicBool,
}

pub fn fmt_dur(secs: u32) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

fn track_line(t: &Track) -> String {
    let by = if t.artist.is_empty() {
        String::new()
    } else {
        format!(" — {}", t.artist)
    };
    let d = if t.duration > 0 {
        format!(" ({})", fmt_dur(t.duration))
    } else {
        String::new()
    };
    format!("{}{by}{d}", t.title)
}

pub const HELP: &str = "🎵 Comandos do DJ Covil:\n\
/tocar <link ou nome> — toca ou coloca na fila (YouTube, playlist do YouTube, playlist/álbum/música do Spotify)\n\
/proxima <link ou nome> — coloca para tocar logo depois da atual\n\
/pular · /pausar · /continuar · /parar\n\
/fila · /remover <nº> · /limpar · /embaralhar\n\
/repetir [musica|fila|off] · /volume <0-150>";

/// Comandos digitados no chat. Devolve None se não for comando de música.
pub fn parse_command(text: &str) -> Option<MusicCmd> {
    let t = text.trim();
    if !t.starts_with('/') {
        return None;
    }
    let (cmd, rest) = match t.find(char::is_whitespace) {
        Some(i) => (&t[..i], t[i..].trim()),
        None => (t, ""),
    };
    let cmd = cmd.to_lowercase();
    Some(match cmd.as_str() {
        "/tocar" | "/play" | "/p" | "/t" => {
            if rest.is_empty() {
                MusicCmd::Resume
            } else {
                MusicCmd::Play(rest.to_string())
            }
        }
        "/proxima" | "/próxima" | "/next" | "/playnext" if !rest.is_empty() => {
            MusicCmd::PlayNext(rest.to_string())
        }
        "/pular" | "/skip" | "/s" => MusicCmd::Skip,
        "/parar" | "/stop" => MusicCmd::Stop,
        "/pausar" | "/pause" => MusicCmd::Pause,
        "/continuar" | "/resume" => MusicCmd::Resume,
        "/volume" | "/vol" => MusicCmd::Volume(rest.trim_end_matches('%').parse().ok()?),
        "/embaralhar" | "/shuffle" => MusicCmd::Shuffle,
        "/remover" | "/remove" => MusicCmd::Remove(rest.parse::<usize>().ok()?.checked_sub(1)?),
        "/limpar" | "/clear" => MusicCmd::Clear,
        "/repetir" | "/loop" => MusicCmd::Loop(match rest.to_lowercase().as_str() {
            "musica" | "música" | "track" | "song" | "1" => LoopMode::Track,
            "fila" | "queue" | "all" | "tudo" => LoopMode::Queue,
            "off" | "desligar" | "nao" | "não" | "0" => LoopMode::Off,
            _ => LoopMode::Queue,
        }),
        "/fila" | "/queue" | "/q" => MusicCmd::ShowQueue,
        "/ajuda" | "/help" | "/musica" | "/música" => MusicCmd::Help,
        _ => return None,
    })
}

impl MusicBot {
    pub fn spawn(cache: PathBuf, emit: Emit) -> Arc<Self> {
        let _ = std::fs::remove_dir_all(&cache);
        let _ = std::fs::create_dir_all(&cache);
        let bot = Arc::new(Self {
            inner: Mutex::new(Inner {
                queue: VecDeque::new(),
                current: None,
                position: 0,
                paused: false,
                volume: 60,
                loop_mode: LoopMode::Off,
                status: String::new(),
                skip: false,
                stop: false,
                prefetched: HashMap::new(),
                prefetching: HashSet::new(),
                resolving: 0,
            }),
            emit,
            cache,
            quit: AtomicBool::new(false),
        });
        let b = bot.clone();
        std::thread::Builder::new()
            .name("covil-dj".into())
            .spawn(move || b.player_loop())
            .expect("thread do DJ");
        bot
    }

    pub fn shutdown(&self) {
        self.quit.store(true, Ordering::SeqCst);
        self.inner.lock().stop = true;
    }

    pub fn state(&self) -> MusicState {
        let i = self.inner.lock();
        MusicState {
            available: crate::tools::installed(),
            status: if i.resolving > 0 && i.status.is_empty() {
                "Procurando…".into()
            } else {
                i.status.clone()
            },
            current: i.current.clone(),
            position: i.position,
            paused: i.paused,
            volume: i.volume,
            loop_mode: i.loop_mode,
            queue: i.queue.iter().take(100).cloned().collect(),
            queue_len: i.queue.len(),
        }
    }

    fn push_state(&self) {
        (self.emit)(MusicEvent::State(self.state()));
    }

    fn say(&self, text: impl Into<String>) {
        (self.emit)(MusicEvent::Announce(text.into()));
    }

    fn set_status(&self, s: impl Into<String>) {
        self.inner.lock().status = s.into();
        self.push_state();
    }

    pub fn command(self: &Arc<Self>, cmd: MusicCmd, who: &str) {
        match cmd {
            MusicCmd::Play(q) | MusicCmd::PlayNext(q) if q.trim().is_empty() => {}
            MusicCmd::Play(q) => self.enqueue(q, who.to_string(), false),
            MusicCmd::PlayNext(q) => self.enqueue(q, who.to_string(), true),
            MusicCmd::Skip => {
                let mut i = self.inner.lock();
                if i.current.is_some() {
                    i.skip = true;
                    drop(i);
                    self.say(format!("⏭ {who} pulou a música."));
                }
            }
            MusicCmd::Stop => {
                {
                    let mut i = self.inner.lock();
                    i.queue.clear();
                    i.stop = true;
                    i.paused = false;
                }
                self.say(format!("⏹ {who} parou a música e limpou a fila."));
                self.push_state();
            }
            MusicCmd::Pause => {
                self.inner.lock().paused = true;
                self.push_state();
            }
            MusicCmd::Resume => {
                self.inner.lock().paused = false;
                self.push_state();
            }
            MusicCmd::Volume(v) => {
                self.inner.lock().volume = v.min(150);
                self.push_state();
            }
            MusicCmd::Shuffle => {
                self.inner
                    .lock()
                    .queue
                    .make_contiguous()
                    .shuffle(&mut rand::thread_rng());
                self.say(format!("🔀 {who} embaralhou a fila."));
                self.push_state();
            }
            MusicCmd::Remove(idx) => {
                let removed = self.inner.lock().queue.remove(idx);
                if let Some(t) = removed {
                    self.say(format!("🗑 {who} tirou da fila: {}", t.title));
                }
                self.push_state();
            }
            MusicCmd::Clear => {
                self.inner.lock().queue.clear();
                self.say(format!("🧹 {who} limpou a fila."));
                self.push_state();
            }
            MusicCmd::Loop(m) => {
                self.inner.lock().loop_mode = m;
                self.say(format!("🔁 {}", m.label()));
                self.push_state();
            }
            MusicCmd::ShowQueue => {
                let i = self.inner.lock();
                let mut s = String::new();
                match &i.current {
                    Some(t) => s.push_str(&format!("🎶 Tocando: {}\n", track_line(t))),
                    None => s.push_str("🎶 Nada tocando agora.\n"),
                }
                for (n, t) in i.queue.iter().take(15).enumerate() {
                    s.push_str(&format!("{}. {}\n", n + 1, track_line(t)));
                }
                if i.queue.len() > 15 {
                    s.push_str(&format!("…e mais {} músicas.", i.queue.len() - 15));
                }
                drop(i);
                self.say(s.trim_end().to_string());
            }
            MusicCmd::Help => self.say(HELP),
        }
    }

    fn enqueue(self: &Arc<Self>, query: String, who: String, next: bool) {
        if !crate::tools::installed() {
            self.say("🎵 O anfitrião ainda precisa instalar os componentes de música (Configurações → Música). É um clique.");
            return;
        }
        self.inner.lock().resolving += 1;
        self.push_state();
        let bot = self.clone();
        std::thread::spawn(move || {
            let r = resolve(&query, &who);
            {
                let mut i = bot.inner.lock();
                i.resolving -= 1;
                if i.resolving == 0 {
                    i.status.clear();
                }
            }
            match r {
                Ok((label, tracks)) => {
                    let n = tracks.len();
                    let first = tracks.first().map(track_line).unwrap_or_default();
                    {
                        let mut i = bot.inner.lock();
                        if next {
                            for t in tracks.into_iter().rev() {
                                i.queue.push_front(t);
                            }
                        } else {
                            i.queue.extend(tracks);
                        }
                    }
                    if n == 1 {
                        bot.say(format!("➕ {who} adicionou: {first}"));
                    } else {
                        bot.say(format!("➕ {who} adicionou {n} músicas de \"{label}\"."));
                    }
                }
                Err(e) => bot.say(format!(
                    "⚠ Não consegui adicionar \"{}\": {e:#}",
                    short(&query)
                )),
            }
            bot.push_state();
        });
    }

    fn player_loop(self: Arc<Self>) {
        #[cfg(windows)]
        unsafe {
            // Relógio do Windows com precisão de 1 ms para o ritmo do áudio.
            windows_sys::Win32::Media::timeBeginPeriod(1);
        }
        loop {
            if self.quit.load(Ordering::SeqCst) {
                return;
            }
            let track = {
                let mut i = self.inner.lock();
                i.stop = false;
                i.skip = false;
                match i.queue.pop_front() {
                    Some(t) => {
                        i.current = Some(t.clone());
                        i.position = 0;
                        Some(t)
                    }
                    None => None,
                }
            };
            let Some(track) = track else {
                std::thread::sleep(Duration::from_millis(150));
                continue;
            };
            let cached = self.inner.lock().prefetched.remove(&track.uid);
            let mut handled_stream = false;
            let mut finished_naturally = false;

            // Streaming instantâneo via FFmpeg (começa a tocar em ~2-3s sem esperar baixar tudo).
            if cached.is_none() && crate::tools::ffmpeg_installed() {
                self.set_status(format!("Conectando: {}", track.title));
                match resolve_stream_url(&track.source, &|| self.cancelled()) {
                    Ok(url) => {
                        self.set_status(String::new());
                        self.say(format!(
                            "🎶 Tocando agora: {} (pedida por {})",
                            track_line(&track),
                            track.requested_by
                        ));
                        match self.play_stream(&url) {
                            Ok(natural) => {
                                handled_stream = true;
                                finished_naturally = natural;
                                if natural {
                                    let mut i = self.inner.lock();
                                    if i.loop_mode == LoopMode::Track {
                                        let mut again = track.clone();
                                        again.uid = rand::random();
                                        i.queue.push_front(again);
                                    }
                                }
                            }
                            Err(e) => {
                                if self.cancelled() {
                                    handled_stream = true;
                                } else {
                                    // Cai para o download completo caso o stream falhe.
                                    eprintln!("dj stream fallback: {e:#}");
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if self.cancelled() {
                            handled_stream = true;
                        } else {
                            eprintln!("dj resolve_stream_url fallback: {e:#}");
                        }
                    }
                }
            }

            if !handled_stream {
                self.set_status(format!("Baixando: {}", track.title));
                let path = match cached {
                    Some(p) if p.is_file() => Ok(p),
                    _ => download(&track.source, &self.cache, &|| self.cancelled()),
                };
                finished_naturally = match path {
                    Err(e) => {
                        if !self.cancelled() {
                            self.say(format!("⚠ Não consegui tocar \"{}\": {e:#}", track.title));
                        }
                        false
                    }
                    Ok(path) => {
                        self.set_status(String::new());
                        self.say(format!(
                            "🎶 Tocando agora: {} (pedida por {})",
                            track_line(&track),
                            track.requested_by
                        ));
                        if !crate::tools::ffmpeg_installed() {
                            self.prefetch_next();
                        }
                        let r = self.play_file(&path);
                        let natural = matches!(r, Ok(true));
                        if let Err(e) = r {
                            self.say(format!("⚠ Erro ao tocar \"{}\": {e:#}", track.title));
                        }
                        // Repetir música: reaproveita o arquivo.
                        let mut i = self.inner.lock();
                        if natural && i.loop_mode == LoopMode::Track {
                            let mut again = track.clone();
                            again.uid = rand::random();
                            i.prefetched.insert(again.uid, path);
                            i.queue.push_front(again);
                        } else {
                            let _ = std::fs::remove_file(&path);
                        }
                        natural
                    }
                };
            }
            {
                let mut i = self.inner.lock();
                if finished_naturally && i.loop_mode == LoopMode::Queue {
                    let mut again = track.clone();
                    again.uid = rand::random();
                    i.queue.push_back(again);
                }
                i.current = None;
                i.position = 0;
                i.status.clear();
                if i.stop {
                    for (_, p) in i.prefetched.drain() {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
            self.push_state();
        }
    }

    fn cancelled(&self) -> bool {
        let i = self.inner.lock();
        i.skip || i.stop || self.quit.load(Ordering::SeqCst)
    }

    fn prefetch_next(self: &Arc<Self>) {
        let next = {
            let mut i = self.inner.lock();
            let Some(t) = i.queue.front().cloned() else {
                return;
            };
            if i.prefetched.contains_key(&t.uid) || !i.prefetching.insert(t.uid) {
                return;
            }
            t
        };
        let bot = self.clone();
        std::thread::spawn(move || {
            let r = download(&next.source, &bot.cache, &|| {
                bot.quit.load(Ordering::SeqCst)
            });
            let mut i = bot.inner.lock();
            i.prefetching.remove(&next.uid);
            if let Ok(p) = r {
                if i.queue.iter().any(|t| t.uid == next.uid) {
                    i.prefetched.insert(next.uid, p);
                } else {
                    let _ = std::fs::remove_file(p);
                }
            }
        });
    }

    /// Toca um arquivo. Ok(true) = terminou sozinho; Ok(false) = pulado/parado.
    fn play_file(&self, path: &Path) -> Result<bool> {
        let mut dec = MusicDecoder::open(path)?;
        let mut enc = opus_pure::OpusEncoder::new(RATE as i32, 1, opus_pure::Application::Audio)
            .map_err(|e| anyhow!("opus: {e:?}"))?;
        enc.bitrate_bps = 128_000;
        let mut packet = vec![0u8; opus_pure::MAX_PACKET_BYTES];
        let mut frame = vec![0f32; FRAME];
        let mut seq: u16 = 0;
        let mut sent: u64 = 0;
        let mut next = Instant::now();
        let mut last_state = Instant::now();
        loop {
            if self.cancelled() {
                return Ok(false);
            }
            let (paused, volume) = {
                let i = self.inner.lock();
                (i.paused, i.volume)
            };
            if paused {
                std::thread::sleep(Duration::from_millis(30));
                next = Instant::now();
                continue;
            }
            let now = Instant::now();
            if now < next {
                std::thread::sleep((next - now).min(Duration::from_millis(10)));
                continue;
            }
            if now > next + Duration::from_millis(200) {
                next = now; // o PC travou: não manda uma rajada enorme
            }
            if !dec.frame(&mut frame)? {
                return Ok(true);
            }
            let gain = volume as f32 / 100.0 * 0.75;
            for x in frame.iter_mut() {
                *x = (*x * gain).clamp(-1.0, 1.0);
            }
            if let Ok(n) = enc.encode(&frame, FRAME, &mut packet) {
                let mut out = Vec::with_capacity(n + 2);
                out.extend_from_slice(&seq.to_le_bytes());
                out.extend_from_slice(&packet[..n]);
                (self.emit)(MusicEvent::Audio(out));
                seq = seq.wrapping_add(1);
            }
            sent += 1;
            next += Duration::from_millis(20);
            if last_state.elapsed() > Duration::from_secs(1) {
                last_state = Instant::now();
                self.inner.lock().position = (sent / 50) as u32;
                self.push_state();
            }
        }
    }

    /// Toca direto da URL via FFmpeg (streaming instantâneo com buffer de 1 s).
    /// Ok(true) = terminou sozinho; Ok(false) = pulado/parado.
    fn play_stream(&self, url: &str) -> Result<bool> {
        let mut cmd = crate::tools::ffmpeg_command()?;
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-reconnect",
            "1",
            "-reconnect_streamed",
            "1",
            "-reconnect_delay_max",
            "3",
            "-i",
            url,
            "-vn",
            "-f",
            "f32le",
            "-ar",
            "48000",
            "-ac",
            "1",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        let mut child = cmd.spawn().context("não consegui rodar o FFmpeg")?;
        let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("ffmpeg sem stdout"))?;

        // Buffer de até 50 quadros (1 segundo) absorve oscilações da rede sem travar skip/stop.
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<f32>>(50);
        let reader = std::thread::spawn(move || {
            let bytes_per_frame = FRAME * 4;
            let mut raw = vec![0u8; bytes_per_frame];
            loop {
                let mut got = 0usize;
                while got < bytes_per_frame {
                    match stdout.read(&mut raw[got..]) {
                        Ok(0) => {
                            if got >= 4 {
                                // Completa o último quadro parcial com silêncio.
                                raw[got..].fill(0);
                                let mut pcm = Vec::with_capacity(FRAME);
                                for ch in raw.chunks_exact(4) {
                                    pcm.push(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                                }
                                let _ = tx.send(pcm);
                            }
                            return;
                        }
                        Ok(n) => got += n,
                        Err(_) => return,
                    }
                }
                let mut pcm = Vec::with_capacity(FRAME);
                for ch in raw.chunks_exact(4) {
                    pcm.push(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                }
                if tx.send(pcm).is_err() {
                    return;
                }
            }
        });

        let mut enc = opus_pure::OpusEncoder::new(RATE as i32, 1, opus_pure::Application::Audio)
            .map_err(|e| anyhow!("opus: {e:?}"))?;
        enc.bitrate_bps = 128_000;
        let mut packet = vec![0u8; opus_pure::MAX_PACKET_BYTES];
        let mut seq: u16 = 0;
        let mut sent: u64 = 0;
        let mut next = Instant::now();
        let mut last_state = Instant::now();
        let start = Instant::now();

        let result = loop {
            if self.cancelled() {
                break Ok(false);
            }
            let (paused, volume) = {
                let i = self.inner.lock();
                (i.paused, i.volume)
            };
            if paused {
                std::thread::sleep(Duration::from_millis(30));
                next = Instant::now();
                continue;
            }
            let now = Instant::now();
            if now < next {
                std::thread::sleep((next - now).min(Duration::from_millis(10)));
                continue;
            }
            if now > next + Duration::from_millis(200) {
                next = now;
            }
            let mut frame = match rx.recv_timeout(Duration::from_millis(30)) {
                Ok(f) => f,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if sent == 0 && start.elapsed() > Duration::from_secs(15) {
                        break Err(anyhow!("stream demorou demais para responder"));
                    }
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    if sent == 0 {
                        break Err(anyhow!("stream encerrou sem áudio"));
                    }
                    break Ok(true);
                }
            };
            let gain = volume as f32 / 100.0 * 0.75;
            for x in frame.iter_mut() {
                *x = (*x * gain).clamp(-1.0, 1.0);
            }
            if let Ok(n) = enc.encode(&frame, FRAME, &mut packet) {
                let mut out = Vec::with_capacity(n + 2);
                out.extend_from_slice(&seq.to_le_bytes());
                out.extend_from_slice(&packet[..n]);
                (self.emit)(MusicEvent::Audio(out));
                seq = seq.wrapping_add(1);
            }
            sent += 1;
            next += Duration::from_millis(20);
            if last_state.elapsed() > Duration::from_secs(1) {
                last_state = Instant::now();
                self.inner.lock().position = (sent / 50) as u32;
                self.push_state();
            }
        };

        drop(rx);
        let _ = child.kill();
        let _ = child.wait();
        let _ = reader.join();
        result
    }
}

fn short(s: &str) -> String {
    let mut t: String = s.chars().take(60).collect();
    if s.chars().count() > 60 {
        t.push('…');
    }
    t
}

// ------------------------- yt-dlp -------------------------

fn ytdlp_json(args: &[&str]) -> Result<Value> {
    let mut cmd = crate::tools::ytdlp_command()?;
    cmd.args(args).stdin(Stdio::null());
    let out = cmd.output().context("não consegui rodar o yt-dlp")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err
            .lines()
            .rev()
            .find(|l| l.contains("ERROR"))
            .unwrap_or("erro desconhecido");
        bail!("{}", line.trim_start_matches("ERROR:").trim());
    }
    Ok(serde_json::from_slice(&out.stdout).context("resposta estranha do yt-dlp")?)
}

fn str_of(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string()
}

fn track_from(v: &Value, who: &str) -> Option<Track> {
    let title = str_of(v, &["title", "fulltitle"]);
    let mut source = str_of(v, &["webpage_url", "url"]);
    if source.is_empty() || !source.starts_with("http") {
        let id = str_of(v, &["id"]);
        if id.is_empty() {
            return None;
        }
        source = format!("https://www.youtube.com/watch?v={id}");
    }
    Some(Track {
        uid: rand::random(),
        title: if title.is_empty() {
            source.clone()
        } else {
            title
        },
        artist: str_of(v, &["artist", "channel", "uploader", "creator"]),
        duration: v.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0) as u32,
        source,
        requested_by: who.to_string(),
    })
}

fn is_playlist_url(u: &str) -> bool {
    u.contains("list=") && (u.contains("/playlist") || !u.contains("v="))
        || u.contains("/sets/")
        || u.contains("/album/")
}

/// Transforma o pedido em músicas. Devolve (nome da lista, músicas).
pub fn resolve(query: &str, who: &str) -> Result<(String, Vec<Track>)> {
    let q = query.trim();
    if let Some((kind, id)) = crate::spotify::parse_link(q) {
        let (name, list) = crate::spotify::fetch(kind, &id)?;
        let tracks = list
            .into_iter()
            .take(MAX_ADD)
            .map(|t| Track {
                uid: rand::random(),
                source: format!("ytsearch1:{} {} audio", t.artists, t.title),
                title: t.title,
                artist: t.artists,
                duration: (t.duration_ms / 1000) as u32,
                requested_by: who.to_string(),
            })
            .collect();
        return Ok((name, tracks));
    }
    if q.starts_with("http://") || q.starts_with("https://") {
        if is_playlist_url(q) {
            let max = MAX_ADD.to_string();
            let v = ytdlp_json(&["-J", "--flat-playlist", "--playlist-end", &max, "--", q])?;
            let name = str_of(&v, &["title"]);
            let tracks: Vec<Track> = v
                .get("entries")
                .and_then(|e| e.as_array())
                .map(|a| a.iter().filter_map(|e| track_from(e, who)).collect())
                .unwrap_or_default();
            if tracks.is_empty() {
                bail!("a playlist está vazia ou é privada");
            }
            return Ok((name, tracks));
        }
        let v = ytdlp_json(&["-J", "--no-playlist", "--", q])?;
        let item = v
            .get("entries")
            .and_then(|e| e.as_array())
            .and_then(|a| a.first())
            .unwrap_or(&v);
        let t = track_from(item, who).ok_or_else(|| anyhow!("não achei áudio nesse link"))?;
        return Ok((t.title.clone(), vec![t]));
    }
    // Texto livre: busca no YouTube.
    let search = format!("ytsearch1:{q}");
    let v = ytdlp_json(&["-J", "--flat-playlist", "--", &search])?;
    let t = v
        .get("entries")
        .and_then(|e| e.as_array())
        .and_then(|a| a.first())
        .and_then(|e| track_from(e, who))
        .ok_or_else(|| anyhow!("nenhum resultado no YouTube"))?;
    Ok((t.title.clone(), vec![t]))
}

/// Obtém a URL direta de áudio sem baixar o arquivo (para streaming via FFmpeg).
fn resolve_stream_url(source: &str, cancel: &dyn Fn() -> bool) -> Result<String> {
    let mut cmd = crate::tools::ytdlp_command()?;
    cmd.args([
        "-f",
        "bestaudio[ext=webm]/bestaudio[ext=m4a]/bestaudio",
        "--no-playlist",
        "--no-warnings",
        "-g",
        "--",
        source,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn().context("não consegui rodar o yt-dlp")?;
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out_t = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err_t = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let started = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if cancel() || started.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("cancelado");
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let out = out_t.join().unwrap_or_default();
    let err = err_t.join().unwrap_or_default();
    if !status.success() {
        let line = err
            .lines()
            .rev()
            .find(|l| l.contains("ERROR"))
            .unwrap_or("o yt-dlp falhou");
        bail!("{}", line.trim_start_matches("ERROR:").trim());
    }
    let url = out
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("http://") || l.starts_with("https://"))
        .map(str::to_string)
        .ok_or_else(|| anyhow!("yt-dlp não retornou URL de áudio"))?;
    Ok(url)
}

/// Baixa só o áudio. Pode ser cancelado (pular/parar) no meio.
pub fn download(source: &str, cache: &Path, cancel: &dyn Fn() -> bool) -> Result<PathBuf> {
    std::fs::create_dir_all(cache)?;
    let template = cache.join("%(id)s-%(epoch)s.%(ext)s");
    let mut cmd = crate::tools::ytdlp_command()?;
    cmd.args([
        "-f",
        AUDIO_FORMAT,
        "--no-playlist",
        "--no-progress",
        "--no-simulate",
        "--print",
        "after_move:filepath",
        "-o",
    ])
    .arg(&template)
    .arg("--")
    .arg(source)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn().context("não consegui rodar o yt-dlp")?;
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out_t = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err_t = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let started = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if cancel() || started.elapsed() > Duration::from_secs(600) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("cancelado");
        }
        std::thread::sleep(Duration::from_millis(60));
    };
    let out = out_t.join().unwrap_or_default();
    let err = err_t.join().unwrap_or_default();
    if !status.success() {
        let line = err
            .lines()
            .rev()
            .find(|l| l.contains("ERROR"))
            .unwrap_or("o yt-dlp falhou");
        bail!("{}", line.trim_start_matches("ERROR:").trim());
    }
    let path = out
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(PathBuf::from);
    match path {
        Some(p) if p.is_file() => Ok(p),
        _ => bail!("o yt-dlp não devolveu o arquivo"),
    }
}

// ------------------------- decodificação -------------------------

enum Codec {
    Sym(Box<dyn symphonia::core::codecs::Decoder>),
    Opus(opus_pure::OpusDecoder, usize),
}

pub struct MusicDecoder {
    format: Box<dyn symphonia::core::formats::FormatReader>,
    track_id: u32,
    codec: Codec,
    resampler: Resampler,
    rate: u32,
    buf: VecDeque<f32>,
    eof: bool,
    mono: Vec<f32>,
    opus_buf: Vec<f32>,
}

impl MusicDecoder {
    pub fn open(path: &Path) -> Result<Self> {
        use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL, CODEC_TYPE_OPUS};
        use symphonia::core::formats::FormatOptions;
        use symphonia::core::io::MediaSourceStream;
        use symphonia::core::meta::MetadataOptions;
        use symphonia::core::probe::Hint;

        let file = std::fs::File::open(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| anyhow!("formato de áudio não reconhecido: {e}"))?;
        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| anyhow!("arquivo sem trilha de áudio"))?;
        let track_id = track.id;
        let params = track.codec_params.clone();
        let (codec, rate) = if params.codec == CODEC_TYPE_OPUS {
            let ch = params.channels.map(|c| c.count()).unwrap_or(2).clamp(1, 2);
            let d = opus_pure::OpusDecoder::new(48000, ch).map_err(|e| anyhow!("opus: {e:?}"))?;
            (Codec::Opus(d, ch), 48000)
        } else {
            let d = symphonia::default::get_codecs()
                .make(&params, &DecoderOptions::default())
                .map_err(|e| anyhow!("codec não suportado: {e}"))?;
            (Codec::Sym(d), params.sample_rate.unwrap_or(48000))
        };
        Ok(Self {
            format,
            track_id,
            codec,
            resampler: Resampler::new(rate, RATE),
            rate,
            buf: VecDeque::new(),
            eof: false,
            mono: Vec::new(),
            opus_buf: vec![0f32; 5760 * 2],
        })
    }

    fn decode_next(&mut self) -> Result<()> {
        use symphonia::core::audio::SampleBuffer;
        use symphonia::core::errors::Error as E;
        let packet = match self.format.next_packet() {
            Ok(p) => p,
            Err(E::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                self.eof = true;
                return Ok(());
            }
            Err(E::ResetRequired) => {
                self.eof = true;
                return Ok(());
            }
            Err(e) => return Err(anyhow!("erro lendo o áudio: {e}")),
        };
        if packet.track_id() != self.track_id {
            return Ok(());
        }
        self.mono.clear();
        match &mut self.codec {
            Codec::Opus(d, ch) => {
                let ch = *ch;
                if let Ok(n) = d.decode(&packet.data, 5760, &mut self.opus_buf) {
                    for f in self.opus_buf[..n * ch].chunks(ch) {
                        self.mono.push(f.iter().sum::<f32>() / ch as f32);
                    }
                }
            }
            Codec::Sym(d) => match d.decode(&packet) {
                Ok(audio) => {
                    let spec = *audio.spec();
                    let ch = spec.channels.count().max(1);
                    if spec.rate != self.rate {
                        self.rate = spec.rate;
                        self.resampler = Resampler::new(spec.rate, RATE);
                    }
                    let mut sb = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
                    sb.copy_interleaved_ref(audio);
                    for f in sb.samples().chunks(ch) {
                        self.mono.push(f.iter().sum::<f32>() / ch as f32);
                    }
                }
                Err(E::DecodeError(_)) => {}
                Err(e) => return Err(anyhow!("erro decodificando: {e}")),
            },
        }
        let mono = std::mem::take(&mut self.mono);
        self.resampler.process(&mono, &mut self.buf);
        self.mono = mono;
        Ok(())
    }

    /// Preenche um quadro de 20 ms (48 kHz mono). false = acabou.
    pub fn frame(&mut self, out: &mut [f32]) -> Result<bool> {
        while self.buf.len() < out.len() && !self.eof {
            self.decode_next()?;
        }
        if self.buf.is_empty() {
            return Ok(false);
        }
        for x in out.iter_mut() {
            *x = self.buf.pop_front().unwrap_or(0.0);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        assert_eq!(
            parse_command("/tocar lofi pra estudar"),
            Some(MusicCmd::Play("lofi pra estudar".into()))
        );
        assert_eq!(
            parse_command("/p https://youtu.be/x"),
            Some(MusicCmd::Play("https://youtu.be/x".into()))
        );
        assert_eq!(parse_command("/pular"), Some(MusicCmd::Skip));
        assert_eq!(parse_command("/volume 80%"), Some(MusicCmd::Volume(80)));
        assert_eq!(parse_command("/remover 3"), Some(MusicCmd::Remove(2)));
        assert_eq!(
            parse_command("/repetir musica"),
            Some(MusicCmd::Loop(LoopMode::Track))
        );
        assert_eq!(parse_command("/remover 0"), None);
        assert_eq!(parse_command("/shrug"), None);
        assert_eq!(parse_command("oi /tocar"), None);
    }

    #[test]
    fn playlist_detection() {
        assert!(is_playlist_url(
            "https://www.youtube.com/playlist?list=PL123"
        ));
        assert!(!is_playlist_url(
            "https://www.youtube.com/watch?v=abc&list=PL123"
        ));
        assert!(!is_playlist_url("https://youtu.be/abc"));
    }

    /// Gera arquivos de teste com ffmpeg (se existir) e decodifica.
    #[test]
    fn decodes_m4a_and_webm() {
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            eprintln!("ffmpeg ausente: teste pulado");
            return;
        }
        let dir = std::env::temp_dir().join(format!("covil-dec-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, args) in [
            ("a.m4a", vec!["-c:a", "aac", "-b:a", "128k"]),
            ("a.webm", vec!["-c:a", "libopus", "-b:a", "128k"]),
            ("a.mp3", vec!["-c:a", "libmp3lame"]),
        ] {
            let p = dir.join(name);
            let st = std::process::Command::new("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=3:sample_rate=44100",
                    "-ac",
                    "2",
                ])
                .args(&args)
                .arg(&p)
                .status()
                .unwrap();
            if !st.success() {
                eprintln!("ffmpeg não gerou {name}");
                continue;
            }
            let mut d = MusicDecoder::open(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut f = vec![0f32; FRAME];
            let mut frames = 0;
            let mut energy = 0.0;
            while d.frame(&mut f).unwrap() {
                frames += 1;
                energy += f.iter().map(|x| x * x).sum::<f32>();
            }
            // 3 s = 150 quadros de 20 ms (com folga de codec)
            assert!((140..=160).contains(&frames), "{name}: {frames} quadros");
            assert!(energy > 100.0, "{name}: silêncio");
        }
        std::fs::remove_dir_all(dir).ok();
    }
}
