//! Estado do aplicativo e lógica (a parte visual fica em `views.rs`).

use crate::account::{self, HostedRoom, SavedInvite, Vault};
use crate::client::{self, ClientHandle, NetCommand, NetEvent, Repaint, Transfer, VoicePacket};
use crate::host::HostHandle;
use crate::invite::Invite;
use crate::piik::Piik;
use crate::protocol::*;
use crate::voice::{AudioCmd, VoiceEngine};
use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, TextureHandle};
use parking_lot::Mutex;
use rand::RngCore;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Source {
    /// Covil hospedado por mim (chave = hex do segredo).
    Hosted(String),
    /// Convite salvo (índice em vault.invites).
    Invite(usize),
}

#[derive(PartialEq)]
pub enum ConnState {
    Connecting(String),
    Connected,
    Failed(String),
}

pub struct Conn {
    pub handle: ClientHandle,
    pub source: Source,
    pub state: ConnState,
    pub my_id: u32,
    pub room_name: String,
    pub fingerprint: String,
    pub members: BTreeMap<u32, MemberInfo>,
    pub messages: Vec<ChatMessage>,
    pub emojis: BTreeMap<String, CustomEmoji>,
    pub typing: HashMap<u32, Instant>,
    pub in_voice: bool,
    pub muted: bool,
    pub deafened: bool,
    pub music: MusicState,
}

impl Conn {
    pub fn me(&self) -> Option<&MemberInfo> {
        self.members.get(&self.my_id)
    }
    pub fn am_host(&self) -> bool {
        self.me().is_some_and(|m| m.is_host)
    }
    pub fn member_by_key(&self, key: &UserKey) -> Option<&MemberInfo> {
        self.members.values().find(|m| &m.key == key)
    }
}

pub struct RunningHost {
    pub handle: HostHandle,
    pub room: Arc<Mutex<HostedRoom>>,
}

#[derive(PartialEq, Clone, Copy)]
pub enum SettingsTab {
    Profile,
    Appearance,
    Voice,
    Soundboard,
    Stream,
    Music,
    Account,
}

pub enum Modal {
    None,
    CreateRoom {
        name: String,
        history: bool,
    },
    Join {
        name: String,
        code: String,
        error: String,
    },
    Invite {
        key: String,
    },
    Settings,
    Profile {
        id: u32,
    },
    Emojis {
        name: String,
        error: String,
    },
    ConfirmDeleteRoom {
        key: String,
    },
    Music,
    Guide {
        page: usize,
    },
    /// Seletor de tela/janela do Covil (no lugar do seletor do Piik).
    SharePicker,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StageFocus {
    Mine,
    Watch(String),
}

pub enum LoginStep {
    Pick,
    Unlock {
        path: PathBuf,
        name: String,
        password: String,
        error: String,
    },
    Create {
        name: String,
        password: String,
        confirm: String,
        error: String,
    },
}

pub struct Toast {
    pub text: String,
    pub at: Instant,
}

pub struct App {
    pub rt: tokio::runtime::Runtime,
    pub repaint: Repaint,
    pub ctx: egui::Context,

    // conta
    pub vault: Option<Vault>,
    pub password: Option<String>,
    pub account_path: PathBuf,
    pub login: LoginStep,
    pub dirty: bool,
    pub last_save: Instant,
    pub saving: Arc<Mutex<bool>>,

    // rede
    pub net_tx: Sender<NetEvent>,
    pub net_rx: Receiver<NetEvent>,
    pub voice_pkt_tx: Sender<VoicePacket>,
    pub voice: Option<VoiceEngine>,
    pub voice_pkt_rx: Receiver<VoicePacket>,
    pub conn: Option<Conn>,
    pub hosts: HashMap<String, RunningHost>,
    pub host_tx: Sender<(String, Result<HostHandle, String>)>,
    pub host_rx: Receiver<(String, Result<HostHandle, String>)>,
    pub pick_files_tx: Sender<Vec<PathBuf>>,
    pub pick_files_rx: Receiver<Vec<PathBuf>>,
    pub starting_hosts: Vec<String>,

    // interface
    pub tex: Textures,
    pub composer: String,
    pub reply_to: Option<u64>,
    pub editing: Option<(u64, String)>,
    pub transfers: BTreeMap<u64, Transfer>,
    pub downloaded: HashMap<u64, PathBuf>,
    pub modal: Modal,
    pub settings_tab: SettingsTab,
    pub profile_draft: Option<Profile>,
    pub new_password: (String, String),
    pub toasts: Vec<Toast>,
    pub last_typing: Instant,
    pub devices: (Vec<String>, Vec<String>),
    pub piik: Piik,
    pub web: crate::piik::WebWindows,
    pub piik_auto_opened: bool,
    pub piik_last_posted: Option<String>,
    pub stage_host: Option<crate::stage::StageView>,
    pub stage_watch: Option<crate::stage::StageView>,
    pub stage_req: Vec<(crate::webwin::Kind, String)>,
    pub stage_focus: Option<StageFocus>,
    pub share_pending: bool,
    pub share_sources: Option<crate::stage::Sources>,
    pub stage_frac: f32,
    pub stage_full: bool,
    pub watch_volume: f32,
    pub stage_rect_host: Option<egui::Rect>,
    pub stage_rect_watch: Option<egui::Rect>,
    pub piik_mode: crate::piik::Mode,
    pub piik_lan: Option<String>,
    pub piik_post_link: String,
    pub piik_post_title: String,
    pub music_input: String,
    pub tools_install: Arc<Mutex<crate::tools::InstallState>>,
    pub applied_theme: Option<crate::theme::Theme>,
    pub sidebar_members: bool,
    pub last_autosave_hosts: Instant,
    pub focused: bool,
}

pub fn icon() -> egui::IconData {
    // Ícone gerado em código: uma "toca" cor de brasa com olhos brilhando.
    let s = 64u32;
    let mut rgba = vec![0u8; (s * s * 4) as usize];
    for y in 0..s {
        for x in 0..s {
            let (fx, fy) = (x as f32 - 31.5, y as f32 - 31.5);
            let d = (fx * fx + fy * fy).sqrt();
            let i = ((y * s + x) * 4) as usize;
            let mut c = [0u8, 0, 0, 0];
            if d < 30.0 {
                c = [255, 112, 67, 255];
            }
            // entrada da toca
            let ex = fx / 18.0;
            let ey = (fy - 8.0) / 16.0;
            if ex * ex + ey * ey < 1.0 && fy > -8.0 {
                c = [22, 14, 16, 255];
            }
            for ox in [-7.0f32, 7.0] {
                let (dx, dy) = (fx - ox, fy - 6.0);
                if dx * dx + dy * dy < 9.0 {
                    c = [255, 210, 60, 255];
                }
            }
            rgba[i..i + 4].copy_from_slice(&c);
        }
    }
    egui::IconData {
        rgba,
        width: s,
        height: s,
    }
}

pub struct Textures {
    pub ctx: egui::Context,
    pub map: HashMap<u64, Option<TextureHandle>>,
}

impl Textures {
    pub fn get(&mut self, bytes: &[u8]) -> Option<TextureHandle> {
        let h = hash_bytes(bytes);
        if let Some(t) = self.map.get(&h) {
            return t.clone();
        }
        let tex = image::load_from_memory(bytes).ok().map(|img| {
            let img = img.to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            self.ctx
                .load_texture(format!("img-{h}"), ci, egui::TextureOptions::LINEAR)
        });
        if self.map.len() > 600 {
            self.map.clear();
        }
        self.map.insert(h, tex.clone());
        tex
    }
}

pub fn hash_bytes(b: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

pub fn room_key(r: &HostedRoom) -> String {
    hex::encode(r.secret)
}

pub fn open_url(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

pub fn open_folder(path: &std::path::Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer")
            .arg("/select,")
            .arg(path)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
}

pub fn human_size(n: u64) -> String {
    let n = n as f64;
    if n < 1024.0 {
        format!("{n} B")
    } else if n < 1024.0 * 1024.0 {
        format!("{:.1} KB", n / 1024.0)
    } else if n < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", n / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB", n / 1024.0 / 1024.0 / 1024.0)
    }
}

/// Redimensiona uma imagem escolhida para PNG (avatar/banner/emoji).
pub fn image_to_png(path: &std::path::Path, w: u32, h: u32, crop: bool) -> Result<Vec<u8>, String> {
    let img = image::open(path).map_err(|e| format!("imagem inválida: {e}"))?;
    let img = if crop {
        img.resize_to_fill(w, h, image::imageops::FilterType::Lanczos3)
    } else {
        img.thumbnail(w, h)
    };
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        crate::theme::install_fonts(&cc.egui_ctx);
        crate::theme::Theme::default().apply(&cc.egui_ctx);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("covil-rede")
            .build()
            .expect("tokio");
        let ctx = cc.egui_ctx.clone();
        let c2 = ctx.clone();
        let repaint: Repaint = Arc::new(move || c2.request_repaint());
        let (net_tx, net_rx) = crossbeam_channel::unbounded();
        let (voice_pkt_tx, voice_pkt_rx) = crossbeam_channel::bounded(512);
        let (host_tx, host_rx) = crossbeam_channel::unbounded();
        let (pick_files_tx, pick_files_rx) = crossbeam_channel::unbounded();
        let accounts = account::list_accounts();
        let login = if accounts.is_empty() {
            LoginStep::Create {
                name: String::new(),
                password: String::new(),
                confirm: String::new(),
                error: String::new(),
            }
        } else {
            LoginStep::Pick
        };
        Self {
            rt,
            repaint,
            ctx,
            vault: None,
            password: None,
            account_path: PathBuf::new(),
            login,
            dirty: false,
            last_save: Instant::now(),
            saving: Arc::new(Mutex::new(false)),
            net_tx,
            net_rx,
            voice_pkt_tx,
            voice: None,
            voice_pkt_rx,
            conn: None,
            hosts: HashMap::new(),
            host_tx,
            host_rx,
            pick_files_tx,
            pick_files_rx,
            starting_hosts: Vec::new(),
            tex: Textures {
                ctx: cc.egui_ctx.clone(),
                map: HashMap::new(),
            },
            composer: String::new(),
            reply_to: None,
            editing: None,
            transfers: BTreeMap::new(),
            downloaded: HashMap::new(),
            modal: Modal::None,
            settings_tab: SettingsTab::Profile,
            profile_draft: None,
            new_password: (String::new(), String::new()),
            toasts: Vec::new(),
            last_typing: Instant::now(),
            devices: (Vec::new(), Vec::new()),
            piik: Piik::new(),
            web: Default::default(),
            piik_auto_opened: false,
            piik_last_posted: None,
            stage_host: None,
            stage_watch: None,
            stage_req: Vec::new(),
            stage_focus: None,
            share_pending: false,
            share_sources: None,
            stage_frac: 0.56,
            stage_full: false,
            watch_volume: 1.0,
            stage_rect_host: None,
            stage_rect_watch: None,
            piik_mode: if std::env::var_os("COVIL_PIIK_LOCAL").is_some() {
                crate::piik::Mode::Local
            } else {
                crate::piik::Mode::PublicLink
            },
            piik_lan: None,
            piik_post_link: String::new(),
            piik_post_title: String::new(),
            music_input: String::new(),
            tools_install: Arc::new(Mutex::new(crate::tools::InstallState::default())),
            applied_theme: None,
            sidebar_members: true,
            last_autosave_hosts: Instant::now(),
            focused: true,
        }
    }

    pub fn toast(&mut self, t: impl Into<String>) {
        self.toasts.push(Toast {
            text: t.into(),
            at: Instant::now(),
        });
    }

    // ---------------- conta ----------------

    pub fn login_done(&mut self, mut vault: Vault, password: Option<String>, path: PathBuf) {
        // Interface nova: quem estava no tema padrão antigo ganha a Brasa.
        if vault.ui_v < 2 {
            if vault.theme.preset == "Meia-noite" {
                let old = vault.theme.clone();
                vault.theme = crate::theme::Theme {
                    ui_scale: old.ui_scale,
                    compact_messages: old.compact_messages,
                    show_avatars: old.show_avatars,
                    time_24h: old.time_24h,
                    ..crate::theme::Theme::default()
                };
            }
            vault.ui_v = 2;
            self.dirty = true;
        }
        let audio = vault.audio.clone();
        self.voice = Some(VoiceEngine::spawn(self.voice_pkt_rx.clone(), audio));
        self.vault = Some(vault);
        self.password = password;
        self.account_path = path;
        self.devices = crate::voice::list_devices();
        if !self.vault.as_ref().unwrap().seen_guide {
            self.modal = Modal::Guide { page: 0 };
        }
        // Reabre automaticamente os Covis que eu hospedo.
        let keys: Vec<String> = self
            .vault
            .as_ref()
            .unwrap()
            .rooms
            .iter()
            .map(room_key)
            .collect();
        for k in keys {
            self.start_host(&k);
        }
    }

    pub fn logout(&mut self) {
        self.save_now(true);
        self.disconnect();
        for (_, h) in self.hosts.drain() {
            h.handle.stop();
        }
        self.web.close_all();
        self.piik.stop();
        self.voice = None;
        self.vault = None;
        self.password = None;
        self.modal = Modal::None;
        self.login = LoginStep::Pick;
    }

    fn sync_hosts_into_vault(&mut self) {
        let Some(v) = self.vault.as_mut() else { return };
        for r in v.rooms.iter_mut() {
            if let Some(h) = self.hosts.get(&room_key(r)) {
                let live = h.room.lock();
                r.history = live.history.clone();
                r.emojis = live.emojis.clone();
                r.next_msg_id = live.next_msg_id;
                r.banned = live.banned.clone();
                r.secret = live.secret;
            }
        }
    }

    pub fn save_now(&mut self, blocking: bool) {
        self.sync_hosts_into_vault();
        let Some(v) = self.vault.clone() else { return };
        let pw = self.password.clone();
        let path = self.account_path.clone();
        self.dirty = false;
        self.last_save = Instant::now();
        if blocking {
            if let Err(e) = account::save(&v, pw.as_deref(), &path) {
                self.toast(format!("Erro ao salvar a conta: {e:#}"));
            }
            return;
        }
        let saving = self.saving.clone();
        if *saving.lock() {
            self.dirty = true;
            return;
        }
        *saving.lock() = true;
        std::thread::spawn(move || {
            if let Err(e) = account::save(&v, pw.as_deref(), &path) {
                eprintln!("erro ao salvar: {e:#}");
            }
            *saving.lock() = false;
        });
    }

    // ---------------- hospedar ----------------

    pub fn create_room(&mut self, name: String, history: bool) -> Result<(), String> {
        let mut secret = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut secret);
        let room = HostedRoom {
            name: name.trim().chars().take(40).collect(),
            net_secret: crate::invite::new_secret(),
            secret,
            history: Vec::new(),
            emojis: Vec::new(),
            next_msg_id: 1,
            keep_history: history,
            banned: Vec::new(),
        };
        let key = room_key(&room);
        self.vault.as_mut().unwrap().rooms.push(room);
        self.save_now(false);
        self.start_host(&key);
        Ok(())
    }

    pub fn start_host(&mut self, key: &str) {
        if self.hosts.contains_key(key) || self.starting_hosts.iter().any(|k| k == key) {
            return;
        }
        let Some(v) = self.vault.as_ref() else { return };
        let Some(room) = v.rooms.iter().find(|r| room_key(r) == key).cloned() else {
            return;
        };
        let me = v.public_key();
        let files = account::data_dir()
            .join("arquivos-hospedados")
            .join(&key[..12]);
        let tx = self.host_tx.clone();
        let rp = self.repaint.clone();
        let k = key.to_string();
        self.starting_hosts.push(k.clone());
        self.rt.spawn(async move {
            let r = crate::host::start(Arc::new(Mutex::new(room)), me, files)
                .await
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send((k, r));
            rp();
        });
    }

    pub fn stop_host(&mut self, key: &str) {
        self.sync_hosts_into_vault();
        if let Some(h) = self.hosts.remove(key) {
            h.handle.stop();
        }
        if matches!(&self.conn, Some(c) if c.source == Source::Hosted(key.to_string())) {
            self.disconnect();
        }
    }

    pub fn delete_room(&mut self, key: &str) {
        self.stop_host(key);
        if let Some(v) = self.vault.as_mut() {
            v.rooms.retain(|r| room_key(r) != key);
        }
        self.save_now(false);
    }

    /// Convite do Covil + se ele está alcançável pela internet.
    pub fn host_invite(&self, key: &str) -> Option<(Invite, bool)> {
        let h = self.hosts.get(key)?;
        let room = h.room.lock();
        let addr = h.handle.addr();
        Some((
            Invite::from_endpoint(&room.name, &addr, room.secret),
            h.handle.online(),
        ))
    }

    pub fn revoke_invite(&mut self, key: &str) -> String {
        let mut secret = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut secret);
        if let Some(h) = self.hosts.get(key) {
            h.room.lock().secret = secret;
        }
        let new_key = hex::encode(secret);
        if let Some(v) = self.vault.as_mut() {
            for r in v.rooms.iter_mut() {
                if room_key(r) == key {
                    r.secret = secret;
                }
            }
        }
        if let Some(h) = self.hosts.remove(key) {
            self.hosts.insert(new_key.clone(), h);
        }
        if let Some(c) = self.conn.as_mut() {
            if c.source == Source::Hosted(key.to_string()) {
                c.source = Source::Hosted(new_key.clone());
            }
        }
        self.save_now(false);
        self.toast("Convite antigo revogado. Quem já está dentro continua; envie o novo convite.");
        new_key
    }

    // ---------------- conectar ----------------

    pub fn connect_source(&mut self, source: Source) {
        let Some(v) = self.vault.as_ref() else { return };
        let invite = match &source {
            Source::Hosted(key) => {
                let Some(h) = self.hosts.get(key) else {
                    self.start_host(key);
                    self.toast("Abrindo o seu Covil… tente de novo em instantes.");
                    return;
                };
                let r = h.room.lock();
                let addr = h.handle.addr();
                let mut inv = Invite::from_endpoint(&r.name, &addr, r.secret);
                // Para entrar no próprio Covil, o caminho local basta.
                let mut local: Vec<String> = h
                    .handle
                    .endpoint
                    .bound_sockets()
                    .iter()
                    .filter(|a| a.is_ipv4())
                    .map(|a| format!("127.0.0.1:{}", a.port()))
                    .collect();
                local.extend(inv.addrs.drain(..));
                inv.addrs = local;
                inv
            }
            Source::Invite(i) => match v.invites.get(*i).map(|s| Invite::decode(&s.invite)) {
                Some(Ok(inv)) => inv,
                _ => {
                    self.toast("Convite inválido.");
                    return;
                }
            },
        };
        let (sk, profile) = (v.signing_key(), v.profile.clone());
        self.disconnect();
        let handle = client::connect(
            self.rt.handle(),
            invite.clone(),
            sk,
            profile,
            self.net_tx.clone(),
            self.voice_pkt_tx.clone(),
            self.repaint.clone(),
        );
        self.conn = Some(Conn {
            handle,
            source,
            state: ConnState::Connecting(format!("Conectando em {}…", invite.room_name)),
            my_id: 0,
            room_name: invite.room_name.clone(),
            fingerprint: invite.fingerprint(),
            members: BTreeMap::new(),
            messages: Vec::new(),
            emojis: BTreeMap::new(),
            typing: HashMap::new(),
            in_voice: false,
            muted: false,
            deafened: false,
            music: MusicState::default(),
        });
    }

    pub fn disconnect(&mut self) {
        if self.piik.is_running() || self.stage_host.is_some() {
            self.stop_stream();
        }
        self.close_watch();
        self.stage_focus = None;
        self.stage_full = false;
        if let Some(c) = self.conn.take() {
            let _ = c.handle.cmd.send(NetCommand::Disconnect);
        }
        if let Some(v) = &self.voice {
            v.send(AudioCmd::Stop);
        }
        self.reply_to = None;
        self.editing = None;
    }

    pub fn join_invite(&mut self, name: String, code: String) -> Result<(), String> {
        let inv = Invite::decode(&code).map_err(|e| e.to_string())?;
        let v = self.vault.as_mut().unwrap();
        let name = if name.trim().is_empty() {
            inv.room_name.clone()
        } else {
            name.trim().to_string()
        };
        let idx = if let Some(i) = v.invites.iter().position(|s| {
            Invite::decode(&s.invite)
                .ok()
                .is_some_and(|o| o.host_id == inv.host_id)
        }) {
            v.invites[i] = SavedInvite {
                name,
                invite: inv.encode(),
            };
            i
        } else {
            v.invites.push(SavedInvite {
                name,
                invite: inv.encode(),
            });
            v.invites.len() - 1
        };
        self.save_now(false);
        self.connect_source(Source::Invite(idx));
        Ok(())
    }

    pub fn remove_invite(&mut self, idx: usize) {
        if matches!(&self.conn, Some(c) if c.source == Source::Invite(idx)) {
            self.disconnect();
        }
        if let Some(v) = self.vault.as_mut() {
            if idx < v.invites.len() {
                v.invites.remove(idx);
            }
        }
        if let Some(c) = self.conn.as_mut() {
            if let Source::Invite(i) = &mut c.source {
                if *i > idx {
                    *i -= 1;
                }
            }
        }
        self.save_now(false);
    }

    pub fn send(&self, m: ClientMsg) {
        if let Some(c) = &self.conn {
            c.handle.send(m);
        }
    }

    // ---------------- voz ----------------

    pub fn join_voice(&mut self) {
        let Some(c) = self.conn.as_mut() else { return };
        if c.state != ConnState::Connected {
            return;
        }
        c.in_voice = true;
        let (m, d) = (c.muted, c.deafened);
        let net = c.handle.voice.clone();
        if let Some(v) = &self.voice {
            v.send(AudioCmd::Start { net });
            v.send(AudioCmd::Muted(m));
            v.send(AudioCmd::Deafened(d));
        }
        self.push_user_volumes();
        self.send(ClientMsg::VoiceState {
            in_voice: true,
            muted: m,
            deafened: d,
        });
    }

    pub fn leave_voice(&mut self) {
        let Some(c) = self.conn.as_mut() else { return };
        c.in_voice = false;
        let (m, d) = (c.muted, c.deafened);
        if let Some(v) = &self.voice {
            v.send(AudioCmd::Stop);
        }
        self.send(ClientMsg::VoiceState {
            in_voice: false,
            muted: m,
            deafened: d,
        });
    }

    pub fn set_mute(&mut self, muted: bool, deafened: bool) {
        let Some(c) = self.conn.as_mut() else { return };
        c.muted = muted || deafened;
        c.deafened = deafened;
        let (iv, m, d) = (c.in_voice, c.muted, c.deafened);
        if let Some(v) = &self.voice {
            v.send(AudioCmd::Muted(m));
            v.send(AudioCmd::Deafened(d));
        }
        self.send(ClientMsg::VoiceState {
            in_voice: iv,
            muted: m,
            deafened: d,
        });
    }

    pub fn push_user_volumes(&self) {
        let (Some(c), Some(v), Some(vault)) = (&self.conn, &self.voice, &self.vault) else {
            return;
        };
        for m in c.members.values() {
            v.send(AudioCmd::UserVolume(m.id, vault.user_volume(&m.key)));
        }
        v.send(AudioCmd::UserVolume(BOT_ID, vault.music_volume));
    }

    pub fn push_audio_settings(&self) {
        if let (Some(v), Some(vault)) = (&self.voice, &self.vault) {
            v.send(AudioCmd::Settings(vault.audio.clone()));
        }
    }

    // ---------------- eventos ----------------

    pub fn poll(&mut self) {
        while let Ok(files) = self.pick_files_rx.try_recv() {
            if !files.is_empty() {
                self.upload_files(files);
            }
        }
        while let Ok((key, r)) = self.host_rx.try_recv() {
            self.starting_hosts.retain(|k| k != &key);
            match r {
                Ok(handle) => {
                    let room = handle.room.clone();
                    self.hosts.insert(key.clone(), RunningHost { handle, room });
                    if self.conn.is_none() {
                        self.connect_source(Source::Hosted(key));
                    }
                }
                Err(e) => self.toast(format!("Não consegui abrir o Covil: {e}")),
            }
        }

        self.poll_stream();

        let mut attention = false;
        while let Ok(ev) = self.net_rx.try_recv() {
            match ev {
                NetEvent::Status(s) => {
                    if let Some(c) = self.conn.as_mut() {
                        if let ConnState::Connecting(_) = c.state {
                            c.state = ConnState::Connecting(s);
                            continue;
                        }
                    }
                    self.toast(s);
                }
                NetEvent::Connected {
                    your_id,
                    room_name,
                    members,
                    history,
                    emojis,
                    fingerprint,
                } => {
                    if let Some(c) = self.conn.as_mut() {
                        c.state = ConnState::Connected;
                        c.my_id = your_id;
                        c.room_name = room_name;
                        c.fingerprint = fingerprint;
                        c.members = members.into_iter().map(|m| (m.id, m)).collect();
                        c.messages = history;
                        c.emojis = emojis.into_iter().map(|e| (e.name.clone(), e)).collect();
                    }
                }
                NetEvent::Disconnected(reason) => {
                    if let Some(c) = self.conn.as_mut() {
                        c.state = ConnState::Failed(reason);
                        c.in_voice = false;
                    }
                    if let Some(v) = &self.voice {
                        v.send(AudioCmd::Stop);
                    }
                }
                NetEvent::Transfer(t) => {
                    if t.finished && t.error.is_none() && !t.upload {
                        if let Some(p) = &t.path {
                            self.downloaded.insert(t.key, p.clone());
                            self.toast(format!("Download concluído: {}", t.name));
                        }
                    }
                    if let Some(e) = &t.error {
                        self.toast(format!("{}: {e}", t.name));
                    }
                    if t.finished {
                        self.transfers.remove(&t.key);
                    } else {
                        self.transfers.insert(t.key, t);
                    }
                }
                NetEvent::Server(msg) => attention |= self.on_server(msg),
            }
        }
        if attention && !self.focused {
            self.ctx
                .send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
        }

        self.toasts
            .retain(|t| t.at.elapsed() < Duration::from_secs(6));
        if let Some(c) = self.conn.as_mut() {
            c.typing.retain(|_, t| t.elapsed() < Duration::from_secs(5));
        }

        // salvamento automático
        if !self.hosts.is_empty() && self.last_autosave_hosts.elapsed() > Duration::from_secs(60) {
            self.last_autosave_hosts = Instant::now();
            self.dirty = true;
        }
        if self.dirty && self.last_save.elapsed() > Duration::from_secs(3) {
            self.save_now(false);
        }
    }

    fn on_server(&mut self, msg: ServerMsg) -> bool {
        let my_key = self.vault.as_ref().map(|v| v.public_key());
        let Some(c) = self.conn.as_mut() else {
            return false;
        };
        let mut attention = false;
        match msg {
            ServerMsg::MemberJoined(m) => {
                let id = m.id;
                let key = m.key;
                c.members.insert(m.id, m);
                if let (Some(v), Some(vault)) = (&self.voice, &self.vault) {
                    v.send(AudioCmd::UserVolume(id, vault.user_volume(&key)));
                }
            }
            ServerMsg::MemberUpdated(m) => {
                c.members.insert(m.id, m);
            }
            ServerMsg::MemberLeft { id } => {
                c.members.remove(&id);
            }
            ServerMsg::Message(m) => {
                attention = Some(m.author_key) != my_key;
                if let Some(author) = c.members.values().find(|x| x.key == m.author_key) {
                    let id = author.id;
                    c.typing.remove(&id);
                }
                c.messages.push(m);
                if c.messages.len() > 3000 {
                    c.messages.drain(..500);
                }
            }
            ServerMsg::MessageEdited { id, text } => {
                if let Some(m) = c.messages.iter_mut().find(|m| m.id == id) {
                    m.text = text;
                    m.edited = true;
                }
            }
            ServerMsg::MessageDeleted { id } => c.messages.retain(|m| m.id != id),
            ServerMsg::Reactions { id, reactions } => {
                if let Some(m) = c.messages.iter_mut().find(|m| m.id == id) {
                    m.reactions = reactions;
                }
            }
            ServerMsg::Typing { id } => {
                c.typing.insert(id, Instant::now());
            }
            ServerMsg::EmojiAdded(e) => {
                c.emojis.insert(e.name.clone(), e);
            }
            ServerMsg::EmojiRemoved { name } => {
                c.emojis.remove(&name);
            }
            ServerMsg::Pong | ServerMsg::Challenge { .. } | ServerMsg::Welcome { .. } => {}
            ServerMsg::Rejected { reason } => c.state = ConnState::Failed(reason),
            ServerMsg::Kicked => c.state = ConnState::Failed("Você foi removido do Covil.".into()),
            ServerMsg::Music(st) => c.music = st,
        }
        attention
    }

    pub fn send_composer(&mut self) {
        let text = self.composer.trim().to_string();
        if text.is_empty() {
            return;
        }
        if let Some((id, _)) = self.editing.take() {
            self.send(ClientMsg::Edit { id, text });
        } else {
            let reply_to = self.reply_to.take();
            self.send(ClientMsg::Chat { text, reply_to });
        }
        self.composer.clear();
    }

    pub fn pick_files_async(&self) {
        let tx = self.pick_files_tx.clone();
        let repaint = self.repaint.clone();
        std::thread::spawn(move || {
            if let Some(files) = rfd::FileDialog::new().pick_files() {
                let _ = tx.send(files);
                repaint();
            }
        });
    }

    pub fn upload_files(&mut self, paths: Vec<PathBuf>) {
        let Some(c) = &self.conn else { return };
        let mut text = std::mem::take(&mut self.composer);
        for p in paths {
            let _ = c.handle.cmd.send(NetCommand::Upload {
                path: p,
                text: std::mem::take(&mut text),
            });
        }
    }

    pub fn download(&mut self, a: &Attachment) {
        if let Some(c) = &self.conn {
            let _ = c.handle.cmd.send(NetCommand::Download {
                file_id: a.file_id,
                name: a.name.clone(),
            });
            self.transfers.insert(
                a.file_id,
                Transfer {
                    key: a.file_id,
                    name: a.name.clone(),
                    done: 0,
                    total: a.size,
                    upload: false,
                    finished: false,
                    path: None,
                    error: None,
                },
            );
        }
    }

    // ---------------- transmissão (Piik em janelas do Covil) ----------------

    fn poll_stream(&mut self) {
        use crate::stage::StageEvent;
        #[cfg(debug_assertions)]
        if let Some(u) = std::env::var_os("COVIL_TEST_WATCH") {
            let connected = self
                .conn
                .as_ref()
                .is_some_and(|c| c.state == ConnState::Connected);
            if connected
                && self.stage_watch.is_none()
                && self.stage_req.is_empty()
                && !self.piik_auto_opened
            {
                self.piik_auto_opened = true;
                self.watch_stream(&u.to_string_lossy());
            }
        }
        use crate::webwin::Kind;
        // Piik pronto → abre o palco invisível do anfitrião (ou a janela antiga).
        if !self.piik_auto_opened && self.piik.is_running() {
            let url = self.piik.output.lock().host_url.clone();
            if let Some(u) = url {
                self.piik_auto_opened = true;
                if crate::stage::supported() {
                    self.stage_req.push((Kind::Host, u));
                } else {
                    self.open_host_window(&u);
                }
            }
        }
        if !self.piik.is_running() && self.stage_host.is_some() {
            self.stage_host = None;
            if self.stage_focus == Some(StageFocus::Mine) {
                self.stage_focus = None;
            }
        }
        // eventos do palco do anfitrião
        let evs = self
            .stage_host
            .as_mut()
            .map(|s| s.poll())
            .unwrap_or_default();
        for ev in evs {
            match ev {
                StageEvent::Status(st) => {
                    if st.sharing {
                        if self.share_pending {
                            self.share_pending = false;
                            self.share_sources = None;
                            if matches!(self.modal, Modal::SharePicker) {
                                self.modal = Modal::None;
                            }
                            self.stage_focus = Some(StageFocus::Mine);
                        }
                    } else if self.share_pending {
                        if let Some(h) = &self.stage_host {
                            h.js("window.__covil&&window.__covil.share()");
                        }
                    }
                }
                StageEvent::Sources(src) => {
                    self.share_sources = Some(src);
                }
                StageEvent::Invite(link) => {
                    self.piik_post_link = link.clone();
                    if self.piik_last_posted.as_deref() != Some(link.as_str()) {
                        self.post_stream(link);
                    }
                }
            }
        }
        if let Some(w) = self.stage_watch.as_mut() {
            let _ = w.poll();
        }
        // transmissão que eu assisto acabou → fecha
        if let (Some(StageFocus::Watch(url)), Some(c)) = (self.stage_focus.clone(), &self.conn) {
            let still = c
                .members
                .values()
                .any(|m| m.live.as_ref().is_some_and(|l| l.url == url));
            let test = cfg!(debug_assertions) && std::env::var_os("COVIL_TEST_WATCH").is_some();
            if !still && !test && c.state == ConnState::Connected && self.watch_seen_live(&url) {
                self.close_watch();
            }
        }
        // Link copiado na janela antiga (modo sem palco) → posta no chat.
        let links: Vec<String> = std::mem::take(&mut *self.web.captured.lock());
        for link in links {
            self.piik_post_link = link.clone();
            if self.piik_last_posted.as_deref() != Some(link.as_str()) {
                self.post_stream(link);
            }
        }
        let errors: Vec<(String, String)> = std::mem::take(&mut *self.web.errors.lock());
        for (url, err) in errors {
            open_url(&url);
            let hint = if cfg!(windows) {
                " Para usar a janela interna, instale o \"Microsoft Edge WebView2 Runtime\" (grátis, da Microsoft)."
            } else {
                ""
            };
            self.toast(format!(
                "Não consegui abrir a janela interna ({err}). Abri no navegador.{hint}"
            ));
        }
    }

    /// Só fecha automaticamente depois de ver a transmissão ao vivo uma vez
    /// (a mensagem de "ao vivo" chega um instante depois do link).
    fn watch_seen_live(&self, url: &str) -> bool {
        self.stage_watch
            .as_ref()
            .is_some_and(|w| w.url == url && w.status.w > 0)
    }

    fn open_host_window(&mut self, url: &str) {
        if let Err(e) = self
            .web
            .open(crate::webwin::Kind::Host, url, self.repaint.clone())
        {
            self.toast(format!("{e:#}"));
            open_url(url);
        }
    }

    /// Cria os navegadores embutidos pedidos (precisa da janela do eframe).
    pub fn build_stages(&mut self, frame: &eframe::Frame) {
        use crate::webwin::Kind;
        let reqs = std::mem::take(&mut self.stage_req);
        for (kind, url) in reqs {
            let rp = self.repaint.clone();
            let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || rp());
            match crate::stage::StageView::open(frame, kind, &url, repaint) {
                Ok(v) => match kind {
                    Kind::Host => self.stage_host = Some(v),
                    Kind::Viewer => {
                        self.stage_watch = Some(v);
                        self.stage_focus = Some(StageFocus::Watch(url));
                    }
                },
                Err(e) => {
                    eprintln!("palco: {e:#}");
                    match kind {
                        Kind::Host => {
                            self.share_pending = false;
                            if matches!(self.modal, Modal::SharePicker) {
                                self.modal = Modal::None;
                            }
                            self.open_host_window(&url);
                        }
                        Kind::Viewer => {
                            if let Err(e) = self.web.open(Kind::Viewer, &url, self.repaint.clone())
                            {
                                self.toast(format!("{e:#} — abrindo no navegador."));
                                open_url(&url);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Botão "Transmitir tela": liga o Piik escondido e abre o seletor do Covil.
    pub fn start_share(&mut self) {
        if self.stage_host.as_ref().is_some_and(|h| h.status.sharing) {
            self.stage_focus = Some(StageFocus::Mine);
            return;
        }
        let custom = self.vault.as_ref().and_then(|v| v.piik_path.clone());
        let Some(exe) = self.piik.exe(&custom) else {
            self.settings_tab = SettingsTab::Stream;
            self.modal = Modal::Settings;
            self.toast("Primeiro instale o motor de transmissão (é rapidinho, só uma vez).");
            return;
        };
        if !self.piik.is_running() {
            self.piik_auto_opened = false;
            self.piik_last_posted = None;
            let lan = self.piik_lan.clone();
            if let Err(e) = self
                .piik
                .start(&exe, self.piik_mode, lan, self.repaint.clone())
            {
                self.toast(format!("{e:#}"));
                return;
            }
        }
        self.share_pending = true;
        self.share_sources = None;
        if let Some(h) = &self.stage_host {
            h.js("window.__covil&&window.__covil.share()");
        }
        if crate::stage::supported() {
            self.modal = Modal::SharePicker;
        }
    }

    pub fn share_js(&self, code: &str) {
        if let Some(h) = &self.stage_host {
            h.js(code);
        }
    }

    pub fn cancel_share(&mut self) {
        let sharing = self.stage_host.as_ref().is_some_and(|h| h.status.sharing);
        self.share_pending = false;
        self.share_sources = None;
        if sharing {
            self.share_js("window.__covil&&window.__covil.cancel()");
        } else {
            self.stop_stream();
        }
    }

    pub fn post_stream(&mut self, url: String) {
        let connected = self
            .conn
            .as_ref()
            .is_some_and(|c| c.state == ConnState::Connected);
        if !connected {
            self.toast("Link da transmissão guardado. Entre num Covil para postar.");
            return;
        }
        let name = self
            .vault
            .as_ref()
            .map(|v| v.profile.display_name.clone())
            .unwrap_or_default();
        let title = if self.piik_post_title.trim().is_empty() {
            format!("Tela de {name}")
        } else {
            self.piik_post_title.trim().to_string()
        };
        self.send(ClientMsg::AnnounceStream {
            url: url.clone(),
            title,
        });
        self.piik_last_posted = Some(url);
        self.toast("🔴 Você está ao vivo! A galera vê sua tela na ligação.");
    }

    pub fn stop_stream(&mut self) {
        if let Some(h) = &self.stage_host {
            h.js("window.__covil&&window.__covil.stop()");
        }
        if self.piik_last_posted.is_some() {
            self.send(ClientMsg::EndStream);
        }
        self.stage_host = None;
        if self.stage_focus == Some(StageFocus::Mine) {
            self.stage_focus = None;
        }
        self.share_pending = false;
        self.share_sources = None;
        self.web.close(crate::webwin::Kind::Host);
        self.piik.stop();
        self.piik_last_posted = None;
        self.piik_auto_opened = false;
    }

    /// Abre a transmissão de um amigo no palco da ligação.
    pub fn watch_stream(&mut self, url: &str) {
        // Só para testes locais: assiste a sala de rede local pela porta do próprio PC.
        #[cfg(debug_assertions)]
        let rewritten;
        #[cfg(debug_assertions)]
        let url = if std::env::var_os("COVIL_PIIK_LOCAL").is_some() {
            rewritten = regex::Regex::new(r"^https://[^/]+")
                .unwrap()
                .replace(url, "http://127.0.0.1:8787")
                .to_string();
            rewritten.as_str()
        } else {
            url
        };
        if self.stage_watch.as_ref().is_some_and(|w| w.url == url) {
            self.stage_focus = Some(StageFocus::Watch(url.to_string()));
            return;
        }
        if self.piik_last_posted.as_deref() == Some(url) && self.stage_host.is_some() {
            self.stage_focus = Some(StageFocus::Mine);
            return;
        }
        if crate::piik::needs_system_browser(url) {
            open_url(url);
            self.toast("Transmissão de rede local: abri no navegador. Se ele avisar sobre o certificado, confira o código com quem está transmitindo.");
            return;
        }
        if crate::stage::supported() {
            self.stage_watch = None;
            self.stage_req
                .push((crate::webwin::Kind::Viewer, url.to_string()));
        } else if let Err(e) = self
            .web
            .open(crate::webwin::Kind::Viewer, url, self.repaint.clone())
        {
            self.toast(format!("{e:#} — abrindo no navegador."));
            open_url(url);
        }
    }

    pub fn close_watch(&mut self) {
        self.stage_watch = None;
        if matches!(self.stage_focus, Some(StageFocus::Watch(_))) {
            self.stage_focus = None;
        }
    }

    pub fn set_watch_volume(&mut self, v: f32) {
        self.watch_volume = v.clamp(0.0, 1.0);
        if let Some(w) = &self.stage_watch {
            w.js(&format!(
                "window.__covil&&window.__covil.volume({})",
                self.watch_volume
            ));
        }
    }

    pub fn update_profile(&mut self, p: Profile) {
        if let Some(v) = self.vault.as_mut() {
            v.profile = p.clone();
        }
        self.send(ClientMsg::UpdateProfile(p));
        self.save_now(false);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.focused = ctx.input(|i| i.focused);
        crate::stage::pump();
        self.poll();
        if !self.stage_req.is_empty() {
            self.build_stages(frame);
        }
        if let Some(v) = &self.vault {
            if self.applied_theme.as_ref() != Some(&v.theme) {
                v.theme.apply(ctx);
                self.applied_theme = Some(v.theme.clone());
            }
        }
        if self.vault.is_none() {
            self.ui_login(ctx);
        } else {
            self.ui_main(ctx);
        }
        let in_voice = self.conn.as_ref().is_some_and(|c| c.in_voice)
            || self.stage_host.is_some()
            || self.stage_watch.is_some();
        ctx.request_repaint_after(match (self.focused, in_voice) {
            (true, true) => Duration::from_millis(80),
            (true, false) => Duration::from_millis(700),
            (false, true) => Duration::from_millis(300),
            (false, false) => Duration::from_millis(1500),
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_now(true);
        self.stage_host = None;
        self.stage_watch = None;
        self.web.close_all();
        self.piik.stop();
        for (_, h) in self.hosts.drain() {
            h.handle.stop();
        }
    }
}
