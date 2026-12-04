//! Motor nativo de transmissão de tela do Covil (FFmpeg GPU NVENC/AMF/QSV + WASAPI).
//!
//! - Quando o FFmpeg está instalado (1 clique pelo próprio Covil), usa captura
//!   direta da GPU (`ddagrab`) + codificação de hardware (`h264_nvenc` na NVIDIA,
//!   `h264_amf` na AMD, `h264_qsv` na Intel) para 60 FPS reais com quase 0% de CPU.
//! - Se o FFmpeg ainda não estiver instalado, cai automaticamente para captura
//!   Windows Graphics Capture + OpenH264 na CPU.
//! - Captura áudio do sistema via WASAPI Process Loopback EXCLUINDO o processo do Covil.

use anyhow::{anyhow, Result};
use crossbeam_channel::{bounded, Receiver, Sender};
use openh264::decoder::Decoder;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
    RateControlMode, UsageType,
};
use openh264::formats::{YUVSlices, YUVSource};
use openh264::OpenH264API;
use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc as tokio_mpsc;
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

/// Presets de qualidade/fluidez para transmissão de tela.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamPreset {
    Light,
    Balanced,
    High,
    Ultra,
}

impl Default for StreamPreset {
    fn default() -> Self {
        Self::Balanced
    }
}

impl StreamPreset {
    pub const ALL: [StreamPreset; 4] = [
        StreamPreset::Light,
        StreamPreset::Balanced,
        StreamPreset::High,
        StreamPreset::Ultra,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "720p • 30 FPS (Leve)",
            Self::Balanced => "720p • 60 FPS (Jogos)",
            Self::High => "1080p • 30 FPS (Nítido)",
            Self::Ultra => "1080p • 60 FPS (Ultra)",
        }
    }

    pub fn max_height(self) -> u32 {
        match self {
            Self::Light | Self::Balanced => 720,
            Self::High | Self::Ultra => 1080,
        }
    }

    pub fn fps(self) -> u8 {
        match self {
            Self::Light | Self::High => 30,
            Self::Balanced | Self::Ultra => 60,
        }
    }

    pub fn bitrate_bps(self) -> u32 {
        match self {
            Self::Light => 2_000_000,
            Self::Balanced => 4_000_000,
            Self::High => 5_000_000,
            Self::Ultra => 7_500_000,
        }
    }
}

/// Fonte selecionável no seletor nativo de tela/janela do Covil.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureSource {
    Monitor {
        index: usize,
        name: String,
        width: u32,
        height: u32,
    },
    Window {
        hwnd: isize,
        title: String,
        width: u32,
        height: u32,
    },
}

impl CaptureSource {
    pub fn title(&self) -> &str {
        match self {
            Self::Monitor { name, .. } => name,
            Self::Window { title, .. } => title,
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Monitor { width, height, .. } | Self::Window { width, height, .. } => {
                (*width, *height)
            }
        }
    }
}

/// Lista monitores e janelas visíveis capturáveis.
pub fn list_sources() -> (Vec<CaptureSource>, Vec<CaptureSource>) {
    let mut monitors = Vec::new();
    if let Ok(list) = Monitor::enumerate() {
        for (i, m) in list.into_iter().enumerate() {
            let idx = i + 1;
            let raw_name = m
                .name()
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Monitor {idx}"));
            let w = m.width().unwrap_or(1920);
            let h = m.height().unwrap_or(1080);
            monitors.push(CaptureSource::Monitor {
                index: idx,
                name: format!("Tela {idx} — {raw_name}"),
                width: w,
                height: h,
            });
        }
    }

    let mut windows = Vec::new();
    if let Ok(list) = Window::enumerate() {
        for w in list {
            let Ok(title) = w.title() else { continue };
            let title = title.trim().to_string();
            if title.is_empty() || title == "Covil" || title == "Program Manager" {
                continue;
            }
            let width = w.width().unwrap_or(0).max(0) as u32;
            let height = w.height().unwrap_or(0).max(0) as u32;
            if width < 160 || height < 120 {
                continue;
            }
            let hwnd = w.as_raw_hwnd() as isize;
            windows.push(CaptureSource::Window {
                hwnd,
                title,
                width,
                height,
            });
        }
    }
    (monitors, windows)
}

/// Pacote de vídeo H.264 codificado trafegando pela rede Iroh.
#[derive(Clone, Debug)]
pub struct VideoPacket {
    pub from: u32,
    pub keyframe: bool,
    pub width: u16,
    pub height: u16,
    pub data: Vec<u8>,
}

/// Quadro RGBA pronto para virar textura no egui.
pub struct DecodedFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

pub type SharedFrame = Arc<Mutex<Option<DecodedFrame>>>;

// ------------------------- Motor GPU FFmpeg (NVENC / AMF / QSV) -------------------------

fn detect_ffmpeg_encoder() -> (&'static str, &'static str) {
    static DETECTED: OnceLock<(&'static str, &'static str)> = OnceLock::new();
    *DETECTED.get_or_init(|| {
        let candidates = [
            ("h264_nvenc", "GPU • NVENC"),
            ("h264_amf", "GPU • AMF"),
            ("h264_qsv", "GPU • Intel"),
        ];
        for (enc, badge) in candidates {
            if let Ok(mut cmd) = crate::tools::ffmpeg_command() {
                let ok = cmd
                    .args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "color=black:s=256x256:d=0.05",
                        "-frames:v",
                        "1",
                        "-c:v",
                        enc,
                        "-f",
                        "null",
                        "-",
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    return (enc, badge);
                }
            }
        }
        ("libx264", "CPU • x264")
    })
}

fn spawn_ffmpeg_capture(
    source: &CaptureSource,
    preset: StreamPreset,
    enc: &str,
) -> Result<Child> {
    let mut cmd = crate::tools::ffmpeg_command()?;
    let fps = preset.fps();
    let max_h = preset.max_height();
    let bps = preset.bitrate_bps();
    let buf = bps / 2;
    let gop = fps; // 1 keyframe por segundo: entrada instantânea para amigos sem travar

    cmd.args(["-hide_banner", "-loglevel", "error"]);

    match source {
        CaptureSource::Monitor { index, .. } => {
            let out_idx = index.saturating_sub(1);
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                &format!("ddagrab=output_idx={out_idx}:framerate={fps}:draw_mouse=1"),
                "-vf",
                &format!(
                    "hwdownload,format=bgra,scale=-2:'min({max_h},ih)':flags=fast_bilinear,format=nv12"
                ),
            ]);
        }
        CaptureSource::Window { title, .. } => {
            cmd.args([
                "-f",
                "gdigrab",
                "-framerate",
                &fps.to_string(),
                "-draw_mouse",
                "1",
                "-i",
                &format!("title={title}"),
                "-vf",
                &format!("scale=-2:'min({max_h},ih)':flags=fast_bilinear,format=nv12"),
            ]);
        }
    }

    match enc {
        "h264_nvenc" => {
            cmd.args([
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p1",
                "-tune",
                "ull",
                "-zerolatency",
                "1",
                "-rc",
                "cbr",
                "-b:v",
                &bps.to_string(),
                "-maxrate",
                &bps.to_string(),
                "-bufsize",
                &buf.to_string(),
                "-g",
                &gop.to_string(),
                "-bf",
                "0",
                "-profile:v",
                "baseline",
            ]);
        }
        "h264_amf" => {
            cmd.args([
                "-c:v",
                "h264_amf",
                "-usage",
                "ultralowlatency",
                "-quality",
                "speed",
                "-rc",
                "cbr",
                "-b:v",
                &bps.to_string(),
                "-maxrate",
                &bps.to_string(),
                "-bufsize",
                &buf.to_string(),
                "-g",
                &gop.to_string(),
                "-bf",
                "0",
                "-profile:v",
                "constrained_baseline",
            ]);
        }
        "h264_qsv" => {
            cmd.args([
                "-c:v",
                "h264_qsv",
                "-preset",
                "veryfast",
                "-b:v",
                &bps.to_string(),
                "-maxrate",
                &bps.to_string(),
                "-bufsize",
                &buf.to_string(),
                "-g",
                &gop.to_string(),
                "-bf",
                "0",
                "-profile:v",
                "baseline",
            ]);
        }
        _ => {
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-b:v",
                &bps.to_string(),
                "-maxrate",
                &bps.to_string(),
                "-bufsize",
                &buf.to_string(),
                "-g",
                &gop.to_string(),
                "-bf",
                "0",
                "-profile:v",
                "baseline",
            ]);
        }
    }

    cmd.args(["-f", "h264", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    cmd.spawn()
        .map_err(|e| anyhow!("não consegui iniciar o FFmpeg: {e}"))
}

/// Encontra o próximo start code Annex-B (`00 00 00 01` ou `00 00 01`).
fn find_start_code(buf: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut i = from;
    while i + 3 <= buf.len() {
        if buf[i] == 0 && buf[i + 1] == 0 {
            if buf[i + 2] == 1 {
                return Some((i, 3));
            }
            if i + 4 <= buf.len() && buf[i + 2] == 0 && buf[i + 3] == 1 {
                return Some((i, 4));
            }
        }
        i += 1;
    }
    None
}

fn run_ffmpeg_reader_thread(
    mut child: Child,
    width: u16,
    height: u16,
    out_tx: tokio_mpsc::Sender<VideoPacket>,
    preview_tx: Sender<VideoPacket>,
    stopped: Arc<AtomicBool>,
    live_fps: Arc<AtomicU32>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        stopped.store(true, Ordering::Relaxed);
        return;
    };

    let mut raw = vec![0u8; 64 * 1024];
    let mut acc: Vec<u8> = Vec::with_capacity(256 * 1024);
    let mut frame_buf: Vec<u8> = Vec::with_capacity(128 * 1024);
    let mut frame_has_vcl = false;
    let mut frame_is_kf = false;
    let mut fps_win = Instant::now();
    let mut fps_count = 0u32;

    while !stopped.load(Ordering::Relaxed) {
        let n = match stdout.read(&mut raw) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        acc.extend_from_slice(&raw[..n]);

        // Extrai NAL units completos do buffer acumulado.
        loop {
            let Some((start, sc_len)) = find_start_code(&acc, 0) else {
                break;
            };
            let Some((next, _)) = find_start_code(&acc, start + sc_len) else {
                if start > 0 {
                    acc.drain(..start);
                }
                break;
            };
            let nal_header_idx = start + sc_len;
            if nal_header_idx < next {
                let nal_type = acc[nal_header_idx] & 0x1F;
                let is_vcl = nal_type == 1 || nal_type == 5;
                // Se já acumulamos um frame VCL e chegou outro NAL (novo SPS/PPS/slice), fecha o frame anterior.
                if frame_has_vcl && (is_vcl || nal_type == 7 || nal_type == 8 || nal_type == 9) {
                    let data = std::mem::take(&mut frame_buf);
                    let pkt = VideoPacket {
                        from: 0,
                        keyframe: frame_is_kf,
                        width,
                        height,
                        data,
                    };
                    let _ = preview_tx.try_send(pkt.clone());
                    let _ = out_tx.try_send(pkt);
                    frame_has_vcl = false;
                    frame_is_kf = false;

                    fps_count += 1;
                    if fps_win.elapsed() >= Duration::from_secs(1) {
                        live_fps.store(fps_count, Ordering::Relaxed);
                        fps_count = 0;
                        fps_win = Instant::now();
                        repaint();
                    }
                }
                frame_buf.extend_from_slice(&acc[start..next]);
                if is_vcl {
                    frame_has_vcl = true;
                    if nal_type == 5 {
                        frame_is_kf = true;
                    }
                }
            }
            acc.drain(..next);
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    live_fps.store(0, Ordering::Relaxed);
    stopped.store(true, Ordering::Relaxed);
    repaint();
}

// ------------------------- Fallback CPU (WGC + OpenH264) -------------------------

struct RawFrame {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

struct FrameSlot {
    latest: Mutex<Option<RawFrame>>,
    notify: Condvar,
}

impl FrameSlot {
    fn new() -> Self {
        Self {
            latest: Mutex::new(None),
            notify: Condvar::new(),
        }
    }

    fn push(&self, width: usize, height: usize, src: &[u8]) {
        let mut guard = self.latest.lock();
        match guard.as_mut() {
            Some(f) => {
                f.width = width;
                f.height = height;
                f.rgba.clear();
                f.rgba.extend_from_slice(src);
            }
            None => {
                *guard = Some(RawFrame {
                    width,
                    height,
                    rgba: src.to_vec(),
                });
            }
        }
        self.notify.notify_one();
    }

    fn take_blocking(&self, stopped: &AtomicBool) -> Option<RawFrame> {
        let mut guard = self.latest.lock();
        loop {
            if let Some(f) = guard.take() {
                return Some(f);
            }
            if stopped.load(Ordering::Relaxed) {
                return None;
            }
            self.notify.wait_for(&mut guard, Duration::from_millis(50));
        }
    }
}

struct CaptureFlags {
    min_interval: Duration,
    slot: Arc<FrameSlot>,
    stopped: Arc<AtomicBool>,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

struct CaptureHandler {
    flags: CaptureFlags,
    last_frame: Instant,
    nopad_buf: Vec<u8>,
}

impl GraphicsCaptureApiHandler for CaptureHandler {
    type Flags = CaptureFlags;
    type Error = anyhow::Error;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let min_interval = ctx.flags.min_interval;
        Ok(Self {
            flags: ctx.flags,
            last_frame: Instant::now() - min_interval,
            nopad_buf: Vec::new(),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.flags.stopped.load(Ordering::Relaxed) {
            capture_control.stop();
            return Ok(());
        }
        if self.last_frame.elapsed() < self.flags.min_interval {
            return Ok(());
        }
        self.last_frame = Instant::now();

        let src_w = frame.width() as usize;
        let src_h = frame.height() as usize;
        if src_w < 16 || src_h < 16 {
            return Ok(());
        }
        let fb = match frame.buffer() {
            Ok(b) => b,
            Err(_) => return Ok(()),
        };
        let raw = fb.as_nopadding_buffer(&mut self.nopad_buf);
        self.flags.slot.push(src_w, src_h, raw);
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.flags.stopped.store(true, Ordering::Relaxed);
        self.flags.slot.notify.notify_all();
        (self.flags.repaint)();
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn run_cpu_encoder_thread(
    preset: StreamPreset,
    slot: Arc<FrameSlot>,
    out_tx: tokio_mpsc::Sender<VideoPacket>,
    preview: SharedFrame,
    force_keyframe: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    live_fps: Arc<AtomicU32>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let cfg = EncoderConfig::new()
        .usage_type(UsageType::CameraVideoRealTime)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(preset.bitrate_bps()))
        .max_frame_rate(FrameRate::from_hz(preset.fps() as f32))
        .intra_frame_period(IntraFramePeriod::from_num_frames(preset.fps() as u32 * 2))
        .complexity(Complexity::Low)
        .num_threads(4)
        .background_detection(false)
        .adaptive_quantization(false)
        .scene_change_detect(false)
        .skip_frames(true);
    let api = OpenH264API::from_source();
    let Ok(mut encoder) = Encoder::with_api_config(api, cfg) else {
        stopped.store(true, Ordering::Relaxed);
        return;
    };

    let mut y_buf: Vec<u8> = Vec::new();
    let mut u_buf: Vec<u8> = Vec::new();
    let mut v_buf: Vec<u8> = Vec::new();
    let mut preview_rgba: Vec<u8> = Vec::new();
    let mut seq = 0u64;
    let mut last_preview = Instant::now() - Duration::from_secs(1);
    let mut fps_win = Instant::now();
    let mut fps_count = 0u32;

    while let Some(raw) = slot.take_blocking(&stopped) {
        if stopped.load(Ordering::Relaxed) {
            break;
        }
        let (dst_w, dst_h) = target_dims(raw.width, raw.height, preset.max_height() as usize);

        if last_preview.elapsed() >= Duration::from_millis(30) {
            last_preview = Instant::now();
            let prev_slice: &[u8] = if dst_w == raw.width && dst_h == raw.height {
                &raw.rgba
            } else {
                downscale_rgba(&raw.rgba, raw.width, raw.height, dst_w, dst_h, &mut preview_rgba);
                &preview_rgba
            };
            seq += 1;
            {
                let mut pslot = preview.lock();
                match pslot.as_mut() {
                    Some(f) => {
                        f.width = dst_w;
                        f.height = dst_h;
                        f.rgba.clear();
                        f.rgba.extend_from_slice(prev_slice);
                        f.seq = seq;
                    }
                    None => {
                        *pslot = Some(DecodedFrame {
                            width: dst_w,
                            height: dst_h,
                            rgba: prev_slice.to_vec(),
                            seq,
                        });
                    }
                }
            }
            repaint();
        }

        if force_keyframe.swap(false, Ordering::AcqRel) {
            encoder.force_intra_frame();
        }
        downscale_rgba_to_i420(
            &raw.rgba,
            raw.width,
            raw.height,
            dst_w,
            dst_h,
            &mut y_buf,
            &mut u_buf,
            &mut v_buf,
        );
        let yuv = YUVSlices::new(
            (&y_buf, &u_buf, &v_buf),
            (dst_w, dst_h),
            (dst_w, dst_w / 2, dst_w / 2),
        );
        let Ok(bs) = encoder.encode(&yuv) else {
            continue;
        };
        let ft = bs.frame_type();
        if matches!(ft, FrameType::Skip | FrameType::Invalid) {
            continue;
        }
        let data = bs.to_vec();
        if data.is_empty() {
            continue;
        }
        let pkt = VideoPacket {
            from: 0,
            keyframe: matches!(ft, FrameType::IDR | FrameType::I),
            width: dst_w as u16,
            height: dst_h as u16,
            data,
        };
        let _ = out_tx.try_send(pkt);

        fps_count += 1;
        if fps_win.elapsed() >= Duration::from_secs(1) {
            live_fps.store(fps_count, Ordering::Relaxed);
            fps_count = 0;
            fps_win = Instant::now();
        }
    }
    live_fps.store(0, Ordering::Relaxed);
}

// ------------------------- Áudio do Sistema (WASAPI Excluindo Covil) -------------------------

fn run_system_audio_thread(
    audio_tx: tokio_mpsc::UnboundedSender<Vec<u8>>,
    stopped: Arc<AtomicBool>,
) {
    use wasapi::*;
    if initialize_mta().is_err() {
        return;
    }
    let pid = std::process::id();
    let Ok(mut client) = AudioClient::new_application_loopback_client(pid, false) else {
        return;
    };
    let format = WaveFormat::new(32, 32, SampleType::Float, 48_000, 1, None);
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: 0,
    };
    if client
        .initialize_client(&format, Direction::Capture, mode, None)
        .is_err()
    {
        return;
    }
    let Ok(h_event) = client.set_get_eventhandle() else {
        return;
    };
    let Ok(capture) = client.get_audiocaptureclient() else {
        return;
    };
    let Ok(mut enc) = opus_pure::OpusEncoder::new(48_000, 1, opus_pure::Application::Audio) else {
        return;
    };
    enc.bitrate_bps = 128_000;

    if client.start_stream().is_err() {
        return;
    }

    const FRAME_SAMPLES: usize = 960;
    const FRAME_BYTES: usize = FRAME_SAMPLES * 4;
    let mut byte_queue: VecDeque<u8> = VecDeque::with_capacity(FRAME_BYTES * 8);
    let mut pcm = [0.0f32; FRAME_SAMPLES];
    let mut out_buf = vec![0u8; opus_pure::MAX_PACKET_BYTES];

    while !stopped.load(Ordering::Relaxed) {
        let _ = h_event.wait_for_event(100);
        if stopped.load(Ordering::Relaxed) {
            break;
        }
        while let Ok(Some(frames)) = capture.get_next_packet_size() {
            if frames == 0 {
                break;
            }
            if capture.read_from_device_to_deque(&mut byte_queue).is_err() {
                break;
            }
        }
        if byte_queue.len() > FRAME_BYTES * 6 {
            let excess = byte_queue.len() - FRAME_BYTES * 2;
            byte_queue.drain(..excess - (excess % 4));
        }
        while byte_queue.len() >= FRAME_BYTES {
            let mut sum_sq = 0.0f32;
            for sample in pcm.iter_mut() {
                let b0 = byte_queue.pop_front().unwrap();
                let b1 = byte_queue.pop_front().unwrap();
                let b2 = byte_queue.pop_front().unwrap();
                let b3 = byte_queue.pop_front().unwrap();
                let v = f32::from_le_bytes([b0, b1, b2, b3]).clamp(-1.0, 1.0);
                sum_sq += v * v;
                *sample = v;
            }
            let rms = (sum_sq / FRAME_SAMPLES as f32).sqrt();
            if rms < 0.0004 {
                continue;
            }
            if let Ok(n) = enc.encode(&pcm, FRAME_SAMPLES, &mut out_buf) {
                let _ = audio_tx.send(out_buf[..n].to_vec());
            }
        }
    }
    let _ = client.stop_stream();
}

// ------------------------- Sessão de Captura -------------------------

pub struct ScreenCapturer {
    control: Option<CaptureControl<CaptureHandler, anyhow::Error>>,
    slot: Option<Arc<FrameSlot>>,
    _preview_dec: Option<VideoDecoder>,
    pub preview: SharedFrame,
    pub force_keyframe: Arc<AtomicBool>,
    pub stopped: Arc<AtomicBool>,
    pub live_fps: Arc<AtomicU32>,
    pub encoder_name: Arc<Mutex<String>>,
    pub title: String,
    pub preset: StreamPreset,
    pub with_audio: bool,
    pub width: u16,
    pub height: u16,
}

impl ScreenCapturer {
    pub fn start(
        source: &CaptureSource,
        preset: StreamPreset,
        with_audio: bool,
        out_tx: tokio_mpsc::Sender<VideoPacket>,
        audio_tx: tokio_mpsc::UnboundedSender<Vec<u8>>,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        let force_keyframe = Arc::new(AtomicBool::new(true));
        let stopped = Arc::new(AtomicBool::new(false));
        let live_fps = Arc::new(AtomicU32::new(0));
        let (sw, sh) = source.dimensions();
        let (tw, th) = target_dims(
            sw.max(16) as usize,
            sh.max(16) as usize,
            preset.max_height() as usize,
        );

        // 1) Se FFmpeg estiver instalado, usa o motor GPU (NVENC / AMF / Intel) para 60 FPS reais!
        if crate::tools::ffmpeg_installed() {
            let (enc, badge) = detect_ffmpeg_encoder();
            if let Ok(child) = spawn_ffmpeg_capture(source, preset, enc) {
                let preview_dec = VideoDecoder::spawn(0, repaint.clone());
                let preview = preview_dec.frame.clone();
                let preview_tx = preview_dec.tx.clone();
                let stop_r = stopped.clone();
                let fps_r = live_fps.clone();
                let rp_r = repaint.clone();
                let _ = std::thread::Builder::new()
                    .name("covil-ffmpeg-cap".into())
                    .spawn(move || {
                        run_ffmpeg_reader_thread(
                            child,
                            tw as u16,
                            th as u16,
                            out_tx,
                            preview_tx,
                            stop_r,
                            fps_r,
                            rp_r,
                        );
                    });
                if with_audio {
                    let stop_a = stopped.clone();
                    let _ = std::thread::Builder::new()
                        .name("covil-screen-audio".into())
                        .spawn(move || run_system_audio_thread(audio_tx, stop_a));
                }
                return Ok(Self {
                    control: None,
                    slot: None,
                    _preview_dec: Some(preview_dec),
                    preview,
                    force_keyframe,
                    stopped,
                    live_fps,
                    encoder_name: Arc::new(Mutex::new(badge.to_string())),
                    title: source.title().to_string(),
                    preset,
                    with_audio,
                    width: tw as u16,
                    height: th as u16,
                });
            }
        }

        // 2) Fallback automático (sem FFmpeg): WGC + OpenH264 multi-thread na CPU.
        let preview: SharedFrame = Arc::new(Mutex::new(None));
        let slot = Arc::new(FrameSlot::new());
        let min_interval = if preset.fps() >= 55 {
            Duration::from_millis(12)
        } else {
            Duration::from_millis(28)
        };
        let flags = CaptureFlags {
            min_interval,
            slot: slot.clone(),
            stopped: stopped.clone(),
            repaint: repaint.clone(),
        };
        let control = match source {
            CaptureSource::Monitor { index, .. } => {
                let mon = Monitor::from_index(*index)
                    .map_err(|e| anyhow!("não achei a tela {index}: {e}"))?;
                let settings = Settings::new(
                    mon,
                    CursorCaptureSettings::WithCursor,
                    DrawBorderSettings::WithoutBorder,
                    SecondaryWindowSettings::Default,
                    MinimumUpdateIntervalSettings::Default,
                    DirtyRegionSettings::Default,
                    ColorFormat::Rgba8,
                    flags,
                );
                CaptureHandler::start_free_threaded(settings)
                    .map_err(|e| anyhow!("falha ao capturar tela: {e}"))?
            }
            CaptureSource::Window { hwnd, .. } => {
                let win = Window::from_raw_hwnd(*hwnd as *mut std::ffi::c_void);
                let settings = Settings::new(
                    win,
                    CursorCaptureSettings::WithCursor,
                    DrawBorderSettings::WithoutBorder,
                    SecondaryWindowSettings::Default,
                    MinimumUpdateIntervalSettings::Default,
                    DirtyRegionSettings::Default,
                    ColorFormat::Rgba8,
                    flags,
                );
                CaptureHandler::start_free_threaded(settings)
                    .map_err(|e| anyhow!("falha ao capturar janela: {e}"))?
            }
        };

        {
            let slot_e = slot.clone();
            let prev_e = preview.clone();
            let kf_e = force_keyframe.clone();
            let stop_e = stopped.clone();
            let fps_e = live_fps.clone();
            let rp_e = repaint.clone();
            let _ = std::thread::Builder::new()
                .name("covil-video-enc".into())
                .spawn(move || {
                    run_cpu_encoder_thread(preset, slot_e, out_tx, prev_e, kf_e, stop_e, fps_e, rp_e);
                });
        }
        if with_audio {
            let stop_a = stopped.clone();
            let _ = std::thread::Builder::new()
                .name("covil-screen-audio".into())
                .spawn(move || run_system_audio_thread(audio_tx, stop_a));
        }

        Ok(Self {
            control: Some(control),
            slot: Some(slot),
            _preview_dec: None,
            preview,
            force_keyframe,
            stopped,
            live_fps,
            encoder_name: Arc::new(Mutex::new("CPU • H.264".into())),
            title: source.title().to_string(),
            preset,
            with_audio,
            width: tw as u16,
            height: th as u16,
        })
    }

    pub fn request_keyframe(&self) {
        self.force_keyframe.store(true, Ordering::Release);
    }

    pub fn current_fps(&self) -> u32 {
        self.live_fps.load(Ordering::Relaxed)
    }

    pub fn encoder_badge(&self) -> String {
        self.encoder_name.lock().clone()
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
            || self.control.as_ref().is_some_and(|c| c.is_finished())
    }

    pub fn stop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(s) = &self.slot {
            s.notify.notify_all();
        }
        if let Some(ctrl) = self.control.take() {
            let _ = ctrl.stop();
        }
    }
}

impl Drop for ScreenCapturer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Decodificador H.264 em thread dedicada para assistir à tela de um amigo sem travar a UI.
pub struct VideoDecoder {
    pub tx: Sender<VideoPacket>,
    pub frame: SharedFrame,
    pub streamer_id: u32,
    pub live_fps: Arc<AtomicU32>,
    pub total_frames: Arc<AtomicU64>,
}

impl VideoDecoder {
    pub fn spawn(streamer_id: u32, repaint: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx): (Sender<VideoPacket>, Receiver<VideoPacket>) = bounded(4);
        let frame: SharedFrame = Arc::new(Mutex::new(None));
        let frame_t = frame.clone();
        let live_fps = Arc::new(AtomicU32::new(0));
        let fps_t = live_fps.clone();
        let total_frames = Arc::new(AtomicU64::new(0));
        let tot_t = total_frames.clone();
        std::thread::Builder::new()
            .name("covil-video-dec".into())
            .spawn(move || {
                let Ok(mut dec) = Decoder::new() else { return };
                let mut seq = 0u64;
                let mut rgba_buf = Vec::new();
                let mut fps_win = Instant::now();
                let mut fps_count = 0u32;
                while let Ok(pkt) = rx.recv() {
                    if let Ok(Some(yuv)) = dec.decode(&pkt.data) {
                        let (w, h) = yuv.dimensions();
                        if w == 0 || h == 0 {
                            continue;
                        }
                        let needed = w * h * 4;
                        if rgba_buf.len() != needed {
                            rgba_buf.resize(needed, 255);
                        }
                        yuv.write_rgba8(&mut rgba_buf);
                        seq += 1;
                        tot_t.fetch_add(1, Ordering::Relaxed);
                        fps_count += 1;
                        if fps_win.elapsed() >= Duration::from_secs(1) {
                            fps_t.store(fps_count, Ordering::Relaxed);
                            fps_count = 0;
                            fps_win = Instant::now();
                        }
                        {
                            let mut slot = frame_t.lock();
                            match slot.as_mut() {
                                Some(f) => {
                                    f.width = w;
                                    f.height = h;
                                    f.rgba.clear();
                                    f.rgba.extend_from_slice(&rgba_buf);
                                    f.seq = seq;
                                }
                                None => {
                                    *slot = Some(DecodedFrame {
                                        width: w,
                                        height: h,
                                        rgba: rgba_buf.clone(),
                                        seq,
                                    });
                                }
                            }
                        }
                        repaint();
                    }
                }
            })
            .ok();
        Self {
            tx,
            frame,
            streamer_id,
            live_fps,
            total_frames,
        }
    }

    pub fn current_fps(&self) -> u32 {
        self.live_fps.load(Ordering::Relaxed)
    }
}

pub fn target_dims(src_w: usize, src_h: usize, max_h: usize) -> (usize, usize) {
    let (w, h) = if src_h > max_h {
        let w = (src_w * max_h) / src_h.max(1);
        (w, max_h)
    } else {
        (src_w, src_h)
    };
    let w = ((w / 8) * 8).max(16);
    let h = ((h / 2) * 2).max(16);
    (w, h)
}

#[allow(clippy::too_many_arguments)]
fn downscale_rgba_to_i420(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    y_out: &mut Vec<u8>,
    u_out: &mut Vec<u8>,
    v_out: &mut Vec<u8>,
) {
    let y_len = dw * dh;
    let uv_w = dw / 2;
    let uv_len = uv_w * (dh / 2);
    if y_out.len() != y_len {
        y_out.resize(y_len, 16);
    }
    if u_out.len() != uv_len {
        u_out.resize(uv_len, 128);
    }
    if v_out.len() != uv_len {
        v_out.resize(uv_len, 128);
    }
    let x_step = (sw << 16) / dw;
    let y_step = (sh << 16) / dh;
    let src_len = src.len();
    for y in 0..dh {
        let sy = (y * y_step) >> 16;
        let srow = sy * sw * 4;
        let yrow = y * dw;
        let sample_uv = (y & 1) == 0;
        let uvrow = (y >> 1) * uv_w;
        for x in 0..dw {
            let sx = (x * x_step) >> 16;
            let si = srow + sx * 4;
            if si + 3 >= src_len {
                continue;
            }
            let r = src[si] as i32;
            let g = src[si + 1] as i32;
            let b = src[si + 2] as i32;
            let luma = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
            y_out[yrow + x] = luma.clamp(0, 255) as u8;
            if sample_uv && (x & 1) == 0 {
                let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                let uvi = uvrow + (x >> 1);
                u_out[uvi] = u.clamp(0, 255) as u8;
                v_out[uvi] = v.clamp(0, 255) as u8;
            }
        }
    }
}

fn downscale_rgba(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    dst: &mut Vec<u8>,
) {
    dst.resize(dw * dh * 4, 255);
    let x_step = (sw << 16) / dw;
    let y_step = (sh << 16) / dh;
    for y in 0..dh {
        let sy = (y * y_step) >> 16;
        let srow = sy * sw * 4;
        let drow = y * dw * 4;
        for x in 0..dw {
            let sx = (x * x_step) >> 16;
            let si = srow + sx * 4;
            let di = drow + x * 4;
            if si + 4 <= src.len() {
                dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
            }
        }
    }
}
