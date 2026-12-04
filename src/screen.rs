//! Motor nativo de transmissão de tela do Covil (Windows Graphics Capture + OpenH264).
//!
//! Sem Piik, sem navegador embutido (WebView2) e sem downloads externos:
//! captura direto da GPU do Windows, comprime em H.264 em tempo real e trafega
//! pela própria conexão QUIC cifrada do Iroh.

use anyhow::{anyhow, Result};
use crossbeam_channel::{bounded, Receiver, Sender};
use openh264::decoder::Decoder;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
    RateControlMode, UsageType,
};
use openh264::formats::{RgbaSliceU8, YUVBuffer, YUVSource};
use openh264::OpenH264API;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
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
            Self::Light => 1_800_000,
            Self::Balanced => 3_200_000,
            Self::High => 4_500_000,
            Self::Ultra => 6_500_000,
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

/// Lista monitores e janelas visíveis capturáveis pelo Windows Graphics Capture.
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

struct CaptureFlags {
    preset: StreamPreset,
    out_tx: tokio_mpsc::Sender<VideoPacket>,
    preview: SharedFrame,
    force_keyframe: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

struct CaptureHandler {
    flags: CaptureFlags,
    encoder: Encoder,
    min_interval: Duration,
    last_frame: Instant,
    nopad_buf: Vec<u8>,
    scaled_buf: Vec<u8>,
    seq: u64,
}

impl GraphicsCaptureApiHandler for CaptureHandler {
    type Flags = CaptureFlags;
    type Error = anyhow::Error;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let p = ctx.flags.preset;
        let cfg = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(p.bitrate_bps()))
            .max_frame_rate(FrameRate::from_hz(p.fps() as f32))
            .intra_frame_period(IntraFramePeriod::from_num_frames(p.fps() as u32 * 2))
            .complexity(Complexity::Low)
            .skip_frames(true);
        let api = OpenH264API::from_source();
        let encoder =
            Encoder::with_api_config(api, cfg).map_err(|e| anyhow!("encoder H.264: {e}"))?;
        let min_interval = Duration::from_nanos(1_000_000_000 / p.fps().max(1) as u64);
        Ok(Self {
            flags: ctx.flags,
            encoder,
            min_interval,
            last_frame: Instant::now() - min_interval,
            nopad_buf: Vec::new(),
            scaled_buf: Vec::new(),
            seq: 0,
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
        if self.last_frame.elapsed() < self.min_interval {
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

        let (dst_w, dst_h) = target_dims(src_w, src_h, self.flags.preset.max_height() as usize);
        let rgba: &[u8] = if dst_w == src_w && dst_h == src_h {
            raw
        } else {
            downscale_rgba(raw, src_w, src_h, dst_w, dst_h, &mut self.scaled_buf);
            &self.scaled_buf
        };

        // Atualiza prévia local (zero custo de decodificação para quem transmite).
        self.seq += 1;
        {
            let mut slot = self.flags.preview.lock();
            match slot.as_mut() {
                Some(f) => {
                    f.width = dst_w;
                    f.height = dst_h;
                    f.rgba.clear();
                    f.rgba.extend_from_slice(rgba);
                    f.seq = self.seq;
                }
                None => {
                    *slot = Some(DecodedFrame {
                        width: dst_w,
                        height: dst_h,
                        rgba: rgba.to_vec(),
                        seq: self.seq,
                    });
                }
            }
        }
        (self.flags.repaint)();

        // Se algum espectador novo entrou ou perdeu quadro, força I-frame imediato.
        if self.flags.force_keyframe.swap(false, Ordering::AcqRel) {
            self.encoder.force_intra_frame();
        }

        let yuv = YUVBuffer::from_rgb_source(RgbaSliceU8::new(rgba, (dst_w, dst_h)));
        let bs = match self.encoder.encode(&yuv) {
            Ok(bs) => bs,
            Err(_) => return Ok(()),
        };
        let ftype = bs.frame_type();
        if matches!(ftype, FrameType::Skip | FrameType::Invalid) {
            return Ok(());
        }
        let data = bs.to_vec();
        if data.is_empty() {
            return Ok(());
        }
        let keyframe = matches!(ftype, FrameType::IDR | FrameType::I);
        let pkt = VideoPacket {
            from: 0,
            keyframe,
            width: dst_w as u16,
            height: dst_h as u16,
            data,
        };
        // Canal com capacidade pequena: se a rede estiver congestionada, descarta o quadro
        // para não acumular atraso (latência zero).
        let _ = self.flags.out_tx.try_send(pkt);
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.flags.stopped.store(true, Ordering::Relaxed);
        (self.flags.repaint)();
        Ok(())
    }
}

/// Sessão ativa de captura de tela do usuário local.
pub struct ScreenCapturer {
    control: Option<CaptureControl<CaptureHandler, anyhow::Error>>,
    pub preview: SharedFrame,
    pub force_keyframe: Arc<AtomicBool>,
    pub stopped: Arc<AtomicBool>,
    pub title: String,
    pub preset: StreamPreset,
    pub width: u16,
    pub height: u16,
}

impl ScreenCapturer {
    pub fn start(
        source: &CaptureSource,
        preset: StreamPreset,
        out_tx: tokio_mpsc::Sender<VideoPacket>,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        let preview: SharedFrame = Arc::new(Mutex::new(None));
        let force_keyframe = Arc::new(AtomicBool::new(true));
        let stopped = Arc::new(AtomicBool::new(false));
        let (sw, sh) = source.dimensions();
        let (tw, th) = target_dims(
            sw.max(16) as usize,
            sh.max(16) as usize,
            preset.max_height() as usize,
        );
        let interval = Duration::from_nanos(1_000_000_000 / preset.fps().max(1) as u64);
        let flags = CaptureFlags {
            preset,
            out_tx,
            preview: preview.clone(),
            force_keyframe: force_keyframe.clone(),
            stopped: stopped.clone(),
            repaint,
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
                    MinimumUpdateIntervalSettings::Custom(interval),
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
                    MinimumUpdateIntervalSettings::Custom(interval),
                    DirtyRegionSettings::Default,
                    ColorFormat::Rgba8,
                    flags,
                );
                CaptureHandler::start_free_threaded(settings)
                    .map_err(|e| anyhow!("falha ao capturar janela: {e}"))?
            }
        };

        Ok(Self {
            control: Some(control),
            preview,
            force_keyframe,
            stopped,
            title: source.title().to_string(),
            preset,
            width: tw as u16,
            height: th as u16,
        })
    }

    pub fn request_keyframe(&self) {
        self.force_keyframe.store(true, Ordering::Release);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
            || self.control.as_ref().is_some_and(|c| c.is_finished())
    }

    pub fn stop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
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
    pub fps_counter: Arc<AtomicU64>,
}

impl VideoDecoder {
    pub fn spawn(streamer_id: u32, repaint: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx): (Sender<VideoPacket>, Receiver<VideoPacket>) = bounded(4);
        let frame: SharedFrame = Arc::new(Mutex::new(None));
        let frame_t = frame.clone();
        let fps_counter = Arc::new(AtomicU64::new(0));
        let fps_t = fps_counter.clone();
        std::thread::Builder::new()
            .name("covil-video-dec".into())
            .spawn(move || {
                let Ok(mut dec) = Decoder::new() else { return };
                let mut seq = 0u64;
                let mut rgba_buf = Vec::new();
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
                        fps_t.fetch_add(1, Ordering::Relaxed);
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
            fps_counter,
        }
    }
}

/// Calcula dimensões pares (largura múltipla de 8 para SIMD) respeitando a altura máxima.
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

/// Redimensionamento rápido (nearest-neighbor) de RGBA para buffer reutilizável.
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
