//! Mensagens trocadas entre o anfitrião (host) e os membros de um Covil.
//!
//! Tudo trafega dentro de uma conexão QUIC criptografada (TLS 1.3) cujo
//! certificado é fixado pelo convite: só o anfitrião verdadeiro consegue
//! aceitar a conexão.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PROTOCOL_VERSION: u32 = 5;
pub const ALPN: &[u8] = b"covil/2";
/// Id reservado para o bot de música na sala de voz.
pub const BOT_ID: u32 = u32::MAX;
/// Id reservado para o áudio da transmissão de tela (sistema excluindo o Covil).
pub const STREAM_AUDIO_ID: u32 = u32::MAX - 1;
pub const DGRAM_VOICE: u8 = 0;
pub const DGRAM_STREAM_AUDIO: u8 = 1;
/// "Chave" das mensagens do bot (não é uma chave real).
pub const BOT_KEY: UserKey = [0xB0; 32];
/// Limite de um quadro de controle (perfil com avatar, emoji, etc.).
pub const MAX_FRAME: usize = 8 * 1024 * 1024;

pub type UserKey = [u8; 32];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Presence {
    #[default]
    Online,
    Idle,
    DoNotDisturb,
    Invisible,
}

impl Presence {
    pub fn label(self) -> &'static str {
        match self {
            Presence::Online => "Online",
            Presence::Idle => "Ausente",
            Presence::DoNotDisturb => "Não perturbe",
            Presence::Invisible => "Invisível",
        }
    }
    pub const ALL: [Presence; 4] = [
        Presence::Online,
        Presence::Idle,
        Presence::DoNotDisturb,
        Presence::Invisible,
    ];
}

/// Perfil público: é o que os amigos veem. Fica salvo só no seu PC.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub display_name: String,
    pub pronouns: String,
    pub bio: String,
    pub status_text: String,
    pub status_emoji: String,
    pub presence: Presence,
    /// Cor do nome no chat.
    pub name_color: [u8; 3],
    /// Banner em degradê (duas cores) — no Discord isso é Nitro.
    pub banner_top: [u8; 3],
    pub banner_bottom: [u8; 3],
    /// Avatar PNG (até 256x256). GIF animado vira PNG estático na v0.1.
    pub avatar_png: Option<Vec<u8>>,
    /// Imagem de banner PNG (até 960x340).
    pub banner_png: Option<Vec<u8>>,
    /// Moldura/efeito do avatar.
    pub avatar_ring: [u8; 3],
    pub avatar_ring_on: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            display_name: "Jogador".into(),
            pronouns: String::new(),
            bio: String::new(),
            status_text: String::new(),
            status_emoji: String::new(),
            presence: Presence::Online,
            name_color: [235, 235, 245],
            banner_top: [88, 101, 242],
            banner_bottom: [235, 69, 158],
            avatar_png: None,
            banner_png: None,
            avatar_ring: [255, 196, 0],
            avatar_ring_on: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemberInfo {
    pub id: u32,
    pub key: UserKey,
    pub profile: Profile,
    pub is_host: bool,
    pub in_voice: bool,
    pub muted: bool,
    pub deafened: bool,
    /// Transmissão de tela ao vivo desta pessoa (se houver).
    #[serde(default)]
    pub live: Option<LiveStream>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LiveStream {
    pub title: String,
    #[serde(default)]
    pub width: u16,
    #[serde(default)]
    pub height: u16,
    #[serde(default)]
    pub fps: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attachment {
    pub file_id: u64,
    pub name: String,
    pub size: u64,
    /// Miniatura PNG para imagens (aparece direto no chat).
    pub thumb_png: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum MessageKind {
    Normal,
    System,
    /// Uma transmissão de tela nativa foi anunciada.
    Stream {
        streamer_id: u32,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: u64,
    pub author_key: UserKey,
    pub author_name: String,
    pub ts: i64,
    pub text: String,
    pub reply_to: Option<u64>,
    pub edited: bool,
    pub attachments: Vec<Attachment>,
    /// emoji -> chaves de quem reagiu
    pub reactions: BTreeMap<String, Vec<UserKey>>,
    pub kind: MessageKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomEmoji {
    pub name: String,
    pub png: Vec<u8>,
    pub added_by: UserKey,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ClientMsg {
    Hello {
        version: u32,
        room_secret: [u8; 16],
        key: UserKey,
        /// Assinatura Ed25519 de `b"covil-hello" || nonce`.
        signature: Vec<u8>,
        profile: Profile,
    },
    Chat {
        text: String,
        reply_to: Option<u64>,
    },
    Edit {
        id: u64,
        text: String,
    },
    Delete {
        id: u64,
    },
    React {
        id: u64,
        emoji: String,
        on: bool,
    },
    Typing,
    UpdateProfile(Profile),
    VoiceState {
        in_voice: bool,
        muted: bool,
        deafened: bool,
    },
    AddEmoji {
        name: String,
        png: Vec<u8>,
    },
    RemoveEmoji {
        name: String,
    },
    AnnounceStream {
        title: String,
        width: u16,
        height: u16,
        fps: u8,
    },
    EndStream,
    WatchStream {
        streamer_id: Option<u32>,
    },
    RequestFile {
        file_id: u64,
    },
    Kick {
        id: u32,
    },
    Music(MusicCmd),
    Ping,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ServerMsg {
    Challenge {
        nonce: [u8; 32],
        room_name: String,
        version: u32,
    },
    Welcome {
        your_id: u32,
        room_name: String,
        members: Vec<MemberInfo>,
        history: Vec<ChatMessage>,
        emojis: Vec<CustomEmoji>,
    },
    Rejected {
        reason: String,
    },
    MemberJoined(MemberInfo),
    MemberUpdated(MemberInfo),
    MemberLeft {
        id: u32,
    },
    Message(ChatMessage),
    MessageEdited {
        id: u64,
        text: String,
    },
    MessageDeleted {
        id: u64,
    },
    Reactions {
        id: u64,
        reactions: BTreeMap<String, Vec<UserKey>>,
    },
    Typing {
        id: u32,
    },
    EmojiAdded(CustomEmoji),
    EmojiRemoved {
        name: String,
    },
    Kicked,
    Music(MusicState),
    RequestKeyframe,
    Pong,
}

// ---------- bot de música ----------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum LoopMode {
    #[default]
    Off,
    Track,
    Queue,
}

impl LoopMode {
    pub fn label(self) -> &'static str {
        match self {
            LoopMode::Off => "Repetir: desligado",
            LoopMode::Track => "Repetir: música",
            LoopMode::Queue => "Repetir: fila",
        }
    }
    pub fn next(self) -> Self {
        match self {
            LoopMode::Off => LoopMode::Queue,
            LoopMode::Queue => LoopMode::Track,
            LoopMode::Track => LoopMode::Off,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum MusicCmd {
    /// Link do YouTube (vídeo ou playlist), link do Spotify ou texto para buscar.
    Play(String),
    PlayNext(String),
    Skip,
    Stop,
    Pause,
    Resume,
    Volume(u8),
    Shuffle,
    Remove(usize),
    Clear,
    Loop(LoopMode),
    ShowQueue,
    Help,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub uid: u64,
    pub title: String,
    pub artist: String,
    pub duration: u32,
    /// URL para o yt-dlp ou "ytsearch1:..." para músicas vindas do Spotify.
    pub source: String,
    pub requested_by: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct MusicState {
    /// O anfitrião tem os componentes de música instalados?
    pub available: bool,
    pub status: String,
    pub current: Option<Track>,
    pub position: u32,
    pub paused: bool,
    pub volume: u8,
    pub loop_mode: LoopMode,
    pub queue: Vec<Track>,
    pub queue_len: usize,
}

/// Cabeçalho de um fluxo unidirecional de arquivo (envio ou download).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileHeader {
    pub file_id: u64,
    pub name: String,
    pub size: u64,
    pub thumb_png: Option<Vec<u8>>,
    pub text: String,
}

// ---------- quadros com prefixo de tamanho ----------

pub fn encode<T: Serialize>(msg: &T) -> anyhow::Result<Vec<u8>> {
    let body = postcard::to_stdvec(msg)?;
    anyhow::ensure!(body.len() <= MAX_FRAME, "mensagem grande demais");
    let mut out = Vec::with_capacity(body.len() + 4);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

pub async fn write_frame<T: Serialize>(
    stream: &mut iroh::endpoint::SendStream,
    msg: &T,
) -> anyhow::Result<()> {
    let bytes = encode(msg)?;
    stream.write_all(&bytes).await?;
    Ok(())
}

pub async fn read_frame<T: for<'de> Deserialize<'de>>(
    stream: &mut iroh::endpoint::RecvStream,
) -> anyhow::Result<T> {
    let mut len = [0u8; 4];
    stream.read_exact(&mut len).await?;
    let len = u32::from_le_bytes(len) as usize;
    anyhow::ensure!(len <= MAX_FRAME, "quadro grande demais ({len} bytes)");
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await?;
    Ok(postcard::from_bytes(&buf)?)
}

pub const UNI_FILE: u8 = b'F';
pub const UNI_VIDEO: u8 = b'V';
const MAX_VIDEO_FRAME: usize = 2 * 1024 * 1024;

pub async fn write_video_packet(
    stream: &mut iroh::endpoint::SendStream,
    pkt: &crate::screen::VideoPacket,
) -> anyhow::Result<()> {
    anyhow::ensure!(pkt.data.len() <= MAX_VIDEO_FRAME, "quadro de vídeo grande demais");
    let mut hdr = [0u8; 13];
    hdr[0..4].copy_from_slice(&pkt.from.to_le_bytes());
    hdr[4] = pkt.keyframe as u8;
    hdr[5..7].copy_from_slice(&pkt.width.to_le_bytes());
    hdr[7..9].copy_from_slice(&pkt.height.to_le_bytes());
    hdr[9..13].copy_from_slice(&(pkt.data.len() as u32).to_le_bytes());
    stream.write_all(&hdr).await?;
    stream.write_all(&pkt.data).await?;
    Ok(())
}

pub async fn read_video_packet(
    stream: &mut iroh::endpoint::RecvStream,
) -> anyhow::Result<crate::screen::VideoPacket> {
    let mut hdr = [0u8; 13];
    stream.read_exact(&mut hdr).await?;
    let from = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let keyframe = hdr[4] != 0;
    let width = u16::from_le_bytes([hdr[5], hdr[6]]);
    let height = u16::from_le_bytes([hdr[7], hdr[8]]);
    let len = u32::from_le_bytes([hdr[9], hdr[10], hdr[11], hdr[12]]) as usize;
    anyhow::ensure!(len <= MAX_VIDEO_FRAME, "quadro de vídeo grande demais ({len})");
    let mut data = vec![0u8; len];
    stream.read_exact(&mut data).await?;
    Ok(crate::screen::VideoPacket {
        from,
        keyframe,
        width,
        height,
        data,
    })
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn short_key(key: &UserKey) -> String {
    let h = hex::encode(&key[..4]);
    format!("{}-{}", &h[..4], &h[4..])
}
