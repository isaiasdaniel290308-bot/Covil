//! Teste ponta a ponta: um anfitrião e dois amigos conversando de verdade
//! por QUIC no localhost (chat, reação, emoji, voz e arquivo).

use crate::account::{HostedRoom, Vault};
use crate::client::{self, NetCommand, NetEvent, VoicePacket};
use crate::invite::{self, Invite};
use crate::protocol::*;
use crossbeam_channel::Receiver;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;

fn wait<F: Fn(&NetEvent) -> bool>(rx: &Receiver<NetEvent>, f: F) -> NetEvent {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let ev = rx.recv_timeout(left).expect("evento não chegou a tempo");
        if f(&ev) {
            return ev;
        }
    }
}

fn room(secret: [u8; 16]) -> HostedRoom {
    HostedRoom {
        name: "Teste".into(),
        net_secret: invite::new_secret(),
        secret,
        history: vec![],
        emojis: vec![],
        next_msg_id: 1,
        keep_history: true,
        banned: vec![],
    }
}

fn local_invite(host: &crate::host::HostHandle, secret: [u8; 16]) -> Invite {
    let mut inv = Invite::from_endpoint("Teste", &host.addr(), secret);
    inv.addrs = host
        .endpoint
        .bound_sockets()
        .iter()
        .filter(|a| a.is_ipv4())
        .map(|a| format!("127.0.0.1:{}", a.port()))
        .collect();
    inv
}

#[test]
fn host_and_two_friends() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let host_vault = Vault::new("anfitriao");
    let a = Vault::new("ana");
    let b = Vault::new("bruno");
    let r = room([3; 16]);
    let files = std::env::temp_dir().join(format!("covil-files-{}", rand::random::<u32>()));
    let room = Arc::new(Mutex::new(r));
    let host = rt
        .block_on(crate::host::start(
            room.clone(),
            host_vault.public_key(),
            files,
        ))
        .unwrap();
    let mut inv = local_invite(&host, [3; 16]);
    inv.addrs.insert(0, "10.255.255.1:9".into());
    let rp: client::Repaint = Arc::new(|| {});

    let (ea_tx, ea) = crossbeam_channel::unbounded();
    let (va_tx, va) = crossbeam_channel::unbounded::<VoicePacket>();
    let (vida_tx, _vida) = crossbeam_channel::unbounded();
    let ca = client::connect(
        rt.handle(),
        inv.clone(),
        a.signing_key(),
        a.profile.clone(),
        ea_tx,
        va_tx,
        vida_tx,
        rp.clone(),
    );
    wait(&ea, |e| matches!(e, NetEvent::Connected { .. }));

    let (eb_tx, eb) = crossbeam_channel::unbounded();
    let (vb_tx, vb) = crossbeam_channel::unbounded::<VoicePacket>();
    let (vidb_tx, _vidb) = crossbeam_channel::unbounded();
    let cb = client::connect(
        rt.handle(),
        inv.clone(),
        b.signing_key(),
        b.profile.clone(),
        eb_tx,
        vb_tx,
        vidb_tx,
        rp.clone(),
    );
    let NetEvent::Connected { members, .. } =
        wait(&eb, |e| matches!(e, NetEvent::Connected { .. }))
    else {
        unreachable!()
    };
    assert_eq!(members.len(), 2);
    wait(&ea, |e| {
        matches!(e, NetEvent::Server(ServerMsg::MemberJoined(_)))
    });

    // chat
    cb.send(ClientMsg::Chat {
        text: "bora jogar? :gg:".into(),
        reply_to: None,
    });
    let NetEvent::Server(ServerMsg::Message(m)) = wait(&ea, |e| {
        matches!(e, NetEvent::Server(ServerMsg::Message(_)))
    }) else {
        unreachable!()
    };
    assert_eq!(m.text, "bora jogar? :gg:");
    assert_eq!(m.author_key, b.public_key());

    // reação
    ca.send(ClientMsg::React {
        id: m.id,
        emoji: "🔥".into(),
        on: true,
    });
    let NetEvent::Server(ServerMsg::Reactions { reactions, .. }) = wait(&eb, |e| {
        matches!(e, NetEvent::Server(ServerMsg::Reactions { .. }))
    }) else {
        unreachable!()
    };
    assert_eq!(reactions["🔥"], vec![a.public_key()]);

    // emoji personalizado
    let png = client::make_thumbnail(
        &{
            let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
            let mut c = std::io::Cursor::new(Vec::new());
            img.write_to(&mut c, image::ImageFormat::Png).unwrap();
            c.into_inner()
        },
        16,
    )
    .unwrap();
    ca.send(ClientMsg::AddEmoji {
        name: "gg".into(),
        png,
    });
    wait(
        &eb,
        |e| matches!(e, NetEvent::Server(ServerMsg::EmojiAdded(x)) if x.name == "gg"),
    );

    // voz: os dois entram, Ana fala, Bruno recebe
    ca.send(ClientMsg::VoiceState {
        in_voice: true,
        muted: false,
        deafened: false,
    });
    cb.send(ClientMsg::VoiceState {
        in_voice: true,
        muted: false,
        deafened: false,
    });
    wait(
        &ea,
        |e| matches!(e, NetEvent::Server(ServerMsg::MemberUpdated(m)) if m.key == b.public_key() && m.in_voice),
    );
    for _ in 0..5 {
        ca.voice.send(vec![1, 2, 3, 4, 5]).unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    let p = vb
        .recv_timeout(Duration::from_secs(5))
        .expect("voz não chegou");
    assert_eq!(p.data, vec![1, 2, 3, 4, 5]);
    assert!(va.try_recv().is_err(), "ninguém ouve a própria voz");

    // arquivo
    let dir = std::env::temp_dir().join(format!("covil-up-{}", rand::random::<u32>()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("save.bin");
    let payload: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&src, &payload).unwrap();
    ca.cmd
        .send(NetCommand::Upload {
            path: src.clone(),
            text: "meu save".into(),
        })
        .unwrap();
    let NetEvent::Server(ServerMsg::Message(fm)) = wait(
        &eb,
        |e| matches!(e, NetEvent::Server(ServerMsg::Message(m)) if !m.attachments.is_empty()),
    ) else {
        unreachable!()
    };
    let att = fm.attachments[0].clone();
    assert_eq!(att.size, payload.len() as u64);
    assert_eq!(fm.text, "meu save");
    std::env::set_var("COVIL_DATA_DIR", dir.join("dados"));
    cb.cmd
        .send(NetCommand::Download {
            file_id: att.file_id,
            name: att.name.clone(),
        })
        .unwrap();
    let NetEvent::Transfer(t) = wait(&eb, |e| matches!(e, NetEvent::Transfer(t) if t.finished))
    else {
        unreachable!()
    };
    assert!(t.error.is_none());
    let got = std::fs::read(t.path.as_ref().unwrap()).unwrap();
    assert_eq!(got, payload);
    let _ = std::fs::remove_file(t.path.unwrap());

    // histórico ficou no anfitrião
    assert_eq!(room.lock().history.len(), 2);
    host.stop();
}

#[test]
fn wrong_secret_and_wrong_identity_are_rejected() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let hv = Vault::new("h");
    let r = room([5; 16]);
    let files = std::env::temp_dir().join(format!("covil-files-{}", rand::random::<u32>()));
    let host = rt
        .block_on(crate::host::start(
            Arc::new(Mutex::new(r)),
            hv.public_key(),
            files,
        ))
        .unwrap();
    let rp: client::Repaint = Arc::new(|| {});
    let v = Vault::new("intruso");

    // segredo errado
    let inv = local_invite(&host, [6; 16]);
    let (tx, rx) = crossbeam_channel::unbounded();
    let (vtx, _vrx) = crossbeam_channel::unbounded();
    let (vidtx, _vidrx) = crossbeam_channel::unbounded();
    let _c = client::connect(
        rt.handle(),
        inv,
        v.signing_key(),
        v.profile.clone(),
        tx,
        vtx,
        vidtx,
        rp.clone(),
    );
    let NetEvent::Disconnected(reason) = wait(&rx, |e| matches!(e, NetEvent::Disconnected(_)))
    else {
        unreachable!()
    };
    assert!(reason.contains("Convite inválido"), "{reason}");

    // identidade diferente (alguém se passando pelo anfitrião)
    let mut inv = local_invite(&host, [5; 16]);
    inv.host_id = invite::public_of(&invite::new_secret());
    let (tx, rx) = crossbeam_channel::unbounded();
    let (vtx, _vrx) = crossbeam_channel::unbounded();
    let (vidtx, _vidrx) = crossbeam_channel::unbounded();
    let _c = client::connect(
        rt.handle(),
        inv,
        v.signing_key(),
        v.profile.clone(),
        tx,
        vtx,
        vidtx,
        rp,
    );
    let NetEvent::Disconnected(reason) = wait(&rx, |e| matches!(e, NetEvent::Disconnected(_)))
    else {
        unreachable!()
    };
    assert!(
        reason.to_lowercase().contains("certificado") || reason.contains("alcançar"),
        "{reason}"
    );
    host.stop();
}

/// O DJ de ponta a ponta com um yt-dlp "de mentira" (script que copia um
/// arquivo m4a gerado pelo ffmpeg): pedido → busca → download → decodificação
/// → Opus → pacotes de voz chegando no amigo que está na sala.
#[cfg(unix)]
#[test]
fn music_bot_plays_to_voice() {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
    {
        eprintln!("ffmpeg ausente: teste pulado");
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let base = std::env::temp_dir().join(format!("covil-dj-{}", rand::random::<u32>()));
    let tools = base.join("ferramentas");
    std::fs::create_dir_all(&tools).unwrap();
    let fixture = base.join("som.m4a");
    assert!(std::process::Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:duration=4",
            "-c:a",
            "aac"
        ])
        .arg(&fixture)
        .status()
        .unwrap()
        .success());
    let script = format!(
        r#"#!/bin/sh
for a in "$@"; do
  if [ "$a" = "-J" ]; then
    echo '{{"entries":[{{"id":"abc123","title":"Musica de Teste","duration":4,"channel":"Canal","url":"https://www.youtube.com/watch?v=abc123"}}]}}'
    exit 0
  fi
done
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
dir=$(dirname "$out")
cp "{}" "$dir/abc123-1.m4a"
echo "$dir/abc123-1.m4a"
"#,
        fixture.display()
    );
    std::fs::write(tools.join("yt-dlp"), script).unwrap();
    std::fs::write(tools.join("deno"), "#!/bin/sh\n").unwrap();
    for f in ["yt-dlp", "deno"] {
        std::fs::set_permissions(tools.join(f), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("COVIL_TOOLS_DIR", &tools);

    let rt = tokio::runtime::Runtime::new().unwrap();
    let hv = Vault::new("anfitriao");
    let a = Vault::new("ana");
    let host = rt
        .block_on(crate::host::start(
            Arc::new(Mutex::new(room([7; 16]))),
            hv.public_key(),
            base.join("arquivos"),
        ))
        .unwrap();
    let inv = local_invite(&host, [7; 16]);
    let rp: client::Repaint = Arc::new(|| {});
    let (etx, ev) = crossbeam_channel::unbounded();
    let (vtx, voice) = crossbeam_channel::unbounded::<VoicePacket>();
    let (vidtx, _vidrx) = crossbeam_channel::unbounded();
    let ca = client::connect(
        rt.handle(),
        inv,
        a.signing_key(),
        a.profile.clone(),
        etx,
        vtx,
        vidtx,
        rp,
    );
    wait(&ev, |e| matches!(e, NetEvent::Connected { .. }));
    ca.send(ClientMsg::VoiceState {
        in_voice: true,
        muted: false,
        deafened: false,
    });
    wait(
        &ev,
        |e| matches!(e, NetEvent::Server(ServerMsg::MemberUpdated(m)) if m.in_voice),
    );

    // pelo chat, como um amigo faria
    ca.send(ClientMsg::Chat {
        text: "/tocar musica de teste".into(),
        reply_to: None,
    });
    wait(
        &ev,
        |e| matches!(e, NetEvent::Server(ServerMsg::Message(m)) if m.text.contains("adicionou")),
    );
    wait(
        &ev,
        |e| matches!(e, NetEvent::Server(ServerMsg::Message(m)) if m.text.contains("Tocando agora")),
    );

    let mut dec = opus_pure::OpusDecoder::new(48000, 1).unwrap();
    let mut out = vec![0f32; 960];
    let mut energy = 0.0;
    let start = std::time::Instant::now();
    let mut n = 0;
    while n < 60 {
        let p = voice
            .recv_timeout(Duration::from_secs(5))
            .expect("o DJ não mandou áudio");
        assert_eq!(p.from, BOT_ID);
        let k = dec.decode(&p.data, 960, &mut out).unwrap();
        energy += out[..k].iter().map(|x| x * x).sum::<f32>();
        n += 1;
    }
    // 60 quadros de 20 ms = ~1,2 s: o ritmo é tempo real, não rajada.
    let secs = start.elapsed().as_secs_f32();
    assert!(secs > 0.9, "rápido demais: {secs}s");
    assert!(energy > 10.0, "só silêncio");

    // estado chega com a música atual; /pular encerra
    ca.send(ClientMsg::Music(MusicCmd::Skip));
    wait(
        &ev,
        |e| matches!(e, NetEvent::Server(ServerMsg::Music(st)) if st.current.is_none()),
    );
    host.stop();
    std::env::remove_var("COVIL_TOOLS_DIR");
    std::fs::remove_dir_all(base).ok();
}

#[test]
fn live_stream_appears_and_ends() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let host_vault = Vault::new("anfitriao");
    let a = Vault::new("ana");
    let files = std::env::temp_dir().join(format!("covil-files-{}", rand::random::<u32>()));
    let room = Arc::new(Mutex::new(room([9; 16])));
    let host = rt
        .block_on(crate::host::start(room, host_vault.public_key(), files))
        .unwrap();
    let inv = local_invite(&host, [9; 16]);
    let rp: client::Repaint = Arc::new(|| {});
    let (tx, ev) = crossbeam_channel::unbounded();
    let (vtx, _v) = crossbeam_channel::unbounded::<VoicePacket>();
    let (vidtx, _vid) = crossbeam_channel::unbounded();
    let c = client::connect(
        rt.handle(),
        inv,
        a.signing_key(),
        a.profile.clone(),
        tx,
        vtx,
        vidtx,
        rp,
    );
    let NetEvent::Connected { your_id, .. } =
        wait(&ev, |e| matches!(e, NetEvent::Connected { .. }))
    else {
        unreachable!()
    };
    c.cmd
        .send(NetCommand::Msg(ClientMsg::AnnounceStream {
            title: "Elden Ring".into(),
            width: 1280,
            height: 720,
            fps: 60,
        }))
        .unwrap();
    wait(&ev, |e| {
        matches!(e, NetEvent::Server(ServerMsg::MemberUpdated(m))
            if m.live.as_ref().is_some_and(|l| l.title == "Elden Ring" && l.fps == 60))
    });
    wait(
        &ev,
        |e| matches!(e, NetEvent::Server(ServerMsg::Message(m)) if matches!(m.kind, MessageKind::Stream { streamer_id } if streamer_id == your_id)),
    );
    c.cmd.send(NetCommand::Msg(ClientMsg::EndStream)).unwrap();
    wait(
        &ev,
        |e| matches!(e, NetEvent::Server(ServerMsg::MemberUpdated(m)) if m.key == a.public_key() && m.live.is_none()),
    );
    host.stop();
}
