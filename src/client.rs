//! Lado do membro: conecta no anfitrião usando o convite.

use crate::invite::Invite;
use crate::protocol::*;
use anyhow::{anyhow, bail, Context, Result};
use crossbeam_channel::Sender;
use ed25519_dalek::{Signer, SigningKey};
use iroh::endpoint::Connection;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

pub type Repaint = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug)]
pub enum NetCommand {
    Msg(ClientMsg),
    Upload { path: PathBuf, text: String },
    Download { file_id: u64, name: String },
    Disconnect,
}

#[derive(Clone, Debug)]
pub struct Transfer {
    pub key: u64,
    pub name: String,
    pub done: u64,
    pub total: u64,
    pub upload: bool,
    pub finished: bool,
    pub path: Option<PathBuf>,
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum NetEvent {
    Status(String),
    Connected {
        your_id: u32,
        room_name: String,
        members: Vec<MemberInfo>,
        history: Vec<ChatMessage>,
        emojis: Vec<CustomEmoji>,
        fingerprint: String,
    },
    Server(ServerMsg),
    Transfer(Transfer),
    Disconnected(String),
}

pub struct VoicePacket {
    pub from: u32,
    #[allow(dead_code)]
    pub seq: u16,
    pub data: Vec<u8>,
}

#[derive(Clone)]
pub struct ClientHandle {
    pub cmd: mpsc::UnboundedSender<NetCommand>,
    pub voice: mpsc::UnboundedSender<Vec<u8>>,
    pub stream_audio: mpsc::UnboundedSender<Vec<u8>>,
    pub video: mpsc::Sender<crate::screen::VideoPacket>,
}

impl ClientHandle {
    pub fn send(&self, m: ClientMsg) {
        let _ = self.cmd.send(NetCommand::Msg(m));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn connect(
    rt: &tokio::runtime::Handle,
    invite: Invite,
    key: SigningKey,
    profile: Profile,
    events: Sender<NetEvent>,
    voice_out: Sender<VoicePacket>,
    video_out: Sender<crate::screen::VideoPacket>,
    repaint: Repaint,
) -> ClientHandle {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (voice_tx, voice_rx) = mpsc::unbounded_channel();
    let (saudio_tx, saudio_rx) = mpsc::unbounded_channel();
    let (video_tx, video_rx) = mpsc::channel(4);
    rt.spawn(async move {
        let ev = events.clone();
        let rp = repaint.clone();
        let reason = match run(
            invite, key, profile, events, voice_out, video_out, repaint, cmd_rx, voice_rx,
            saudio_rx, video_rx,
        )
        .await
        {
            Ok(()) => "Desconectado.".to_string(),
            Err(e) => format!("{e:#}"),
        };
        let _ = ev.send(NetEvent::Disconnected(reason));
        rp();
    });
    ClientHandle {
        cmd: cmd_tx,
        voice: voice_tx,
        stream_audio: saudio_tx,
        video: video_tx,
    }
}

async fn dial(invite: &Invite) -> Result<(Connection, iroh::Endpoint)> {
    let addr = invite.endpoint_addr()?;
    // Cada conexão usa uma identidade de rede descartável; quem você é de
    // verdade é provado depois, pela assinatura da sua conta.
    let ep = crate::invite::bind(None, crate::invite::net_mode()).await?;
    match tokio::time::timeout(Duration::from_secs(25), ep.connect(addr, ALPN)).await {
        Ok(Ok(conn)) => Ok((conn, ep)),
        Ok(Err(e)) => {
            ep.close().await;
            Err(anyhow!("{e}").context(
                "não consegui alcançar o anfitrião. O Covil dele está aberto (bolinha verde)? Se ele recriou o Covil, peça um convite novo",
            ))
        }
        Err(_) => {
            ep.close().await;
            Err(anyhow!(
                "o anfitrião não respondeu em 25 s. Confira se o app dele está aberto e se vocês dois têm internet"
            ))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run(
    invite: Invite,
    key: SigningKey,
    profile: Profile,
    events: Sender<NetEvent>,
    voice_out: Sender<VoicePacket>,
    video_out: Sender<crate::screen::VideoPacket>,
    repaint: Repaint,
    mut cmd_rx: mpsc::UnboundedReceiver<NetCommand>,
    mut voice_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    mut saudio_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    mut video_rx: mpsc::Receiver<crate::screen::VideoPacket>,
) -> Result<()> {
    let emit = {
        let events = events.clone();
        let repaint = repaint.clone();
        move |e: NetEvent| {
            let _ = events.send(e);
            repaint();
        }
    };
    emit(NetEvent::Status(format!(
        "Conectando em {}…",
        invite.room_name
    )));
    let (conn, endpoint) = dial(&invite).await?;
    let (mut send, mut recv) = conn.open_bi().await?;
    write_frame(&mut send, &ClientMsg::Ping).await?;

    let ServerMsg::Challenge { nonce, version, .. } = read_frame(&mut recv).await? else {
        bail!("resposta inesperada do anfitrião");
    };
    if version != PROTOCOL_VERSION {
        bail!("o anfitrião usa outra versão do Covil");
    }
    let mut signed = b"covil-hello".to_vec();
    signed.extend_from_slice(&nonce);
    let hello = ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        room_secret: invite.secret,
        key: key.verifying_key().to_bytes(),
        signature: key.sign(&signed).to_bytes().to_vec(),
        profile,
    };
    write_frame(&mut send, &hello).await?;
    match read_frame(&mut recv).await? {
        ServerMsg::Welcome {
            your_id,
            room_name,
            members,
            history,
            emojis,
        } => emit(NetEvent::Connected {
            your_id,
            room_name,
            members,
            history,
            emojis,
            fingerprint: invite.fingerprint(),
        }),
        ServerMsg::Rejected { reason } => bail!(reason),
        _ => bail!("resposta inesperada do anfitrião"),
    }

    // Leitor de mensagens do anfitrião.
    let emit_r = emit.clone();
    let mut reader = tokio::spawn(async move {
        loop {
            match read_frame::<ServerMsg>(&mut recv).await {
                Ok(ServerMsg::Rejected { reason }) => return reason,
                Ok(ServerMsg::Kicked) => {
                    return "Você foi removido do Covil pelo anfitrião.".into()
                }
                Ok(msg) => emit_r(NetEvent::Server(msg)),
                Err(_) => return "A conexão com o anfitrião caiu.".into(),
            }
        }
    });

    // Voz recebida.
    let conn_v = conn.clone();
    let voice_task = tokio::spawn(async move {
        while let Ok(d) = conn_v.read_datagram().await {
            if d.len() < 7 {
                continue;
            }
            let from = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
            let seq = u16::from_le_bytes([d[4], d[5]]);
            let _ = voice_out.try_send(VoicePacket {
                from,
                seq,
                data: d[6..].to_vec(),
            });
        }
    });

    // Downloads e vídeo recebido (o anfitrião abre fluxos unidirecionais com prefixo UNI_FILE / UNI_VIDEO).
    let pending: Arc<Mutex<HashMap<u64, String>>> = Arc::new(Mutex::new(HashMap::new()));
    let conn_d = conn.clone();
    let pend_d = pending.clone();
    let emit_d = emit.clone();
    let downloads = tokio::spawn(async move {
        while let Ok(mut s) = conn_d.accept_uni().await {
            let pend = pend_d.clone();
            let emit = emit_d.clone();
            let vout = video_out.clone();
            tokio::spawn(async move {
                let mut kind = [0u8; 1];
                if s.read_exact(&mut kind).await.is_err() {
                    return;
                }
                match kind[0] {
                    UNI_FILE => {
                        if let Err(e) = receive_download(&mut s, pend, emit.clone()).await {
                            emit(NetEvent::Status(format!("Falha no download: {e:#}")));
                        }
                    }
                    UNI_VIDEO => {
                        while let Ok(pkt) = read_video_packet(&mut s).await {
                            let _ = vout.try_send(pkt);
                        }
                    }
                    _ => {}
                }
            });
        }
    });

    // Envio de vídeo (quando estamos transmitindo a tela).
    let conn_vid = conn.clone();
    let video_send = tokio::spawn(async move {
        let mut out: Option<iroh::endpoint::SendStream> = None;
        while let Some(pkt) = video_rx.recv().await {
            if out.is_none() {
                if let Ok(mut s) = conn_vid.open_uni().await {
                    if s.write_all(&[UNI_VIDEO]).await.is_ok() {
                        out = Some(s);
                    }
                }
            }
            if let Some(s) = out.as_mut() {
                if write_video_packet(s, &pkt).await.is_err() {
                    out = None;
                }
            }
        }
    });

    let mut seq: u16 = 0;
    let mut aseq: u16 = 0;
    let mut ping = tokio::time::interval(Duration::from_secs(10));
    let result: Result<()> = loop {
        tokio::select! {
            r = &mut reader => {
                break Err(anyhow!(r.unwrap_or_else(|_| "A conexão caiu.".into())));
            }
            Some(pkt) = voice_rx.recv() => {
                let mut d = Vec::with_capacity(pkt.len() + 3);
                d.push(DGRAM_VOICE);
                d.extend_from_slice(&seq.to_le_bytes());
                d.extend_from_slice(&pkt);
                seq = seq.wrapping_add(1);
                let _ = conn.send_datagram(bytes::Bytes::from(d));
            }
            Some(pkt) = saudio_rx.recv() => {
                let mut d = Vec::with_capacity(pkt.len() + 3);
                d.push(DGRAM_STREAM_AUDIO);
                d.extend_from_slice(&aseq.to_le_bytes());
                d.extend_from_slice(&pkt);
                aseq = aseq.wrapping_add(1);
                let _ = conn.send_datagram(bytes::Bytes::from(d));
            }
            _ = ping.tick() => {
                if write_frame(&mut send, &ClientMsg::Ping).await.is_err() {
                    break Err(anyhow!("A conexão com o anfitrião caiu."));
                }
            }
            cmd = cmd_rx.recv() => match cmd {
                None | Some(NetCommand::Disconnect) => break Ok(()),
                Some(NetCommand::Msg(m)) => {
                    if let Err(e) = write_frame(&mut send, &m).await {
                        break Err(e.context("falha ao enviar"));
                    }
                }
                Some(NetCommand::Download { file_id, name }) => {
                    pending.lock().insert(file_id, name);
                    if let Err(e) = write_frame(&mut send, &ClientMsg::RequestFile { file_id }).await {
                        break Err(e);
                    }
                }
                Some(NetCommand::Upload { path, text }) => {
                    let conn = conn.clone();
                    let emit = emit.clone();
                    tokio::spawn(async move {
                        let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        let key: u64 = rand::random();
                        if let Err(e) = upload(&conn, &path, text, key, emit.clone()).await {
                            emit(NetEvent::Transfer(Transfer {
                                key, name, done: 0, total: 0, upload: true, finished: true, path: None,
                                error: Some(format!("{e:#}")),
                            }));
                        }
                    });
                }
            }
        }
    };
    voice_task.abort();
    video_send.abort();
    downloads.abort();
    reader.abort();
    conn.close(0u32.into(), b"tchau");
    endpoint.close().await;
    result
}

pub fn make_thumbnail(bytes: &[u8], max: u32) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = img.thumbnail(max, max);
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn is_image(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp")
    )
}

async fn upload(
    conn: &Connection,
    path: &Path,
    text: String,
    key: u64,
    emit: impl Fn(NetEvent),
) -> Result<()> {
    let meta = tokio::fs::metadata(path)
        .await
        .context("não achei o arquivo")?;
    let size = meta.len();
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "arquivo".into());
    let thumb = if is_image(path) && size < 25 * 1024 * 1024 {
        let bytes = tokio::fs::read(path).await?;
        tokio::task::spawn_blocking(move || make_thumbnail(&bytes, 360))
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let mut out = conn.open_uni().await?;
    out.write_all(&[UNI_FILE]).await?;
    write_frame(
        &mut out,
        &FileHeader {
            file_id: 0,
            name: name.clone(),
            size,
            thumb_png: thumb,
            text,
        },
    )
    .await?;
    let mut f = tokio::fs::File::open(path).await?;
    let mut buf = vec![0u8; 128 * 1024];
    let mut done = 0u64;
    let mut last = Instant::now();
    loop {
        let n = f.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).await?;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(150) {
            last = Instant::now();
            emit(NetEvent::Transfer(Transfer {
                key,
                name: name.clone(),
                done,
                total: size,
                upload: true,
                finished: false,
                path: None,
                error: None,
            }));
        }
    }
    out.finish()?;
    let _ = out.stopped().await;
    emit(NetEvent::Transfer(Transfer {
        key,
        name,
        done,
        total: size,
        upload: true,
        finished: true,
        path: Some(path.to_path_buf()),
        error: None,
    }));
    Ok(())
}

pub fn downloads_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| crate::account::data_dir().join("downloads"))
        .join("Covil")
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let clean: String = name
        .chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim_start_matches('.').to_string();
    let clean = if clean.is_empty() {
        "arquivo".to_string()
    } else {
        clean
    };
    let mut p = dir.join(&clean);
    let stem = Path::new(&clean)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = Path::new(&clean)
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let mut i = 1;
    while p.exists() {
        p = dir.join(format!("{stem} ({i}){ext}"));
        i += 1;
    }
    p
}

async fn receive_download(
    s: &mut iroh::endpoint::RecvStream,
    pending: Arc<Mutex<HashMap<u64, String>>>,
    emit: impl Fn(NetEvent),
) -> Result<()> {
    let header: FileHeader = read_frame(s).await?;
    // Só aceita arquivos que nós pedimos.
    let Some(name) = pending.lock().remove(&header.file_id) else {
        bail!("arquivo não solicitado");
    };
    let dir = downloads_dir();
    tokio::fs::create_dir_all(&dir).await?;
    let path = unique_path(&dir, &name);
    let part = path.with_extension("parcial");
    let mut f = tokio::fs::File::create(&part).await?;
    let mut buf = vec![0u8; 128 * 1024];
    let mut done = 0u64;
    let mut last = Instant::now();
    let key = header.file_id;
    while let Some(n) = s.read(&mut buf).await? {
        done += n as u64;
        if done > header.size {
            bail!("arquivo maior que o anunciado");
        }
        f.write_all(&buf[..n]).await?;
        if last.elapsed() > Duration::from_millis(150) {
            last = Instant::now();
            emit(NetEvent::Transfer(Transfer {
                key,
                name: name.clone(),
                done,
                total: header.size,
                upload: false,
                finished: false,
                path: None,
                error: None,
            }));
        }
    }
    f.flush().await?;
    drop(f);
    if done != header.size {
        let _ = tokio::fs::remove_file(&part).await;
        bail!("download incompleto");
    }
    tokio::fs::rename(&part, &path).await?;
    emit(NetEvent::Transfer(Transfer {
        key,
        name,
        done,
        total: header.size,
        upload: false,
        finished: true,
        path: Some(path),
        error: None,
    }));
    Ok(())
}
