//! Codificador H.264 por hardware (GPU) via Windows Media Foundation.
//!
//! Usa automaticamente o chip dedicado de vídeo da placa do usuário:
//! - NVIDIA -> NVENC (NVIDIA H.264 Encoder MFT)
//! - AMD    -> AMF   (AMD H.264 Hardware MFT Encoder)
//! - Intel  -> QuickSync (Intel Quick Sync Video H.264 Encoder MFT)
//!
//! Se o PC não tiver encoder de hardware compatível, `GpuH264Encoder::new` retorna `Err`
//! e o `screen.rs` cai automaticamente no OpenH264 multi-thread na CPU.

use anyhow::{anyhow, bail, Result};
use std::mem::ManuallyDrop;
use windows::core::{Interface, GUID, VARIANT};
use windows::Win32::Media::DirectShow::ICodecAPI;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

fn pack_u64(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

fn friendly_badge(raw: &str) -> String {
    let low = raw.to_lowercase();
    if low.contains("nvidia") || low.contains("nvenc") {
        "GPU • NVENC".into()
    } else if low.contains("amd") || low.contains("amf") || low.contains("radeon") {
        "GPU • AMF".into()
    } else if low.contains("intel") || low.contains("quick") || low.contains("qsv") {
        "GPU • Intel".into()
    } else {
        "GPU • H.264".into()
    }
}

pub struct GpuH264Encoder {
    mft: IMFTransform,
    codec_api: Option<ICodecAPI>,
    event_gen: Option<IMFMediaEventGenerator>,
    provides_samples: bool,
    out_buf_size: u32,
    width: u32,
    height: u32,
    frame_duration_hns: i64,
    pts_hns: i64,
    need_inputs: u32,
    have_outputs: u32,
    pub badge: String,
}

impl GpuH264Encoder {
    pub fn new(width: u32, height: u32, fps: u32, bitrate_bps: u32) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)
                .map_err(|e| anyhow!("MFStartup: {e}"))?;

            let out_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };
            let mut raw_activates: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count: u32 = 0;
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                None,
                Some(&out_info),
                &mut raw_activates,
                &mut count,
            )
            .map_err(|e| anyhow!("MFTEnumEx: {e}"))?;

            if count == 0 || raw_activates.is_null() {
                bail!("nenhum encoder H.264 de GPU encontrado");
            }

            let slice = std::slice::from_raw_parts_mut(raw_activates, count as usize);
            let mut activates: Vec<IMFActivate> = Vec::with_capacity(count as usize);
            for slot in slice.iter_mut() {
                if let Some(a) = slot.take() {
                    activates.push(a);
                }
            }
            CoTaskMemFree(Some(raw_activates as *const std::ffi::c_void));

            let mut last_err = anyhow!("nenhum encoder de GPU inicializou");
            for act in activates {
                let name = Self::read_friendly_name(&act).unwrap_or_default();
                match Self::init_activate(&act, &name, width, height, fps, bitrate_bps) {
                    Ok(enc) => return Ok(enc),
                    Err(e) => {
                        let _ = act.ShutdownObject();
                        last_err = e;
                    }
                }
            }
            Err(last_err)
        }
    }

    unsafe fn read_friendly_name(act: &IMFActivate) -> Option<String> {
        let len = act.GetStringLength(&MFT_FRIENDLY_NAME_Attribute).ok()? as usize;
        let mut buf = vec![0u16; len + 1];
        act.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, None).ok()?;
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16(&buf[..end]).ok()
    }

    unsafe fn init_activate(
        act: &IMFActivate,
        name: &str,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
    ) -> Result<Self> {
        let mft: IMFTransform = act
            .ActivateObject()
            .map_err(|e| anyhow!("ActivateObject({name}): {e}"))?;

        let mut is_async = false;
        if let Ok(attrs) = mft.GetAttributes() {
            if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                let _ = attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1);
                is_async = true;
            }
        }

        let codec_api: Option<ICodecAPI> = mft.cast().ok();
        if let Some(api) = &codec_api {
            let v_low = VARIANT::from(true);
            let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &v_low);
            let v_rc = VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32);
            let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &v_rc);
            let v_gop = VARIANT::from(fps.max(1) * 2);
            let _ = api.SetValue(&CODECAPI_AVEncMPVGOPSize, &v_gop);
        }

        // 1. Configura o tipo de saída (H.264)
        let out_type = MFCreateMediaType()?;
        out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)?;
        out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height))?;
        out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps.max(1), 1))?;
        out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
        mft.SetOutputType(0, &out_type, 0)
            .map_err(|e| anyhow!("SetOutputType({name}): {e}"))?;

        // 2. Configura o tipo de entrada (NV12)
        let in_type = MFCreateMediaType()?;
        in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height))?;
        in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps.max(1), 1))?;
        mft.SetInputType(0, &in_type, 0)
            .map_err(|e| anyhow!("SetInputType({name}): {e}"))?;

        let stream_info = mft.GetOutputStreamInfo(0)?;
        let provides_samples =
            (stream_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
        let out_buf_size = stream_info.cbSize.max(512 * 1024);

        let event_gen: Option<IMFMediaEventGenerator> = if is_async {
            mft.cast().ok()
        } else {
            None
        };

        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

        Ok(Self {
            mft,
            codec_api,
            event_gen,
            provides_samples,
            out_buf_size,
            width,
            height,
            frame_duration_hns: 10_000_000 / fps.max(1) as i64,
            pts_hns: 0,
            need_inputs: 0,
            have_outputs: 0,
            badge: friendly_badge(name),
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    unsafe fn drain_events_nonblocking(&mut self) {
        let Some(gen) = &self.event_gen else { return };
        while let Ok(ev) = gen.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
            if let Ok(t) = ev.GetType() {
                if t == METransformNeedInput.0 as u32 {
                    self.need_inputs += 1;
                } else if t == METransformHaveOutput.0 as u32 {
                    self.have_outputs += 1;
                }
            }
        }
    }

    /// Codifica um quadro NV12 na GPU e retorna `(bytes_h264, is_keyframe)`.
    pub fn encode_nv12(
        &mut self,
        nv12: &[u8],
        force_keyframe: bool,
    ) -> Result<Option<(Vec<u8>, bool)>> {
        unsafe {
            if force_keyframe {
                if let Some(api) = &self.codec_api {
                    let v = VARIANT::from(1u32);
                    let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &v);
                }
            }

            // Em MFTs assíncronos (NVENC/AMF), aguarda o sinal METransformNeedInput.
            if let Some(gen) = &self.event_gen {
                self.drain_events_nonblocking();
                let mut spins = 0;
                while self.need_inputs == 0 && spins < 8 {
                    if let Ok(ev) = gen.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)) {
                        if let Ok(t) = ev.GetType() {
                            if t == METransformNeedInput.0 as u32 {
                                self.need_inputs += 1;
                            } else if t == METransformHaveOutput.0 as u32 {
                                self.have_outputs += 1;
                            }
                        }
                    } else {
                        break;
                    }
                    spins += 1;
                }
                if self.need_inputs == 0 {
                    return Ok(None);
                }
                self.need_inputs -= 1;
            }

            let buf = MFCreateMemoryBuffer(nv12.len() as u32)?;
            let mut dst_ptr: *mut u8 = std::ptr::null_mut();
            buf.Lock(&mut dst_ptr, None, None)?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), dst_ptr, nv12.len());
            buf.Unlock()?;
            buf.SetCurrentLength(nv12.len() as u32)?;

            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(self.pts_hns)?;
            sample.SetSampleDuration(self.frame_duration_hns)?;
            self.pts_hns += self.frame_duration_hns;

            self.mft.ProcessInput(0, &sample, 0)?;

            // Em MFTs assíncronos, coleta o METransformHaveOutput (se disponível).
            if self.event_gen.is_some() {
                self.drain_events_nonblocking();
                if self.have_outputs == 0 {
                    if let Some(gen) = &self.event_gen {
                        for _ in 0..4 {
                            if let Ok(ev) = gen.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)) {
                                if let Ok(t) = ev.GetType() {
                                    if t == METransformNeedInput.0 as u32 {
                                        self.need_inputs += 1;
                                    } else if t == METransformHaveOutput.0 as u32 {
                                        self.have_outputs += 1;
                                        break;
                                    }
                                }
                            } else {
                                break;
                            }
                        }
                    }
                }
                if self.have_outputs == 0 {
                    return Ok(None);
                }
                self.have_outputs -= 1;
            }

            let out_sample = if self.provides_samples {
                None
            } else {
                let s = MFCreateSample()?;
                let b = MFCreateMemoryBuffer(self.out_buf_size)?;
                s.AddBuffer(&b)?;
                Some(s)
            };

            let mut out_data = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(out_sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status: u32 = 0;
            let res = self.mft.ProcessOutput(0, &mut out_data, &mut status);
            let produced = out_data[0].pSample.take();
            let _ = out_data[0].pEvents.take();

            if let Err(e) = res {
                if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT {
                    return Ok(None);
                }
                return Err(anyhow!("ProcessOutput: {e}"));
            }

            let Some(sample) = produced else {
                return Ok(None);
            };
            let keyframe = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            let mbuf = sample.ConvertToContiguousBuffer()?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            let mut cur_len: u32 = 0;
            mbuf.Lock(&mut ptr, None, Some(&mut cur_len))?;
            let bytes = std::slice::from_raw_parts(ptr, cur_len as usize).to_vec();
            mbuf.Unlock()?;

            if bytes.is_empty() {
                return Ok(None);
            }
            Ok(Some((bytes, keyframe)))
        }
    }
}

impl Drop for GpuH264Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

// Garante que `GUID` importado não gere aviso se não usado diretamente.
const _: Option<GUID> = None;
