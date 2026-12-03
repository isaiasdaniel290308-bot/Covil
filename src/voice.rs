//! Voz: captura do microfone, Opus (Rust puro), mixagem e soundboard.
//!
//! Tudo roda numa thread própria; a interface só manda comandos.

use crate::account::AudioSettings;
use crate::client::VoicePacket;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const RATE: u32 = 48_000;
pub const FRAME: usize = 960; // 20 ms

pub enum AudioCmd {
    Start {
        net: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    },
    Stop,
    Settings(AudioSettings),
    Muted(bool),
    Deafened(bool),
    UserVolume(u32, f32),
    PlayClip(Vec<f32>),
    /// Tecla de falar pressionada dentro da janela (fallback fora do Windows).
    PttHeld(bool),
    Quit,
}

#[derive(Default)]
pub struct VoiceStatus {
    pub running: bool,
    pub self_speaking: bool,
    pub input_level: f32,
    pub speaking: HashMap<u32, Instant>,
    pub error: Option<String>,
    pub input_name: String,
    pub output_name: String,
}

pub struct VoiceEngine {
    pub cmd: Sender<AudioCmd>,
    pub status: Arc<Mutex<VoiceStatus>>,
}

impl VoiceEngine {
    pub fn spawn(packets: Receiver<VoicePacket>, settings: AudioSettings) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let status = Arc::new(Mutex::new(VoiceStatus::default()));
        let st = status.clone();
        std::thread::Builder::new()
            .name("covil-voz".into())
            .spawn(move || worker(rx, packets, st, settings))
            .expect("thread de voz");
        Self { cmd: tx, status }
    }
    pub fn send(&self, c: AudioCmd) {
        let _ = self.cmd.send(c);
    }
}

impl Drop for VoiceEngine {
    fn drop(&mut self) {
        let _ = self.cmd.send(AudioCmd::Quit);
    }
}

pub fn list_devices() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let ins = host
        .input_devices()
        .map(|d| d.filter_map(|x| x.name().ok()).collect())
        .unwrap_or_default();
    let outs = host
        .output_devices()
        .map(|d| d.filter_map(|x| x.name().ok()).collect())
        .unwrap_or_default();
    (ins, outs)
}

/// Reamostrador linear simples (suficiente para voz).
pub struct Resampler {
    step: f64,
    pos: f64,
    prev: f32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self {
            step: from as f64 / to as f64,
            pos: 0.0,
            prev: 0.0,
        }
    }
    pub fn process(&mut self, input: &[f32], out: &mut VecDeque<f32>) {
        if (self.step - 1.0).abs() < 1e-9 {
            out.extend(input.iter().copied());
            return;
        }
        // pos é relativo a "prev" (índice -1) .. input
        while self.pos < input.len() as f64 {
            let i = self.pos.floor() as isize;
            let frac = (self.pos - i as f64) as f32;
            let a = if i < 0 { self.prev } else { input[i as usize] };
            let b = if i + 1 < input.len() as isize {
                input[(i + 1) as usize]
            } else {
                a
            };
            out.push_back(a + (b - a) * frac);
            self.pos += self.step;
        }
        self.pos -= input.len() as f64;
        if let Some(l) = input.last() {
            self.prev = *l;
        }
    }
}

struct Streams {
    _input: Option<cpal::Stream>,
    _output: cpal::Stream,
    mic: Arc<Mutex<VecDeque<f32>>>,
    speaker: Arc<Mutex<VecDeque<f32>>>,
}

fn find_device(host: &cpal::Host, name: &Option<String>, input: bool) -> Option<cpal::Device> {
    if let Some(n) = name {
        let list = if input {
            host.input_devices().ok()
        } else {
            host.output_devices().ok()
        };
        if let Some(mut list) = list {
            if let Some(d) = list.find(|d| d.name().ok().as_deref() == Some(n.as_str())) {
                return Some(d);
            }
        }
    }
    if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
}

fn build_input<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    mic: Arc<Mutex<VecDeque<f32>>>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let ch = cfg.channels as usize;
    let mut rs = Resampler::new(cfg.sample_rate.0, RATE);
    let mut mono = Vec::new();
    dev.build_input_stream(
        cfg,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            mono.clear();
            for frame in data.chunks(ch) {
                let s: f32 = frame.iter().map(|x| x.to_sample::<f32>()).sum::<f32>() / ch as f32;
                mono.push(s);
            }
            let mut q = mic.lock();
            rs.process(&mono, &mut q);
            let len = q.len();
            if len > RATE as usize {
                q.drain(..len - RATE as usize / 10);
            }
        },
        |e| eprintln!("erro no microfone: {e}"),
        None,
    )
}

fn build_output<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    speaker: Arc<Mutex<VecDeque<f32>>>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample + FromSample<f32>,
{
    let ch = cfg.channels as usize;
    let mut rs = Resampler::new(RATE, cfg.sample_rate.0);
    let mut staged: VecDeque<f32> = VecDeque::new();
    let mut tmp = Vec::new();
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let frames = data.len() / ch;
            if staged.len() < frames {
                let mut q = speaker.lock();
                let need =
                    ((frames - staged.len()) as f64 * RATE as f64 / rs_rate(&rs) + 2.0) as usize;
                tmp.clear();
                for _ in 0..need {
                    tmp.push(q.pop_front().unwrap_or(0.0));
                }
                drop(q);
                rs.process(&tmp, &mut staged);
            }
            for frame in data.chunks_mut(ch) {
                let s = staged.pop_front().unwrap_or(0.0);
                for x in frame.iter_mut() {
                    *x = T::from_sample(s);
                }
            }
        },
        |e| eprintln!("erro na saída de áudio: {e}"),
        None,
    )
}

fn rs_rate(rs: &Resampler) -> f64 {
    RATE as f64 / rs.step
}

fn open_input(
    s: &AudioSettings,
    mic: Arc<Mutex<VecDeque<f32>>>,
) -> Result<(cpal::Stream, String), String> {
    let host = cpal::default_host();
    let idev = find_device(&host, &s.input_device, true).ok_or("nenhum microfone encontrado")?;
    let icfg = idev
        .default_input_config()
        .map_err(|e| format!("microfone: {e}"))?;
    let ic: cpal::StreamConfig = icfg.clone().into();
    use cpal::SampleFormat as F;
    let input = match icfg.sample_format() {
        F::F32 => build_input::<f32>(&idev, &ic, mic),
        F::I16 => build_input::<i16>(&idev, &ic, mic),
        F::U16 => build_input::<u16>(&idev, &ic, mic),
        F::I32 => build_input::<i32>(&idev, &ic, mic),
        f => return Err(format!("formato de microfone não suportado: {f:?}")),
    }
    .map_err(|e| format!("microfone: {e}"))?;
    input.play().map_err(|e| e.to_string())?;
    Ok((input, idev.name().unwrap_or_default()))
}

fn open_streams(s: &AudioSettings, status: &Mutex<VoiceStatus>) -> Result<Streams, String> {
    let host = cpal::default_host();
    let odev =
        find_device(&host, &s.output_device, false).ok_or("nenhuma saída de áudio encontrada")?;
    let ocfg = odev
        .default_output_config()
        .map_err(|e| format!("saída: {e}"))?;
    let mic = Arc::new(Mutex::new(VecDeque::new()));
    let speaker = Arc::new(Mutex::new(VecDeque::new()));
    let oc: cpal::StreamConfig = ocfg.clone().into();
    use cpal::SampleFormat as F;
    let output = match ocfg.sample_format() {
        F::F32 => build_output::<f32>(&odev, &oc, speaker.clone()),
        F::I16 => build_output::<i16>(&odev, &oc, speaker.clone()),
        F::U16 => build_output::<u16>(&odev, &oc, speaker.clone()),
        F::I32 => build_output::<i32>(&odev, &oc, speaker.clone()),
        f => return Err(format!("formato de saída não suportado: {f:?}")),
    }
    .map_err(|e| format!("saída: {e}"))?;
    output.play().map_err(|e| e.to_string())?;
    // Sem microfone ainda dá para ouvir os amigos (modo só ouvinte).
    let (input, warn) = match open_input(s, mic.clone()) {
        Ok((i, name)) => {
            status.lock().input_name = name;
            (Some(i), None)
        }
        Err(e) => (None, Some(format!("{e} — você entrou só para ouvir"))),
    };
    let mut st = status.lock();
    st.output_name = odev.name().unwrap_or_default();
    st.error = warn;
    Ok(Streams {
        _input: input,
        _output: output,
        mic,
        speaker,
    })
}

#[cfg(windows)]
fn key_down(vk: u32) -> bool {
    unsafe {
        (windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk as i32) as u16
            & 0x8000)
            != 0
    }
}
#[cfg(not(windows))]
fn key_down(_vk: u32) -> bool {
    false
}

struct Peer {
    dec: opus_pure::OpusDecoder,
    queue: VecDeque<f32>,
    volume: f32,
}

fn worker(
    rx: Receiver<AudioCmd>,
    packets: Receiver<VoicePacket>,
    status: Arc<Mutex<VoiceStatus>>,
    mut settings: AudioSettings,
) {
    let mut streams: Option<Streams> = None;
    let mut net: Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>> = None;
    let mut encoder: Option<opus_pure::OpusEncoder> = None;
    let mut muted = false;
    let mut deafened = false;
    let mut ptt_window = false;
    let mut peers: HashMap<u32, Peer> = HashMap::new();
    let mut volumes: HashMap<u32, f32> = HashMap::new();
    let mut clips: Vec<(Vec<f32>, usize)> = Vec::new();
    let mut hangover = Instant::now() - Duration::from_secs(5);
    let mut packet_buf = vec![0u8; opus_pure::MAX_PACKET_BYTES];
    let mut frame = vec![0f32; FRAME];
    let mut decoded = vec![0f32; FRAME * 6];

    loop {
        // Comandos
        match rx.recv_timeout(Duration::from_millis(4)) {
            Ok(cmd) => match cmd {
                AudioCmd::Quit => return,
                AudioCmd::Start { net: n } => {
                    streams = None;
                    match open_streams(&settings, &status) {
                        Ok(s) => {
                            streams = Some(s);
                            net = Some(n);
                            let mut e = opus_pure::OpusEncoder::new(
                                RATE as i32,
                                1,
                                opus_pure::Application::Voip,
                            )
                            .expect("opus");
                            e.bitrate_bps = (settings.bitrate_kbps.clamp(16, 256) * 1000) as i32;
                            e.use_inband_fec = true;
                            e.packet_loss_perc = 5;
                            encoder = Some(e);
                            status.lock().running = true;
                        }
                        Err(e) => {
                            let mut st = status.lock();
                            st.running = false;
                            st.error = Some(e);
                        }
                    }
                }
                AudioCmd::Stop => {
                    streams = None;
                    net = None;
                    encoder = None;
                    peers.clear();
                    clips.clear();
                    let mut st = status.lock();
                    st.running = false;
                    st.self_speaking = false;
                    st.speaking.clear();
                }
                AudioCmd::Settings(s) => {
                    let device_changed = s.input_device != settings.input_device
                        || s.output_device != settings.output_device;
                    settings = s;
                    if let Some(e) = encoder.as_mut() {
                        e.bitrate_bps = (settings.bitrate_kbps.clamp(16, 256) * 1000) as i32;
                    }
                    if device_changed && streams.is_some() {
                        match open_streams(&settings, &status) {
                            Ok(s) => streams = Some(s),
                            Err(e) => status.lock().error = Some(e),
                        }
                    }
                }
                AudioCmd::Muted(m) => muted = m,
                AudioCmd::Deafened(d) => deafened = d,
                AudioCmd::UserVolume(id, v) => {
                    volumes.insert(id, v);
                    if let Some(p) = peers.get_mut(&id) {
                        p.volume = v;
                    }
                }
                AudioCmd::PlayClip(c) => {
                    if streams.is_some() && clips.len() < 4 {
                        clips.push((c, 0));
                    }
                }
                AudioCmd::PttHeld(h) => ptt_window = h,
            },
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }

        let Some(s) = streams.as_ref() else {
            while packets.try_recv().is_ok() {}
            continue;
        };

        // Pacotes recebidos -> decodifica para a fila de cada amigo.
        while let Ok(p) = packets.try_recv() {
            let peer = peers.entry(p.from).or_insert_with(|| Peer {
                dec: opus_pure::OpusDecoder::new(RATE as i32, 1).expect("opus"),
                queue: VecDeque::new(),
                volume: *volumes.get(&p.from).unwrap_or(&1.0),
            });
            if let Ok(n) = peer.dec.decode(&p.data, FRAME * 6, &mut decoded) {
                peer.queue.extend(decoded[..n].iter().copied());
                // Se acumulou atraso demais (>200 ms), descarta o excesso.
                let len = peer.queue.len();
                if len > RATE as usize / 5 {
                    peer.queue.drain(..len - RATE as usize / 20);
                }
            }
            status.lock().speaking.insert(p.from, Instant::now());
        }

        // Microfone -> Opus -> rede
        loop {
            {
                let mut mic = s.mic.lock();
                if mic.len() < FRAME {
                    break;
                }
                for (i, x) in mic.drain(..FRAME).enumerate() {
                    frame[i] = x * settings.input_gain;
                }
            }
            let rms = (frame.iter().map(|x| x * x).sum::<f32>() / FRAME as f32).sqrt();
            let talking = if settings.push_to_talk {
                ptt_window || key_down(settings.ptt_key)
            } else {
                if rms > settings.vad_threshold {
                    hangover = Instant::now();
                }
                !settings.noise_gate || hangover.elapsed() < Duration::from_millis(350)
            };
            let send_mic = talking && !muted;
            if !send_mic {
                frame.iter_mut().for_each(|x| *x = 0.0);
            }
            // Soundboard entra por cima da voz.
            let mut has_clip = false;
            for (clip, pos) in clips.iter_mut() {
                for x in frame.iter_mut() {
                    if *pos < clip.len() {
                        *x += clip[*pos] * settings.soundboard_volume;
                        *pos += 1;
                        has_clip = true;
                    }
                }
            }
            clips.retain(|(c, p)| *p < c.len());
            {
                let mut st = status.lock();
                st.input_level = st.input_level * 0.7 + rms * 0.3;
                st.self_speaking = send_mic;
            }
            if send_mic || has_clip {
                for x in frame.iter_mut() {
                    *x = x.clamp(-1.0, 1.0);
                }
                if let (Some(enc), Some(n)) = (encoder.as_mut(), net.as_ref()) {
                    if let Ok(len) = enc.encode(&frame, FRAME, &mut packet_buf) {
                        let _ = n.send(packet_buf[..len].to_vec());
                    }
                }
            }
        }

        // Mixagem para o alto-falante (mantém ~60 ms de buffer).
        loop {
            let mut spk = s.speaker.lock();
            if spk.len() >= FRAME * 3 {
                break;
            }
            let mut mix = [0f32; FRAME];
            if !deafened {
                for p in peers.values_mut() {
                    let n = p.queue.len().min(FRAME);
                    for (i, x) in p.queue.drain(..n).enumerate() {
                        mix[i] += x * p.volume;
                    }
                }
            }
            for x in mix.iter_mut() {
                *x = (*x * settings.output_volume).clamp(-1.0, 1.0);
            }
            spk.extend(mix.iter().copied());
        }
    }
}

/// Converte um arquivo de som (WAV ou Opus) para mono 48 kHz, até 15 s.
pub fn load_clip(path: &std::path::Path) -> anyhow::Result<Vec<f32>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let (samples, rate, channels): (Vec<f32>, u32, usize) = match ext.as_str() {
        "wav" => {
            let mut r = hound::WavReader::open(path)?;
            let spec = r.spec();
            let s: Vec<f32> = match spec.sample_format {
                hound::SampleFormat::Float => r.samples::<f32>().filter_map(|x| x.ok()).collect(),
                hound::SampleFormat::Int => {
                    let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
                    r.samples::<i32>()
                        .filter_map(|x| x.ok())
                        .map(|x| x as f32 / max)
                        .collect()
                }
            };
            (s, spec.sample_rate, spec.channels as usize)
        }
        "opus" | "ogg" => {
            let f = std::fs::File::open(path)?;
            let mut r = opus_pure::OggOpusReader::new(std::io::BufReader::new(f))?;
            let ch = r.head().channel_count as usize;
            let mut dec = opus_pure::OpusDecoder::new(48000, ch)?;
            let mut out = Vec::new();
            let mut buf = vec![0f32; 5760 * ch];
            while let Some(pkt) = r.read_packet()? {
                let n = dec.decode(&pkt.data, 5760, &mut buf)?;
                out.extend_from_slice(&buf[..n * ch]);
            }
            (out, 48000, ch)
        }
        _ => anyhow::bail!("use arquivos .wav ou .opus"),
    };
    let mono: Vec<f32> = samples
        .chunks(channels.max(1))
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    let mut rs = Resampler::new(rate, RATE);
    let mut out = VecDeque::new();
    rs.process(&mono, &mut out);
    let mut v: Vec<f32> = out.into_iter().collect();
    v.truncate(RATE as usize * 15);
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opus_roundtrip_voice() {
        let mut enc = opus_pure::OpusEncoder::new(48000, 1, opus_pure::Application::Voip).unwrap();
        enc.bitrate_bps = 96_000;
        let mut dec = opus_pure::OpusDecoder::new(48000, 1).unwrap();
        let mut pkt = vec![0u8; opus_pure::MAX_PACKET_BYTES];
        let mut out = vec![0f32; FRAME];
        let mut energy = 0.0;
        for f in 0..20 {
            let frame: Vec<f32> = (0..FRAME)
                .map(|i| {
                    ((f * FRAME + i) as f32 * 440.0 * 2.0 * std::f32::consts::PI / 48000.0).sin()
                        * 0.5
                })
                .collect();
            let n = enc.encode(&frame, FRAME, &mut pkt).unwrap();
            assert!(n > 0 && n < 1200);
            let m = dec.decode(&pkt[..n], FRAME, &mut out).unwrap();
            assert_eq!(m, FRAME);
            energy += out.iter().map(|x| x * x).sum::<f32>();
        }
        assert!(energy > 10.0);
    }

    #[test]
    fn resampler_ratio() {
        let mut r = Resampler::new(44100, 48000);
        let mut out = VecDeque::new();
        r.process(&vec![0.1; 44100], &mut out);
        assert!((out.len() as i64 - 48000).abs() < 3);
    }
}
