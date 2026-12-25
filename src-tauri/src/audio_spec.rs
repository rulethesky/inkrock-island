// 音频视图「声浪」数据源：WASAPI 回环采集（系统输出混音）→ FFT 分频带 → 事件推送
//
// 思路：不用假随机动画，直接抓系统正在播放的声音（loopback = 把扬声器输出当麦克风录），
// 每 ~45ms 取最近 1024 采样做 FFT，映射成 16 个对数频带（60Hz~14kHz）的 0..1 能量，
// 通过 audio://spec 推给前端画镜像柱状声浪。没有音频设备/初始化失败时线程静默退出，
// 前端 1.5s 收不到包会自动回退本地伪谱（保证云桌面/无声卡环境也有动效）。

use serde::Serialize;
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

pub const BANDS: usize = 16;
const FFT_N: usize = 1024;
const FRAME_MS: u128 = 45;
const RING_CAP: usize = 4096;

#[derive(Serialize, Clone)]
struct SpecPayload {
    b: Vec<f32>,
}

/// 后台线程：启动回环采集；失败（无输出设备等）就安静返回
pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || loop {
        if let Err(e) = run_once(&app) {
            eprintln!("[inkrock][spec] loopback stopped: {e}");
        }
        std::thread::sleep(Duration::from_millis(1500));
    });
}

#[inline]
fn push_sample(ring: &mut VecDeque<f32>, s: f32) {
    if ring.len() >= RING_CAP {
        ring.pop_front();
    }
    ring.push_back(s);
}

fn run_once(app: &AppHandle) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumr: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("enum:{e}"))?;
        let dev = enumr
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("dev:{e}"))?;
        let client: IAudioClient = dev
            .Activate::<IAudioClient>(CLSCTX_ALL, None)
            .map_err(|e| format!("act:{e}"))?;
        let fmt = client.GetMixFormat().map_err(|e| format!("fmt:{e}"))?;
        if fmt.is_null() {
            return Err("fmt:null".into());
        }
        let f = &*fmt;
        let tag = f.wFormatTag as u32;
        let ch = f.nChannels as usize;
        let sr = f.nSamplesPerSec;
        let block = f.nBlockAlign as usize;
        let bits = f.wBitsPerSample as usize;
        let mut is_float = tag == 3;
        if tag == 0xFFFE {
            // WAVEFORMATEXTENSIBLE：SubFormat GUID 位于偏移 24，前 2 字节 3 = IEEE float
            let p = fmt as *const u8;
            let sub = std::slice::from_raw_parts(p.add(24), 2);
            is_float = u16::from_le_bytes([sub[0], sub[1]]) == 3;
        }
        if ch == 0 || block == 0 || sr == 0 {
            return Err(format!("badformat ch={ch} block={block} sr={sr}"));
        }
        let float32 = is_float && bits == 32;
        let pcm16 = !is_float && bits == 16;
        if !float32 && !pcm16 {
            return Err(format!("unsupported format tag={tag:#x} bits={bits}"));
        }

        // 回环初始化：共享模式 + LOOPBACK，1s 缓冲
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                10_000_000,
                0,
                fmt,
                None,
            )
            .map_err(|e| format!("init:{e}"))?;
        let cap: IAudioCaptureClient = client.GetService().map_err(|e| format!("svc:{e}"))?;
        client.Start().map_err(|e| format!("start:{e}"))?;

        let mut ring: VecDeque<f32> = VecDeque::with_capacity(RING_CAP);
        let mut env = [0f32; BANDS];
        let mut fresh = false;
        let mut last_emit = Instant::now() - Duration::from_millis(FRAME_MS as u64);
        let mut was_audible = false; // 上一帧是否在出声（只发下降沿那一帧全 0）

        loop {
            // 把当前所有数据包排干
            loop {
                let next = match cap.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(_) => return Err("packet-size".into()),
                };
                if next == 0 {
                    break;
                }
                let mut ptr: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                if cap
                    .GetBuffer(&mut ptr, &mut frames, &mut flags, None, None)
                    .is_err()
                {
                    return Err("getbuffer".into());
                }
                if frames > 0 {
                    if flags & 2 == 0 && !ptr.is_null() {
                        let n = frames as usize;
                        let data = std::slice::from_raw_parts(ptr, n * block);
                        if float32 {
                            for fr in 0..n {
                                let mut s = 0f32;
                                for c in 0..ch {
                                    let o = fr * block + c * 4;
                                    if o + 4 <= data.len() {
                                        s += f32::from_le_bytes([
                                            data[o],
                                            data[o + 1],
                                            data[o + 2],
                                            data[o + 3],
                                        ]);
                                    }
                                }
                                push_sample(&mut ring, s / ch as f32);
                            }
                        } else {
                            for fr in 0..n {
                                let mut s = 0f32;
                                for c in 0..ch {
                                    let o = fr * block + c * 2;
                                    if o + 2 <= data.len() {
                                        s += i16::from_le_bytes([data[o], data[o + 1]]) as f32
                                            / 32768.0;
                                    }
                                }
                                push_sample(&mut ring, s / ch as f32);
                            }
                        }
                        fresh = true;
                    }
                    let _ = cap.ReleaseBuffer(frames);
                }
            }

            if last_emit.elapsed().as_millis() >= FRAME_MS {
                last_emit = Instant::now();
                if fresh {
                    fresh = false;
                    let bands = compute_bands(&ring, sr);
                    for k in 0..BANDS {
                        let t = if bands[k] < 0.05 { 0.0 } else { bands[k] };
                        if t > env[k] {
                            env[k] += (t - env[k]) * 0.62;
                        } else {
                            env[k] = env[k] * 0.80 + t * 0.20;
                        }
                    }
                } else {
                    // 没有新数据（静音/未播放）：自然衰减到 0
                    for k in 0..BANDS {
                        env[k] *= 0.86;
                        if env[k] < 0.006 {
                            env[k] = 0.0;
                        }
                    }
                }
                // 静音静默：旧实现无论有没有声音都 22 帧/秒 emit 全 0 频带，
                // 无音乐时纯属 IPC/GC 空转。改为只在出声时广播；有声→静音下降沿
                // 补发一帧全 0 让前端柱体落地，之后停发（前端 1.5s 无实时能量自动切伪谱）。
                let audible = env.iter().any(|v| *v > 0.006);
                if audible || was_audible {
                    let payload = SpecPayload { b: env.to_vec() };
                    let _ = app.emit("audio://spec", &payload);
                }
                was_audible = audible;
            } else {
                std::thread::sleep(Duration::from_millis(6));
            }
        }
    }
}

/// 取环形缓冲最近 FFT_N 个采样 → FFT 幅度 → 16 个对数频带能量 0..1
fn compute_bands(ring: &VecDeque<f32>, sample_rate: u32) -> [f32; BANDS] {
    let mut buf = [0f32; FFT_N];
    let n = ring.len().min(FFT_N);
    let skip = ring.len() - n;
    for (i, s) in ring.iter().skip(skip).enumerate() {
        buf[FFT_N - n + i] = *s;
    }
    let mag = fft_mag(&buf);

    let sr = sample_rate as f32;
    let nyq = sr / 2.0;
    let fmin = 60f32.min(nyq * 0.2).max(20.0);
    let fmax = 14000f32.min(nyq * 0.92);
    let bin_hz = sr / FFT_N as f32;
    let mut out = [0f32; BANDS];
    for k in 0..BANDS {
        let f0 = fmin * (fmax / fmin).powf(k as f32 / BANDS as f32);
        let f1 = fmin * (fmax / fmin).powf((k + 1) as f32 / BANDS as f32);
        let b0 = ((f0 / bin_hz).floor() as usize).clamp(1, FFT_N / 2 - 1);
        let b1 = ((f1 / bin_hz).ceil() as usize).clamp(b0 + 1, FFT_N / 2);
        let mut peak = 0f32;
        for b in b0..b1 {
            if mag[b] > peak {
                peak = mag[b];
            }
        }
        // Hann 窗相干增益 0.5：幅度归一后取 dB，-52dB..-6dB 映射 0..1
        let amp = peak / (FFT_N as f32 / 4.0);
        let db = 20.0 * (amp + 1e-6).log10();
        out[k] = ((db + 52.0) / 46.0).clamp(0.0, 1.0);
    }
    out
}

/// 1024 点基 2 原位 FFT（Hann 窗），返回前半幅度谱
fn fft_mag(samples: &[f32; FFT_N]) -> [f32; FFT_N / 2] {
    let mut re = [0f32; FFT_N];
    let mut im = [0f32; FFT_N];
    let denom = (FFT_N - 1) as f32;
    for i in 0..FFT_N {
        let w = 0.5 * (1.0 - (2.0 * PI * i as f32 / denom).cos());
        re[i] = samples[i] * w;
    }
    // 位反转置换
    let mut j = 0usize;
    for i in 0..FFT_N {
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
        let mut bit = FFT_N >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
    }
    // 蝶形
    let mut len = 2usize;
    while len <= FFT_N {
        let half = len / 2;
        let ang = -2.0 * PI / len as f32;
        let (ws, wc) = (ang.sin(), ang.cos());
        let mut i = 0;
        while i < FFT_N {
            let (mut wr, mut wi) = (1f32, 0f32);
            for k in 0..half {
                let a = i + k;
                let b = a + half;
                let tr = re[b] * wr - im[b] * wi;
                let ti = re[b] * wi + im[b] * wr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nwr = wr * wc - wi * ws;
                wi = wr * ws + wi * wc;
                wr = nwr;
            }
            i += len;
        }
        len <<= 1;
    }
    let mut mag = [0f32; FFT_N / 2];
    for i in 0..FFT_N / 2 {
        mag[i] = (re[i] * re[i] + im[i] * im[i]).sqrt();
    }
    mag
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_detects_tone_band() {
        // 1kHz 正弦（幅度 0.4）应落在对应频带且明显高于其它带
        let sr = 48000u32;
        let mut ring: VecDeque<f32> = VecDeque::new();
        for i in 0..FFT_N {
            ring.push_back(0.4 * (2.0 * PI * 1000.0 * i as f32 / sr as f32).sin());
        }
        let bands = compute_bands(&ring, sr);
        let (mut best_k, mut best_v) = (0usize, 0f32);
        for (k, v) in bands.iter().enumerate() {
            if *v > best_v {
                best_v = *v;
                best_k = k;
            }
        }
        let f_center = 60.0f32 * (14000.0f32 / 60.0f32).powf((best_k as f32 + 0.5) / BANDS as f32);
        assert!(best_v > 0.5, "band peak too low: {best_v}");
        assert!(
            (f_center - 1000.0).abs() < 600.0,
            "peak band {best_k} center {f_center}Hz"
        );
        // 静音输入能量应为 0
        let ring2: VecDeque<f32> = std::iter::repeat(0.0).take(FFT_N).collect();
        let b2 = compute_bands(&ring2, sr);
        assert!(b2.iter().all(|v| *v < 0.05), "silence should be zero: {b2:?}");
    }
}
