//! Servidor embutido: quem cria o Covil vira o anfitrião.
//!
//! Não existe servidor central. O PC do anfitrião recebe as conexões dos
//! amigos (QUIC/UDP), repassa chat, arquivos e voz, e guarda o histórico na
//! própria conta (cifrada se tiver senha).

use crate::account::HostedRoom;
use crate::music::{MusicBot, MusicEvent};
use crate::protocol::*;
use anyhow::{bail, Context, Result};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use parking_lot::Mutex;
use rand::RngCore;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

const MAX_HISTORY: usize = 5000;
const MAX_TEXT: usize = 20_000;
const MAX_AVATAR: usize = 600 * 1024;
const MAX_BANNER: usize = 1500 * 1024;
const MAX_EMOJI: usize = 300 * 1024;
const MAX_EMOJIS: usize = 250;

struct Member {
    info: MemberInfo,
    tx: mpsc::UnboundedSender<ServerMsg>,
    conn: Connection,
    watching: Option<u32>,
    video_tx: mpsc::Sender<Arc<crate::screen::VideoPacket>>,
}

struct StoredFile {
    path: PathBuf,
    name: String,
    size: u64,
}

struct Shared {
    room: Arc<Mutex<HostedRoom>>,
    host_key: UserKey,
    members: Mutex<HashMap<u32, Member>>,
    next_id: AtomicU32,
    files: Mutex<HashMap<u64, StoredFile>>,
    files_dir: PathBuf,
    music: OnceLock<Arc<MusicBot>>,
}

pub struct HostHandle {
    rt: tokio::runtime::Handle,
    pub endpoint: iroh::Endpoint,
    pub room: Arc<Mutex<HostedRoom>>,
    shared: Arc<Shared>,
}

impl HostHandle {
    pub fn stop(&self) {
        for m in self.shared.members.lock().values() {
            let _ = m.tx.send(ServerMsg::Rejected {
                reason: "O anfitrião fechou o Covil.".into(),
            });
        }
        if let Some(m) = self.shared.music.get() {
            m.shutdown();
        }
        let ep = self.endpoint.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            ep.close().await;
        });
    }

    pub fn member_count(&self) -> usize {
        self.shared.members.lock().len()
    }

    /// Endereço atual (identidade + retransmissor + IPs diretos).
    pub fn addr(&self) -> iroh::EndpointAddr {
        self.endpoint.addr()
    }

    /// Está alcançável pela internet (ligado a um servidor de retransmissão)?
    pub fn online(&self) -> bool {
        self.endpoint.addr().relay_urls().next().is_some()
    }
}

pub async fn start(
    room: Arc<Mutex<HostedRoom>>,
    host_key: UserKey,
    files_dir: PathBuf,
) -> Result<HostHandle> {
    let secret = room.lock().net_secret;
    let endpoint = crate::invite::bind(Some(secret), crate::invite::net_mode()).await?;

    let _ = std::fs::remove_dir_all(&files_dir);
    std::fs::create_dir_all(&files_dir)?;

    let shared = Arc::new(Shared {
        room: room.clone(),
        host_key,
        members: Mutex::new(HashMap::new()),
        next_id: AtomicU32::new(1),
        files: Mutex::new(HashMap::new()),
        files_dir: files_dir.clone(),
        music: OnceLock::new(),
    });

    // Bot de música roda no PC do anfitrião.
    let weak: Weak<Shared> = Arc::downgrade(&shared);
    let bot = MusicBot::spawn(
        files_dir.join("musica"),
        Arc::new(move |ev| {
            if let Some(sh) = weak.upgrade() {
                on_music_event(&sh, ev);
            }
        }),
    );
    let _ = shared.music.set(bot);

    let ep = endpoint.clone();
    let sh = shared.clone();
    tokio::spawn(async move {
        while let Some(incoming) = ep.accept().await {
            let sh = sh.clone();
            tokio::spawn(async move {
                let Ok(accepting) = incoming.accept() else {
                    return;
                };
                if let Ok(conn) = accepting.await {
                    let _ = handle_conn(sh, conn).await;
                }
            });
        }
    });

    Ok(HostHandle {
        rt: tokio::runtime::Handle::current(),
        endpoint,
        room,
        shared,
    })
}

fn on_music_event(sh: &Shared, ev: MusicEvent) {
    match ev {
        MusicEvent::State(st) => broadcast(sh, ServerMsg::Music(st), None),
        MusicEvent::Announce(text) => push_message(
            sh,
            ChatMessage {
                id: 0,
                author_key: BOT_KEY,
                author_name: "DJ Covil".into(),
                ts: now_unix(),
                text,
                reply_to: None,
                edited: false,
                attachments: vec![],
                reactions: Default::default(),
                kind: MessageKind::System,
            },
        ),
        MusicEvent::Audio(pkt) => {
            let mut out = Vec::with_capacity(pkt.len() + 4);
            out.extend_from_slice(&BOT_ID.to_le_bytes());
            out.extend_from_slice(&pkt);
            let out = bytes::Bytes::from(out);
            for m in sh.members.lock().values() {
                if m.info.in_voice && !m.info.deafened {
                    let _ = m.conn.send_datagram(out.clone());
                }
            }
        }
    }
}

/// Envia o motivo da recusa e espera o cliente ler antes de fechar.
async fn reject(conn: &Connection, send: &mut SendStream, reason: &str) -> Result<()> {
    write_frame(
        send,
        &ServerMsg::Rejected {
            reason: reason.to_string(),
        },
    )
    .await?;
    let _ = send.finish();
    let _ = tokio::time::timeout(Duration::from_secs(3), conn.closed()).await;
    bail!("recusado: {reason}")
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn clean_text(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(max)
        .collect()
}

fn sanitize_profile(mut p: Profile) -> Profile {
    p.display_name = clean_text(p.display_name.trim(), 32);
    if p.display_name.is_empty() {
        p.display_name = "Sem nome".into();
    }
    p.pronouns = clean_text(&p.pronouns, 40);
    p.bio = clean_text(&p.bio, 1000);
    p.status_text = clean_text(&p.status_text, 128);
    p.status_emoji = clean_text(&p.status_emoji, 16);
    if p.avatar_png.as_ref().is_some_and(|a| a.len() > MAX_AVATAR) {
        p.avatar_png = None;
    }
    if p.banner_png.as_ref().is_some_and(|a| a.len() > MAX_BANNER) {
        p.banner_png = None;
    }
    p
}

fn broadcast(sh: &Shared, msg: ServerMsg, except: Option<u32>) {
    for (id, m) in sh.members.lock().iter() {
        if Some(*id) != except {
            let _ = m.tx.send(msg.clone());
        }
    }
}

fn push_message(sh: &Shared, mut msg: ChatMessage) {
    {
        let mut r = sh.room.lock();
        msg.id = r.next_msg_id;
        r.next_msg_id += 1;
        if r.keep_history {
            r.history.push(msg.clone());
            let len = r.history.len();
            if len > MAX_HISTORY {
                r.history.drain(..len - MAX_HISTORY);
            }
        }
    }
    broadcast(sh, ServerMsg::Message(msg), None);
}

async fn handle_conn(sh: Arc<Shared>, conn: Connection) -> Result<()> {
    let (mut send, mut recv) = tokio::time::timeout(Duration::from_secs(10), conn.accept_bi())
        .await
        .context("tempo esgotado")??;

    // O cliente abre o fluxo com um Ping (no QUIC o fluxo só existe depois do 1º byte).
    let _: ClientMsg = tokio::time::timeout(Duration::from_secs(10), read_frame(&mut recv))
        .await
        .context("tempo esgotado")??;

    let mut nonce = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let room_name = sh.room.lock().name.clone();
    write_frame(
        &mut send,
        &ServerMsg::Challenge {
            nonce,
            room_name: room_name.clone(),
            version: PROTOCOL_VERSION,
        },
    )
    .await?;

    let hello: ClientMsg = tokio::time::timeout(Duration::from_secs(10), read_frame(&mut recv))
        .await
        .context("tempo esgotado")??;
    let ClientMsg::Hello {
        version,
        room_secret,
        key,
        signature,
        profile,
    } = hello
    else {
        bail!("esperava Hello");
    };

    if version != PROTOCOL_VERSION {
        return reject(
            &conn,
            &mut send,
            "Versão do Covil diferente. Atualizem o app.",
        )
        .await;
    }
    let (secret_ok, banned) = {
        let r = sh.room.lock();
        (ct_eq(&room_secret, &r.secret), r.banned.contains(&key))
    };
    if !secret_ok {
        return reject(&conn, &mut send, "Convite inválido ou revogado.").await;
    }
    if banned {
        return reject(&conn, &mut send, "Você foi banido deste Covil.").await;
    }
    let vk = VerifyingKey::from_bytes(&key).context("chave inválida")?;
    let sig = Signature::from_slice(&signature).context("assinatura inválida")?;
    let mut signed = b"covil-hello".to_vec();
    signed.extend_from_slice(&nonce);
    if vk.verify(&signed, &sig).is_err() {
        return reject(&conn, &mut send, "Assinatura da conta inválida.").await;
    }

    // Mesma conta conectando de novo: derruba a sessão antiga.
    let old: Vec<u32> = sh
        .members
        .lock()
        .iter()
        .filter(|(_, m)| m.info.key == key)
        .map(|(id, _)| *id)
        .collect();
    for id in old {
        if let Some(m) = sh.members.lock().remove(&id) {
            m.conn.close(1u32.into(), b"reconectou");
            broadcast(&sh, ServerMsg::MemberLeft { id }, None);
        }
    }

    let id = sh.next_id.fetch_add(1, Ordering::Relaxed);
    let info = MemberInfo {
        id,
        key,
        profile: sanitize_profile(profile),
        is_host: key == sh.host_key,
        in_voice: false,
        muted: false,
        deafened: false,
        live: None,
    };

    let (tx, mut rx) = mpsc::unbounded_channel::<ServerMsg>();
    let (video_tx, mut video_rx) = mpsc::channel::<Arc<crate::screen::VideoPacket>>(4);
    let welcome = {
        let r = sh.room.lock();
        let mut members: Vec<MemberInfo> =
            sh.members.lock().values().map(|m| m.info.clone()).collect();
        members.push(info.clone());
        let start = r.history.len().saturating_sub(300);
        ServerMsg::Welcome {
            your_id: id,
            room_name: r.name.clone(),
            members,
            history: r.history[start..].to_vec(),
            emojis: r.emojis.clone(),
        }
    };
    write_frame(&mut send, &welcome).await?;
    broadcast(&sh, ServerMsg::MemberJoined(info.clone()), None);
    if let Some(bot) = sh.music.get() {
        let _ = tx.send(ServerMsg::Music(bot.state()));
    }
    sh.members.lock().insert(
        id,
        Member {
            info,
            tx,
            conn: conn.clone(),
            watching: None,
            video_tx,
        },
    );

    // Escritor de vídeo dedicado para este espectador (sem travar chat/voz).
    let conn_vid_out = conn.clone();
    let video_writer = tokio::spawn(async move {
        let mut out: Option<SendStream> = None;
        while let Some(pkt) = video_rx.recv().await {
            if out.is_none() {
                if let Ok(mut s) = conn_vid_out.open_uni().await {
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

    // Escritor: tudo que for para este membro passa por aqui.
    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let last = matches!(msg, ServerMsg::Rejected { .. } | ServerMsg::Kicked);
            if write_frame(&mut send, &msg).await.is_err() || last {
                let _ = send.finish();
                tokio::time::sleep(Duration::from_millis(300)).await;
                break;
            }
        }
    });

    // Voz e áudio da transmissão de tela: datagramas QUIC repassados (mini-SFU sem atraso).
    let sh_v = sh.clone();
    let conn_v = conn.clone();
    let voice = tokio::spawn(async move {
        while let Ok(data) = conn_v.read_datagram().await {
            if data.len() < 4 || data.len() > 1400 {
                continue;
            }
            let kind = data[0];
            let payload = &data[1..];
            let members = sh_v.members.lock();
            let Some(me) = members.get(&id) else { break };
            match kind {
                DGRAM_VOICE => {
                    if !me.info.in_voice || me.info.muted {
                        continue;
                    }
                    let mut out = Vec::with_capacity(payload.len() + 4);
                    out.extend_from_slice(&id.to_le_bytes());
                    out.extend_from_slice(payload);
                    let out = bytes::Bytes::from(out);
                    for (oid, m) in members.iter() {
                        if *oid != id && m.info.in_voice && !m.info.deafened {
                            let _ = m.conn.send_datagram(out.clone());
                        }
                    }
                }
                DGRAM_STREAM_AUDIO => {
                    if me.info.live.is_none() {
                        continue;
                    }
                    let mut out = Vec::with_capacity(payload.len() + 4);
                    out.extend_from_slice(&STREAM_AUDIO_ID.to_le_bytes());
                    out.extend_from_slice(payload);
                    let out = bytes::Bytes::from(out);
                    for (oid, m) in members.iter() {
                        if *oid != id && m.watching == Some(id) && !m.info.deafened {
                            let _ = m.conn.send_datagram(out.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    });

    // Arquivos e vídeo enviados por este membro.
    let sh_f = sh.clone();
    let conn_f = conn.clone();
    let uploads = tokio::spawn(async move {
        while let Ok(mut stream) = conn_f.accept_uni().await {
            let sh_f = sh_f.clone();
            tokio::spawn(async move {
                let mut kind = [0u8; 1];
                if stream.read_exact(&mut kind).await.is_err() {
                    return;
                }
                match kind[0] {
                    UNI_FILE => {
                        let _ = receive_upload(&sh_f, id, &mut stream).await;
                    }
                    UNI_VIDEO => {
                        let _ = receive_video(&sh_f, id, &mut stream).await;
                    }
                    _ => {}
                }
            });
        }
    });

    let result = reader_loop(&sh, id, &conn, &mut recv).await;

    voice.abort();
    uploads.abort();
    video_writer.abort();
    writer.abort();
    if sh.members.lock().remove(&id).is_some() {
        broadcast(&sh, ServerMsg::MemberLeft { id }, None);
    }
    result
}

async fn receive_upload(sh: &Shared, id: u32, stream: &mut RecvStream) -> Result<()> {
    let header: FileHeader = read_frame(stream).await?;
    let file_id: u64 = rand::random();
    let path = sh.files_dir.join(format!("{file_id:016x}"));
    let mut f = tokio::fs::File::create(&path).await?;
    let mut total: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match stream.read(&mut buf).await? {
            Some(n) => {
                total += n as u64;
                if total > header.size {
                    bail!("arquivo maior que o anunciado");
                }
                f.write_all(&buf[..n]).await?;
            }
            None => break,
        }
    }
    f.flush().await?;
    if total != header.size {
        let _ = tokio::fs::remove_file(&path).await;
        bail!("envio incompleto");
    }
    let name: String = std::path::Path::new(&header.name)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| clean_text(s, 120))
        .unwrap_or_else(|| "arquivo".into());
    sh.files.lock().insert(
        file_id,
        StoredFile {
            path,
            name: name.clone(),
            size: total,
        },
    );

    let (key, author) = {
        let m = sh.members.lock();
        let Some(me) = m.get(&id) else { return Ok(()) };
        (me.info.key, me.info.profile.display_name.clone())
    };
    let thumb = header.thumb_png.filter(|t| t.len() <= 400 * 1024);
    push_message(
        sh,
        ChatMessage {
            id: 0,
            author_key: key,
            author_name: author,
            ts: now_unix(),
            text: clean_text(&header.text, MAX_TEXT),
            reply_to: None,
            edited: false,
            attachments: vec![Attachment {
                file_id,
                name,
                size: total,
                thumb_png: thumb,
            }],
            reactions: Default::default(),
            kind: MessageKind::Normal,
        },
    );
    Ok(())
}

async fn receive_video(sh: &Shared, id: u32, stream: &mut RecvStream) -> Result<()> {
    let mut last_kf_req = std::time::Instant::now() - Duration::from_secs(5);
    loop {
        let mut pkt = read_video_packet(stream).await?;
        pkt.from = id;
        let pkt = Arc::new(pkt);
        let mut dropped = false;
        let streamer_tx = {
            let members = sh.members.lock();
            for (oid, m) in members.iter() {
                if *oid != id && m.watching == Some(id) {
                    if m.video_tx.try_send(pkt.clone()).is_err() {
                        dropped = true;
                    }
                }
            }
            if dropped && last_kf_req.elapsed() >= Duration::from_millis(1500) {
                members.get(&id).map(|m| m.tx.clone())
            } else {
                None
            }
        };
        if let Some(tx) = streamer_tx {
            last_kf_req = std::time::Instant::now();
            let _ = tx.send(ServerMsg::RequestKeyframe);
        }
    }
}

async fn send_file(sh: Arc<Shared>, conn: Connection, file_id: u64) -> Result<()> {
    let (path, name, size) = {
        let files = sh.files.lock();
        let f = files
            .get(&file_id)
            .context("arquivo não está mais disponível")?;
        (f.path.clone(), f.name.clone(), f.size)
    };
    let mut out = conn.open_uni().await?;
    out.write_all(&[UNI_FILE]).await?;
    write_frame(
        &mut out,
        &FileHeader {
            file_id,
            name,
            size,
            thumb_png: None,
            text: String::new(),
        },
    )
    .await?;
    let mut f = tokio::fs::File::open(path).await?;
    tokio::io::copy(&mut f, &mut out).await?;
    out.finish()?;
    out.stopped().await.ok();
    Ok(())
}

fn update_member(sh: &Shared, id: u32, f: impl FnOnce(&mut MemberInfo)) {
    let info = {
        let mut m = sh.members.lock();
        let Some(me) = m.get_mut(&id) else { return };
        f(&mut me.info);
        me.info.clone()
    };
    broadcast(sh, ServerMsg::MemberUpdated(info), None);
}

async fn reader_loop(
    sh: &Arc<Shared>,
    id: u32,
    conn: &Connection,
    recv: &mut RecvStream,
) -> Result<()> {
    loop {
        let msg: ClientMsg = read_frame(recv).await?;
        let (key, name, is_host) = {
            let m = sh.members.lock();
            let Some(me) = m.get(&id) else { return Ok(()) };
            (
                me.info.key,
                me.info.profile.display_name.clone(),
                me.info.is_host,
            )
        };
        match msg {
            ClientMsg::Hello { .. } => {}
            ClientMsg::Ping => {
                if let Some(m) = sh.members.lock().get(&id) {
                    let _ = m.tx.send(ServerMsg::Pong);
                }
            }
            ClientMsg::Music(cmd) => {
                if let Some(bot) = sh.music.get() {
                    bot.command(cmd, &name);
                }
            }
            ClientMsg::Chat { text, reply_to } => {
                let text = clean_text(&text, MAX_TEXT);
                if text.trim().is_empty() {
                    continue;
                }
                // Comandos do bot de música: /tocar, /pular, /fila...
                if let Some(cmd) = crate::music::parse_command(&text) {
                    if let Some(bot) = sh.music.get() {
                        bot.command(cmd, &name);
                    }
                    continue;
                }
                push_message(
                    sh,
                    ChatMessage {
                        id: 0,
                        author_key: key,
                        author_name: name,
                        ts: now_unix(),
                        text,
                        reply_to,
                        edited: false,
                        attachments: vec![],
                        reactions: Default::default(),
                        kind: MessageKind::Normal,
                    },
                );
            }
            ClientMsg::AnnounceStream {
                title,
                width,
                height,
                fps,
            } => {
                let title = clean_text(&title, 200);
                let live = LiveStream {
                    title: title.clone(),
                    width,
                    height,
                    fps,
                };
                update_member(sh, id, |m| m.live = Some(live));
                push_message(
                    sh,
                    ChatMessage {
                        id: 0,
                        author_key: key,
                        author_name: name,
                        ts: now_unix(),
                        text: title,
                        reply_to: None,
                        edited: false,
                        attachments: vec![],
                        reactions: Default::default(),
                        kind: MessageKind::Stream { streamer_id: id },
                    },
                );
            }
            ClientMsg::WatchStream { streamer_id } => {
                let kf_tx = {
                    let mut members = sh.members.lock();
                    if let Some(me) = members.get_mut(&id) {
                        me.watching = streamer_id;
                    }
                    streamer_id.and_then(|sid| members.get(&sid).map(|m| m.tx.clone()))
                };
                if let Some(tx) = kf_tx {
                    let _ = tx.send(ServerMsg::RequestKeyframe);
                }
            }
            ClientMsg::Edit { id: mid, text } => {
                let text = clean_text(&text, MAX_TEXT);
                let ok = {
                    let mut r = sh.room.lock();
                    match r
                        .history
                        .iter_mut()
                        .find(|m| m.id == mid && m.author_key == key)
                    {
                        Some(m) => {
                            m.text = text.clone();
                            m.edited = true;
                            true
                        }
                        None => false,
                    }
                };
                if ok {
                    broadcast(sh, ServerMsg::MessageEdited { id: mid, text }, None);
                }
            }
            ClientMsg::Delete { id: mid } => {
                let ok = {
                    let mut r = sh.room.lock();
                    let before = r.history.len();
                    r.history
                        .retain(|m| !(m.id == mid && (m.author_key == key || is_host)));
                    before != r.history.len()
                };
                if ok {
                    broadcast(sh, ServerMsg::MessageDeleted { id: mid }, None);
                }
            }
            ClientMsg::React { id: mid, emoji, on } => {
                let emoji = clean_text(&emoji, 40);
                if emoji.is_empty() {
                    continue;
                }
                let reactions = {
                    let mut r = sh.room.lock();
                    r.history.iter_mut().find(|m| m.id == mid).map(|m| {
                        let list = m.reactions.entry(emoji.clone()).or_default();
                        list.retain(|k| *k != key);
                        if on {
                            list.push(key);
                        }
                        if list.is_empty() {
                            m.reactions.remove(&emoji);
                        }
                        m.reactions.clone()
                    })
                };
                if let Some(reactions) = reactions {
                    broadcast(sh, ServerMsg::Reactions { id: mid, reactions }, None);
                }
            }
            ClientMsg::Typing => broadcast(sh, ServerMsg::Typing { id }, Some(id)),
            ClientMsg::UpdateProfile(p) => {
                let p = sanitize_profile(p);
                update_member(sh, id, |m| m.profile = p);
            }
            ClientMsg::EndStream => {
                update_member(sh, id, |m| m.live = None);
            }
            ClientMsg::VoiceState {
                in_voice,
                muted,
                deafened,
            } => {
                update_member(sh, id, |m| {
                    m.in_voice = in_voice;
                    m.muted = muted;
                    m.deafened = deafened;
                    if !in_voice {
                        m.live = None;
                    }
                });
            }
            ClientMsg::AddEmoji { name, png } => {
                let name: String = name
                    .to_lowercase()
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .take(32)
                    .collect();
                if name.len() < 2 || png.len() > MAX_EMOJI || image::load_from_memory(&png).is_err()
                {
                    continue;
                }
                let emoji = CustomEmoji {
                    name: name.clone(),
                    png,
                    added_by: key,
                };
                let ok = {
                    let mut r = sh.room.lock();
                    r.emojis.retain(|e| e.name != name);
                    if r.emojis.len() < MAX_EMOJIS {
                        r.emojis.push(emoji.clone());
                        true
                    } else {
                        false
                    }
                };
                if ok {
                    broadcast(sh, ServerMsg::EmojiAdded(emoji), None);
                }
            }
            ClientMsg::RemoveEmoji { name } => {
                let ok = {
                    let mut r = sh.room.lock();
                    let before = r.emojis.len();
                    r.emojis
                        .retain(|e| !(e.name == name && (e.added_by == key || is_host)));
                    before != r.emojis.len()
                };
                if ok {
                    broadcast(sh, ServerMsg::EmojiRemoved { name }, None);
                }
            }
            ClientMsg::RequestFile { file_id } => {
                let sh2 = sh.clone();
                let conn2 = conn.clone();
                tokio::spawn(async move {
                    let _ = send_file(sh2, conn2, file_id).await;
                });
            }
            ClientMsg::Kick { id: target } => {
                if !is_host || target == id {
                    continue;
                }
                let removed = sh.members.lock().remove(&target);
                if let Some(m) = removed {
                    sh.room.lock().banned.push(m.info.key);
                    let _ = m.tx.send(ServerMsg::Kicked);
                    let c = m.conn.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        c.close(2u32.into(), b"banido");
                    });
                    broadcast(sh, ServerMsg::MemberLeft { id: target }, None);
                }
            }
        }
    }
}
