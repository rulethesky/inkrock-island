//! 通知 / 提醒提示音（macOS 风玻璃钟）：启动后按需合成短 WAV（44.1k/16bit/mono），
//! 用 Win32 PlaySoundW(SND_FILENAME|SND_ASYNC) 异步播放——不依赖 WebView 音频自动播放策略。
//! · notify：双音上行「叮—咚」(C6→E6)，轻快玻璃感（新消息 / 系统通知弹层）
//! · remind：三音上行 (A5→C6→E6)，更醒目（日程提醒 / 健康提醒）
//! 只写 %LOCALAPPDATA%\inkrock-island\sounds\（文件名带版本号，音色改了递增版本即可）。
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};

const SR: u32 = 44100;
const SOUND_VER: &str = "v1";

fn add_tone(buf: &mut Vec<f32>, start_ms: f32, freq: f32, amp: f32, tau_ms: f32, dur_ms: f32) {
    let start = (start_ms * SR as f32 / 1000.0).round() as usize;
    let n = (dur_ms * SR as f32 / 1000.0).round() as usize;
    if buf.len() < start + n {
        buf.resize(start + n, 0.0);
    }
    for i in 0..n {
        let t = i as f32 / SR as f32;
        let t_ms = t * 1000.0;
        let att = (i as f32 / (0.003 * SR as f32)).min(1.0); // 3ms 起音，防爆音
        let dec = (-t_ms / tau_ms).exp();
        let w = std::f32::consts::TAU * freq * t;
        // 玻璃钟音色：基频 + 泛音（泛音衰减更快）
        let s = w.sin()
            + (w * 2.0).sin() * 0.28 * (-t_ms / (tau_ms * 0.55)).exp()
            + (w * 3.0).sin() * 0.10 * (-t_ms / (tau_ms * 0.35)).exp();
        buf[start + i] += s * amp * att * dec;
    }
}

fn render(notes: &[(f32, f32, f32, f32, f32)]) -> Vec<f32> {
    let mut buf = Vec::new();
    for &(st, f, a, tau, dur) in notes {
        add_tone(&mut buf, st, f, a, tau, dur);
    }
    // 尾端 18ms 淡出 + 峰值归一化（防削波）
    let fade = (0.018 * SR as f32) as usize;
    let len = buf.len();
    for i in 0..fade.min(len) {
        let g = 1.0 - i as f32 / fade as f32;
        buf[len - 1 - i] *= g;
    }
    let peak = buf.iter().fold(0.0f32, |m, &v| m.max(v.abs())).max(1e-6);
    let k = 0.82 / peak;
    for v in &mut buf {
        *v *= k;
    }
    buf
}

fn notify_samples() -> Vec<f32> {
    render(&[
        (0.0, 1046.5, 0.55, 170.0, 460.0),
        (88.0, 1318.5, 0.62, 220.0, 540.0),
    ])
}

fn remind_samples() -> Vec<f32> {
    render(&[
        (0.0, 880.0, 0.50, 210.0, 520.0),
        (130.0, 1046.5, 0.55, 230.0, 560.0),
        (260.0, 1318.5, 0.62, 280.0, 660.0),
    ])
}

fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SR.to_le_bytes());
    out.extend_from_slice(&(SR * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn ensure_wav(name: &str, samples: &[f32]) -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    let dir = PathBuf::from(base).join("inkrock-island").join("sounds");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{name}_{SOUND_VER}.wav"));
    if !path.exists() {
        let bytes = wav_bytes(samples);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, &bytes).ok()?;
        std::fs::rename(&tmp, &path).ok()?;
    }
    Some(path)
}

/// 播放提示音：kind = "notify"（默认，新消息/通知）| "remind"（日程/健康提醒）
#[tauri::command]
pub fn play_sound(kind: Option<String>) {
    let remind = kind.as_deref() == Some("remind");
    let (name, samples) = if remind {
        ("notify_remind", remind_samples())
    } else {
        ("notify_msg", notify_samples())
    };
    let Some(path) = ensure_wav(name, &samples) else { return };
    let Some(s) = path.to_str() else { return };
    let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = PlaySoundW(
            PCWSTR(wide.as_ptr()),
            None,
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_and_tones_sane() {
        let a = notify_samples();
        let b = remind_samples();
        assert!(a.len() > 10000);
        assert!(b.len() > a.len());
        let w = wav_bytes(&a);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(w.len(), 44 + a.len() * 2);
        let peak = a.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.5 && peak <= 1.0, "peak {peak}");
        // 尾端淡出：最后 200 采样应接近 0，防爆音
        let tail = a[a.len() - 200..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(tail < 0.05, "tail {tail}");
    }
}
