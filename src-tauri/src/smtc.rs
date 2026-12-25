// 音频数据源：Windows SMTC（GlobalSystemMediaTransportControlsSessionManager）
// 读取当前会话的标题/歌手/进度/播放状态，并下发 播放暂停/上一首/下一首/快进。
//
// 稳定性关键（血泪教训）：SMTC 的 RequestAsync()?.get() 在云桌面/媒体服务
// 无响应时会【无限期挂起】。若命令同步跑在主线程，一次挂起 = 整个 IPC
// 通道死锁（所有 invoke、UIA、窗口消息全停）。因此所有 SMTC 命令：
// 1. async 化（跑在 tauri 线程池，不占主线程）；
// 2. spawn_blocking 内执行，外层 1.5s 超时兜底——超时返回默认值，
//    绝不让挂起扩散。

use serde::Serialize;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Mgr,
    GlobalSystemMediaTransportControlsSessionMediaProperties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

#[derive(Serialize, Clone, Default)]
pub struct AudioState {
    pub active: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    /// 播放程序名（exe 去后缀）与图标（data:image/png;base64）
    pub app: String,
    pub app_icon: String,
    /// 封面指纹（title|artist|duration）与封面 data URL（仅 key 变化时返回，省 IPC 流量）
    pub cover_key: String,
    pub cover: String,
}

/// WinRT DateTime 纪元（1601-01-01 UTC）到 Unix 纪元（1970-01-01 UTC）的毫秒差
const WIN_EPOCH_TO_UNIX_MS: i64 = 116_444_736_000_000_000 / 10_000;

/// windows::core::Error -> String 统一转换
fn werr<T>(r: windows::core::Result<T>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}

fn manager() -> windows::core::Result<Mgr> {
    unsafe {
        // 线程池线程未初始化 COM 时初始化 MTA；已初始化返回 S_FALSE 同样放行
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        Mgr::RequestAsync()?.get()
    }
}

/* ---------- 超时保护壳：阻塞任务放线程池，1.5s 强制返回 ---------- */
async fn guarded<T, F>(f: F, ms: u64, label: &str) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<T, String>>();
    tauri::async_runtime::spawn_blocking(move || {
        let _ = tx.send(f());
    });
    match tokio::time::timeout(Duration::from_millis(ms), rx).await {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => Err("channel closed".into()),
        Err(_) => {
            eprintln!("[inkrock][smtc] {label} timed out after {ms}ms");
            Err(format!("{label} timeout"))
        }
    }
}

/* ---------- 会话选择：不盲信 GetCurrentSession() ---------- */
// GetCurrentSession() 只返回系统「最后活动」的会话；多个播放器同时开着时，
// 可能选到已暂停/不报封面的那个。这里扫一遍 GetSessions()，按
// 正在播放(4) + 有标题(3) + 有缩略图(2) 打分挑最佳，最多看 6 个会话防止卡顿。
fn pick_session(mgr: &Mgr) -> Option<(Session, Option<GlobalSystemMediaTransportControlsSessionMediaProperties>)> {
    let sessions = mgr.GetSessions().ok()?;
    let n = sessions.Size().ok()?.min(6);
    let mut best: Option<(i32, Session, Option<GlobalSystemMediaTransportControlsSessionMediaProperties>)> = None;
    for i in 0..n {
        let Ok(s) = sessions.GetAt(i) else { continue };
        let playing = s
            .GetPlaybackInfo()
            .ok()
            .and_then(|p| p.PlaybackStatus().ok())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);
        let props = s
            .TryGetMediaPropertiesAsync()
            .ok()
            .and_then(|op| op.get().ok());
        let has_title = props
            .as_ref()
            .and_then(|p| p.Title().ok())
            .map(|t| !t.is_empty())
            .unwrap_or(false);
        let has_thumb = props.as_ref().and_then(|p| p.Thumbnail().ok()).is_some();
        let score = (playing as i32) * 4 + (has_title as i32) * 3 + (has_thumb as i32) * 2;
        if score == 0 {
            continue;
        }
        if best.as_ref().map(|b| score > b.0).unwrap_or(true) {
            best = Some((score, s, props));
        }
        if score >= 9 {
            break;
        }
    }
    best.map(|(_, s, p)| (s, p))
}

/* ---------- 同步实现（在线程池线程里跑） ---------- */
// 只取元数据，不读封面缩略图；封面由 smtc_state 用独立超时读取，
// 避免一次慢缩略图拖垮整个 state（2500ms）导致标题/进度一起丢失。
fn state_inner(known_app: Option<&str>) -> Result<(AudioState, Option<GlobalSystemMediaTransportControlsSessionMediaProperties>), String> {
    let mgr = werr(manager())?;
    let mut st = AudioState::default();
    // 无活动会话 -> 返回默认值（active=false），不算错误
    let (session, props_opt) = match pick_session(&mgr) {
        Some(v) => v,
        None => {
            let Ok(session) = mgr.GetCurrentSession() else {
                return Ok((st, None));
            };
            let props = session
                .TryGetMediaPropertiesAsync()
                .ok()
                .and_then(|op| op.get().ok());
            (session, props)
        }
    };
    let props = match props_opt {
        Some(p) => p,
        None => werr(werr(session.TryGetMediaPropertiesAsync())?.get())?,
    };
    // 注：windows 0.58 中 WinRT 接口方法本身已非 unsafe
    st.title = props.Title().map(|s| s.to_string()).unwrap_or_default();
    st.artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
    st.active = !st.title.is_empty();

    // 时间轴归一：SMTC 的 Position/EndTime 是「LastUpdatedTime 那一刻的快照」，
    // 多数播放器（尤其浏览器/视频客户端）只在 播放/暂停/seek/切集 时才刷新一次，
    // 播放中并不逐秒改写 Position —— 旧实现直接回报快照值，前端每秒轮询又把
    // 插值锚点重置回同一个旧值，进度条只能原地抖动，无法跟着视频实时前进。
    // 正确口径（SMTC 规范）：当前位置 = Position + (Now - LastUpdatedTime) × 1.0
    // （仅在 Playing 时外推）；时长 = EndTime - StartTime，缺失时退回 MaxSeekTime。
    let mut last_updated_ms: i64 = 0;
    let mut duration_ms = 0i64;
    let mut pos_ms = 0i64;
    if let Ok(tl) = session.GetTimelineProperties() {
        let start_ms = tl.StartTime().map(|s| s.Duration / 10_000).unwrap_or(0);
        let end_ms = tl.EndTime().map(|e| e.Duration / 10_000).unwrap_or(0);
        let max_seek_ms = tl.MaxSeekTime().map(|m| m.Duration / 10_000).unwrap_or(0);
        pos_ms = tl.Position().map(|p| p.Duration / 10_000).unwrap_or(0) - start_ms;
        if end_ms > start_ms {
            duration_ms = end_ms - start_ms;
        } else if max_seek_ms > 0 {
            duration_ms = max_seek_ms;
        }
        if pos_ms < 0 {
            pos_ms = 0;
        }
        // 外推基准：LastUpdatedTime 为 UTC 100ns 计数（1601-01-01 纪元）
        last_updated_ms = tl.LastUpdatedTime().map(|t| t.UniversalTime / 100_000 - WIN_EPOCH_TO_UNIX_MS).unwrap_or(0);
    }
    if let Ok(info) = session.GetPlaybackInfo() {
        if let Ok(stat) = info.PlaybackStatus() {
            st.playing = stat == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        }
    }
    if st.playing && last_updated_ms > 0 {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let delta = now_ms - last_updated_ms;
        // 只接受合理窗口内的差值：0 值/未来时间/严重过期（播放器长时间不刷新时间轴）
        // 一律不外推，避免快照时间戳异常时进度突然跳一大截
        if (0..=6 * 3600 * 1000).contains(&delta) {
            pos_ms += delta;
        }
    }
    if duration_ms > 0 {
        pos_ms = pos_ms.min(duration_ms);
    }
    st.position_ms = pos_ms;
    st.duration_ms = duration_ms;

    // ---- 播放程序（AUMID → 进程 exe → 图标）----
    let aumid = session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if let Some((name, exe)) = find_app_cached(&aumid) {
        st.app = name;
        // 前端已持有该程序图标 → 跳过图标 base64 克隆与每秒下发（knownApp）
        if known_app != Some(st.app.as_str()) {
            st.app_icon = crate::privacy::icon_for(&exe);
        }
    }
    // ---- 封面指纹（实际读取在 smtc_state 中独立超时进行；不在此处克隆封面）----
    st.cover_key = format!(
        "{}|{}|{}",
        st.title.to_lowercase(),
        st.artist.to_lowercase(),
        st.duration_ms
    );
    Ok((st, Some(props)))
}

/* ---------- 封面：SMTC 缩略图 → data URL ---------- */
// 缓存纪律：只缓存「成功读到」的封面；失败不写成功缓存，改为 3s 短 TTL 负缓存，
// 避免播放器刚切歌时缩略图尚未就绪被永久记住，也避免每轮轮询都重复读流。
struct CoverCache {
    key: String,
    data: String,
    fail_key: String,
    fail_at: Option<Instant>,
}
static COVER_CACHE: Mutex<CoverCache> = Mutex::new(CoverCache {
    key: String::new(),
    data: String::new(),
    fail_key: String::new(),
    fail_at: None,
});
const COVER_MAX_BYTES: usize = 32 * 1024 * 1024;
const COVER_FAIL_TTL_MS: u64 = 3000;

fn cached_cover(key: &str) -> Option<String> {
    let g = COVER_CACHE.lock().unwrap();
    if g.key == key && !g.data.is_empty() {
        Some(g.data.clone())
    } else {
        None
    }
}

fn cover_recently_failed(key: &str) -> bool {
    let g = COVER_CACHE.lock().unwrap();
    g.fail_key == key
        && g.fail_at
            .map(|t| (t.elapsed().as_millis() as u64) < COVER_FAIL_TTL_MS)
            .unwrap_or(false)
}

fn mark_cover_fail(key: &str) {
    let mut g = COVER_CACHE.lock().unwrap();
    g.fail_key = key.to_string();
    g.fail_at = Some(Instant::now());
}

fn read_cover(
    props: &GlobalSystemMediaTransportControlsSessionMediaProperties,
    key: &str,
) -> String {
    if let Some(data) = cached_cover(key) {
        return data;
    }
    let read = || -> Option<Vec<u8>> {
        let thumb = props.Thumbnail().ok()?;
        let stream = thumb.OpenReadAsync().ok()?.get().ok()?;
        let size = stream.Size().ok()? as usize;
        if size == 0 || size > COVER_MAX_BYTES {
            return None;
        }
        let input = stream.GetInputStreamAt(0).ok()?;
        let reader = windows::Storage::Streams::DataReader::CreateDataReader(&input).ok()?;
        let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()? as usize;
        if loaded == 0 {
            return None;
        }
        let mut buf = vec![0u8; loaded];
        reader.ReadBytes(&mut buf).ok()?;
        Some(buf)
    };
    let Some(buf) = read() else {
        mark_cover_fail(key);
        return String::new();
    };
    let mime = if buf.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        "image/png"
    } else if buf.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if buf.starts_with(b"GIF8") {
        "image/gif"
    } else if buf.starts_with(b"RIFF") {
        "image/webp"
    } else if buf.starts_with(b"BM") {
        "image/bmp"
    } else {
        "image/jpeg"
    };
    let data = format!("data:{};base64,{}", mime, crate::notif::b64_encode(&buf));
    let mut g = COVER_CACHE.lock().unwrap();
    *g = CoverCache {
        key: key.to_string(),
        data: data.clone(),
        fail_key: String::new(),
        fail_at: None,
    };
    data
}

/* ---------- AUMID → 播放器进程：缓存最近一次结果 ---------- */
// state_inner 每秒执行一次；旧实现每次都 CreateToolhelp32Snapshot 扫全部进程 +
// OpenProcess 读映像路径。同一 AUMID 下缓存命中即可，切播放器时才重新扫描。
static AUMID_CACHE: Mutex<Option<(String, Option<(String, String)>)>> = Mutex::new(None);

fn find_app_cached(aumid: &str) -> Option<(String, String)> {
    {
        let g = AUMID_CACHE.lock().unwrap();
        if let Some((k, v)) = &*g {
            if k == aumid {
                return v.clone();
            }
        }
    }
    let r = find_app_for_aumid(aumid);
    *AUMID_CACHE.lock().unwrap() = Some((aumid.to_string(), r.clone()));
    r
}

/* ---------- AUMID → 运行中的播放器进程（名字 + exe 全路径） ---------- */
fn find_app_for_aumid(aumid: &str) -> Option<(String, String)> {
    if aumid.is_empty() {
        return None;
    }
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let a = aumid.trim().trim_matches('"');
    let core = a.rsplit(['\\', '/']).next().unwrap_or(a);
    let core = core.strip_suffix(".exe").unwrap_or(core).to_lowercase();
    if std::path::Path::new(a).is_file() {
        let leaf = std::path::Path::new(a)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        return Some((leaf, a.to_string()));
    }
    if core.len() < 3 {
        return None;
    }
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut best: Option<(u8, String, String)> = None;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let exe_name = String::from_utf16_lossy(&pe.szExeFile)
                    .trim_end_matches('\0')
                    .to_lowercase();
                let stem = exe_name.strip_suffix(".exe").unwrap_or(&exe_name);
                // 精确同名 > 一方包含另一方（AUMID 常带产品长名，如 Netease.CloudMusic_xxx）
                let rank = if stem == core || exe_name == core {
                    Some(3u8)
                } else if stem.len() >= 4 && core.contains(stem) {
                    Some(2)
                } else {
                    None
                };
                if let Some(r) = rank {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID)
                    {
                        let mut buf = [0u16; 520];
                        let mut n = buf.len() as u32;
                        let ok = QueryFullProcessImageNameW(
                            h,
                            PROCESS_NAME_WIN32,
                            windows::core::PWSTR(buf.as_mut_ptr()),
                            &mut n,
                        )
                        .is_ok();
                        let _ = windows::Win32::Foundation::CloseHandle(h);
                        if ok && n > 0 {
                            let full = String::from_utf16_lossy(&buf[..n as usize]);
                            let leaf = full.rsplit(['\\', '/']).next().unwrap_or(&full);
                            let leaf_stem = leaf.strip_suffix(".exe").unwrap_or(leaf).to_string();
                            if best.as_ref().map(|b| r > b.0).unwrap_or(true) {
                                best = Some((r, leaf_stem, full));
                            }
                            if r == 3 {
                                break;
                            }
                        }
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
        best.map(|(_, n, e)| (n, e))
    }
}

/* ---------- 歌词：多平台兜底（QQ 音乐 → 酷狗 → 网易云），LRC 带缓存 ---------- */
static LYRIC_CACHE: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 整首歌找歌词的总预算（超时即放弃当前平台，交给下一个）
const LYRIC_TOTAL_MS: u64 = 9500;

fn url_enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(*b as char),
            _ => o.push_str(&format!("%{:02X}", b)),
        }
    }
    o
}

fn http_get(url: &str, referer: &str, timeout_ms: u64) -> Result<String, String> {
    let resp = ureq::get(url)
        .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .set("Referer", referer)
        .timeout(Duration::from_millis(timeout_ms))
        .call()
        .map_err(|e| e.to_string())?;
    resp.into_string().map_err(|e| e.to_string())
}

fn html_unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let semi = tail.find(';').filter(|&e| e <= 8);
        if let Some(e) = semi {
            let ent = &tail[1..e];
            let ch = match ent {
                "apos" => Some('\''),
                "quot" => Some('"'),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "nbsp" => Some(' '),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => {
                    ent[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(c) = ch {
                out.push(c);
                rest = &tail[e + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/* ---- 候选匹配打分（多平台共用）：宁缺毋滥，防止《夜曲》配成《默(Live)》这类误匹配 ---- */

fn norm_name(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .replace('\u{3000}', " ")
        .replace('（', "(")
        .replace('）', ")")
        .replace('【', "(")
        .replace('】', ")")
        .replace('[', "(")
        .replace(']', ")")
}

fn base_name(s: &str) -> String {
    let cut = s.find('(').unwrap_or(s.len());
    s[..cut].trim().to_string()
}

fn artist_score(na: &str, ca: &str) -> i32 {
    let na = na.trim().to_lowercase();
    if na.is_empty() {
        return 0;
    }
    let clean = |s: &str| -> String {
        let mut o = String::new();
        for c in s.to_lowercase().chars() {
            match c {
                '，' | ',' | '、' | '&' | '×' | ';' | '；' => o.push('/'),
                ' ' | '\u{3000}' => {}
                _ => o.push(c),
            }
        }
        o.replace("feat.", "/").replace("feat", "/")
    };
    let a = clean(&na);
    let b = clean(ca);
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    if a == b {
        return 55;
    }
    let ap: Vec<&str> = a.split('/').filter(|x| !x.is_empty()).collect();
    let bp: Vec<&str> = b.split('/').filter(|x| !x.is_empty()).collect();
    if ap.iter().any(|x| bp.contains(x)) {
        return 50;
    }
    if a.contains(&b) || b.contains(&a) {
        return 22;
    }
    -30
}

fn score_song(
    title: &str,
    artist: &str,
    dur_ms: i64,
    cname: &str,
    cartist: &str,
    cdur_ms: i64,
    idx: usize,
) -> i32 {
    let nt = norm_name(title);
    let cname = norm_name(cname);
    let base = base_name(&cname);
    let mut sc: i32 = if cname == nt {
        45
    } else if base == nt {
        35
    } else if nt.len() >= 2 && (cname.contains(&nt) || nt.contains(&cname)) {
        14
    } else {
        0
    };
    // 翻唱 / 伴奏 / DJ / Live 等版本降权（歌名本身带这些词时不罚）
    if cname != nt {
        const BAD: [&str; 9] = [
            "伴奏", "钢琴", "纯音乐", "dj", "翻唱", "cover", "remix", "live", "原唱",
        ];
        if BAD.iter().any(|b| cname.contains(b)) {
            sc -= 28;
        }
    }
    sc += artist_score(artist, cartist);
    if dur_ms > 0 && cdur_ms > 0 {
        let dd = (dur_ms - cdur_ms).abs();
        if dd <= 2500 {
            sc += 40;
        } else if dd <= 6000 {
            sc += 12;
        } else if dd > 30000 {
            sc -= 25;
        }
    }
    sc - (idx.min(9) as i32)
}

/// 接受阈值：有歌手信息时要求曲名+歌手都对上（≥60）；无歌手时放宽
fn accept_score(artist: &str) -> i32 {
    if artist.trim().is_empty() { 35 } else { 60 }
}

fn lyric_queries(title: &str, artist: &str) -> Vec<String> {
    let t = title.trim();
    let a = artist.trim();
    if a.is_empty() || a.eq_ignore_ascii_case(t) {
        vec![t.to_string()]
    } else {
        vec![format!("{t} {a}"), t.to_string()]
    }
}

fn clean_lrc(s: &str) -> String {
    s.trim_start_matches('\u{feff}').trim().to_string()
}

fn time_left(t0: std::time::Instant) -> bool {
    (t0.elapsed().as_millis() as u64) + 300 < LYRIC_TOTAL_MS
}

fn json_id(v: &serde_json::Value) -> Option<String> {
    v.as_str()
        .map(|s| s.to_string())
        .or_else(|| v.as_i64().map(|n| n.to_string()))
}

/// 极简 Base64 解码（酷狗歌词接口返回 base64.content）
fn b64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    out
}

/// 源 1：QQ 音乐（smartbox 搜索 → songmid → LRC；华语版权曲命中更稳）
fn lyric_qq(title: &str, artist: &str, dur_ms: i64, t0: std::time::Instant) -> Option<String> {
    let min_sc = accept_score(artist);
    for q in lyric_queries(title, artist) {
        if !time_left(t0) {
            return None;
        }
        let url = format!(
            "https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg?key={}&format=json",
            url_enc(&q)
        );
        let Ok(body) = http_get(&url, "https://y.qq.com/", 3200) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) else { continue };
        let Some(list) = v["data"]["song"]["itemlist"].as_array() else { continue };
        let mut cands: Vec<(i32, String)> = Vec::new();
        for (i, s) in list.iter().enumerate() {
            let Some(mid) = s["mid"].as_str() else { continue };
            let sc = score_song(
                title,
                artist,
                dur_ms,
                s["name"].as_str().unwrap_or(""),
                s["singer"].as_str().unwrap_or(""),
                0,
                i,
            );
            cands.push((sc, mid.to_string()));
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0));
        for (sc, mid) in cands.into_iter().take(2) {
            if sc < min_sc {
                break;
            }
            if !time_left(t0) {
                return None;
            }
            let lu = format!(
                "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={}&format=json&nobase64=1",
                mid
            );
            let Ok(lb) = http_get(&lu, "https://y.qq.com/", 3200) else { continue };
            let Ok(lv) = serde_json::from_str::<serde_json::Value>(&lb) else { continue };
            let lrc = lv["lyric"].as_str().unwrap_or("");
            if lrc.contains('[') && lrc.len() > 20 {
                return Some(clean_lrc(&html_unescape(lrc)));
            }
        }
    }
    None
}

/// 源 2：酷狗（搜索 → krcs 取候选 → lyrics 下载 LRC；曲库最全）
fn lyric_kugou(title: &str, artist: &str, dur_ms: i64, t0: std::time::Instant) -> Option<String> {
    let min_sc = accept_score(artist);
    for q in lyric_queries(title, artist) {
        if !time_left(t0) {
            return None;
        }
        let url = format!(
            "https://mobiles.kugou.com/api/v3/search/song?keyword={}&page=1&pagesize=10",
            url_enc(&q)
        );
        let Ok(body) = http_get(&url, "https://m.kugou.com/", 3200) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) else { continue };
        let Some(info) = v["data"]["info"].as_array() else { continue };
        let mut cands: Vec<(i32, usize)> = Vec::new();
        for (i, s) in info.iter().enumerate() {
            let filename = s["filename"].as_str().unwrap_or("");
            // 酷狗 filename 惯例："歌手 - 歌名"
            let (sartist, sname) = match filename.split_once(" - ") {
                Some((a, n)) => (a, n),
                None => ("", filename),
            };
            let cdur = s["duration"].as_i64().unwrap_or(0) * 1000;
            let sc = score_song(title, artist, dur_ms, sname, sartist, cdur, i);
            cands.push((sc, i));
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0));
        for (sc, idx) in cands.into_iter().take(2) {
            if sc < min_sc {
                break;
            }
            if !time_left(t0) {
                return None;
            }
            let s = &info[idx];
            let hash = s["hash"].as_str().unwrap_or("");
            if hash.is_empty() {
                continue;
            }
            let filename = s["filename"].as_str().unwrap_or("");
            let cdur = s["duration"].as_i64().unwrap_or(0) * 1000;
            let krcs = format!(
                "https://krcs.kugou.com/search?ver=1&man=yes&client=mobi&keyword={}&duration={}&hash={}",
                url_enc(filename),
                cdur,
                url_enc(hash)
            );
            let Ok(kb) = http_get(&krcs, "https://m.kugou.com/", 3200) else { continue };
            let Ok(kv) = serde_json::from_str::<serde_json::Value>(&kb) else { continue };
            let Some(cl) = kv["candidates"].as_array() else { continue };
            for c in cl.iter().take(2) {
                let (Some(id), Some(ak)) = (json_id(&c["id"]), c["accesskey"].as_str()) else {
                    continue;
                };
                let dl = format!(
                    "https://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt=lrc&charset=utf8",
                    url_enc(&id),
                    url_enc(ak)
                );
                let Ok(db) = http_get(&dl, "https://m.kugou.com/", 3200) else { continue };
                let Ok(dv) = serde_json::from_str::<serde_json::Value>(&db) else { continue };
                let raw = b64_decode(dv["content"].as_str().unwrap_or(""));
                let lrc = clean_lrc(&String::from_utf8_lossy(&raw));
                if lrc.contains('[') && lrc.len() > 20 {
                    return Some(lrc);
                }
            }
        }
    }
    None
}

/// 源 3：网易云音乐（搜索 → song id → LRC；欧美/独立/小众曲目命中好）
fn lyric_netease(title: &str, artist: &str, dur_ms: i64, t0: std::time::Instant) -> Option<String> {
    let min_sc = accept_score(artist);
    for q in lyric_queries(title, artist) {
        if !time_left(t0) {
            return None;
        }
        let url = format!(
            "https://music.163.com/api/search/get?s={}&type=1&limit=10&offset=0",
            url_enc(&q)
        );
        let Ok(body) = http_get(&url, "https://music.163.com/", 3200) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) else { continue };
        let Some(songs) = v["result"]["songs"].as_array() else { continue };
        let mut cands: Vec<(i32, usize)> = Vec::new();
        for (i, s) in songs.iter().enumerate() {
            let cname = s["name"].as_str().unwrap_or("");
            let cartist = s["artists"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x["name"].as_str())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default();
            let cdur = s["duration"].as_i64().unwrap_or(0);
            let sc = score_song(title, artist, dur_ms, cname, &cartist, cdur, i);
            cands.push((sc, i));
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0));
        for (sc, idx) in cands.into_iter().take(2) {
            if sc < min_sc {
                break;
            }
            if !time_left(t0) {
                return None;
            }
            let s = &songs[idx];
            let Some(id) = s["id"]
                .as_i64()
                .or_else(|| s["id"].as_str().and_then(|x| x.parse().ok()))
            else {
                continue;
            };
            let lu = format!(
                "https://music.163.com/api/song/lyric?id={}&lv=1&kv=1&tv=-1",
                id
            );
            let Ok(lb) = http_get(&lu, "https://music.163.com/", 3200) else { continue };
            let Ok(lv) = serde_json::from_str::<serde_json::Value>(&lb) else { continue };
            let lrc = lv["lrc"]["lyric"].as_str().unwrap_or("");
            if lrc.contains('[') && lrc.len() > 20 {
                return Some(clean_lrc(lrc));
            }
        }
    }
    None
}

fn lyric_inner(title: &str, artist: &str, duration_ms: i64) -> Result<String, String> {
    let title = title.trim();
    if title.is_empty() {
        return Ok(String::new());
    }
    let artist = artist.trim();
    let key = format!(
        "{}|{}|{}",
        title.to_lowercase(),
        artist.to_lowercase(),
        duration_ms
    );
    if let Some(v) = LYRIC_CACHE.lock().unwrap().get(&key) {
        return Ok(v.clone());
    }
    let t0 = std::time::Instant::now();
    let sources: [(&str, fn(&str, &str, i64, std::time::Instant) -> Option<String>); 3] = [
        ("qq", lyric_qq),
        ("kugou", lyric_kugou),
        ("netease", lyric_netease),
    ];
    let mut res = String::new();
    let mut hit = "";
    for (name, f) in sources {
        if !time_left(t0) {
            break;
        }
        if let Some(lrc) = f(title, artist, duration_ms, t0) {
            res = lrc;
            hit = name;
            break;
        }
    }
    eprintln!(
        "[inkrock][lyric] '{} - {}' -> {} ({} chars, {}ms)",
        title,
        artist,
        if res.is_empty() { "none" } else { hit },
        res.len(),
        t0.elapsed().as_millis()
    );
    {
        // 单曲 LRC 数 KB，上限 80 首：长时间播放不无限增长
        let mut c = LYRIC_CACHE.lock().unwrap();
        if c.len() >= 80 {
            c.clear();
        }
        c.insert(key, res.clone());
    }
    Ok(res)
}

fn control_inner(action: String) -> Result<(), String> {
    let mgr = werr(manager())?;
    let session = werr(mgr.GetCurrentSession())?;
    match action.as_str() {
        "toggle" => {
            let _ = werr(werr(session.TryTogglePlayPauseAsync())?.get())?;
        }
        "next" => {
            let _ = werr(werr(session.TrySkipNextAsync())?.get())?;
        }
        "prev" => {
            let _ = werr(werr(session.TrySkipPreviousAsync())?.get())?;
        }
        _ => {}
    }
    Ok(())
}

fn seek_inner(pos_ms: i64) -> Result<(), String> {
    let mgr = werr(manager())?;
    let session = werr(mgr.GetCurrentSession())?;
    // TryChangePlaybackPositionAsync 参数为 100ns ticks：1ms = 10,000 ticks
    let _ = werr(werr(session.TryChangePlaybackPositionAsync(pos_ms * 10_000))?.get())?;
    Ok(())
}

fn aumid_inner() -> Result<String, String> {
    let mgr = werr(manager())?;
    let session = werr(mgr.GetCurrentSession())?;
    let aumid = session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    Ok(aumid)
}

/* ---------- 对外命令（全部带超时） ---------- */
#[tauri::command]
pub async fn smtc_state(known: Option<String>, known_app: Option<String>) -> Result<AudioState, String> {
    // 元数据 2500ms 独立预算；封面另起 1800ms 预算，慢缩略图不再连坐标题/进度
    let (mut st, props) = guarded(move || state_inner(known_app.as_deref()), 2500, "state").await?;
    if st.active {
        let key = st.cover_key.clone();
        // 前端已持有同一首歌的封面 → 直接返回，不再克隆缓存里的大字符串（旧实现每秒克隆再清空）
        if known.as_deref() == Some(key.as_str()) {
            return Ok(st);
        }
        let mut cover = cached_cover(&key);
        if cover.is_none() && !cover_recently_failed(&key) {
            if let Some(p) = props {
                let cover_key = key.clone();
                match guarded(move || Ok::<String, String>(read_cover(&p, &cover_key)), 1800, "cover").await {
                    Ok(c) if !c.is_empty() => cover = Some(c),
                    _ => mark_cover_fail(&key),
                }
            } else {
                mark_cover_fail(&key);
            }
        }
        match cover {
            Some(c) => st.cover = c,
            None => {
                st.cover.clear();
                // 用 none| 前缀标记「本首暂时无封面」：前端下一轮拿到真封面时
                // cover_key 会变化从而触发更新，且同一首歌不会反复清图
                st.cover_key = format!("none|{key}");
            }
        }
    }
    // 前端已持有同一首歌的封面 → 不再重复传大字符串
    if known.as_deref() == Some(st.cover_key.as_str()) {
        st.cover.clear();
    }
    Ok(st)
}

/// 歌词：按曲名+歌手+时长联网匹配 LRC（失败/无结果返回空串，不报错）
#[tauri::command]
pub async fn audio_lyric(
    title: String,
    artist: String,
    duration_ms: i64,
) -> Result<String, String> {
    guarded(
        move || lyric_inner(&title, &artist, duration_ms),
        13000,
        "lyric",
    )
    .await
}

#[tauri::command]
pub async fn smtc_control(action: String) -> Result<(), String> {
    guarded(move || control_inner(action), 1500, "control").await
}

/// 进度快进：跳到指定毫秒位置（音频视图进度条点击）
#[tauri::command]
pub async fn smtc_seek(pos_ms: i64) -> Result<(), String> {
    guarded(move || seek_inner(pos_ms), 1500, "seek").await
}

/// 进入对应播放程序：SMTC 会话的 SourceAppUserModelId 提取关键词，
/// 再按进程映像名匹配窗口并前置。返回 false = 未找到窗口。
#[tauri::command]
pub async fn focus_player() -> Result<bool, String> {
    let aumid = guarded(aumid_inner, 1500, "aumid").await.unwrap_or_default();
    eprintln!("[inkrock][smtc] focus_player aumid={aumid:?}");
    // AUMID → 进程映像名关键词映射（UWP/商店应用与桌面程序各一路）
    let mut keywords: Vec<&str> = vec![
        "cloudmusic", "qqmusic", "spotify", "kugou", "kuwo", "foobar2000",
        "wmplayer", "dandanplay", "itunes", "musicbee", "aimp",
    ];
    if aumid.contains("cloudmusic") || aumid.contains("netease") {
        keywords = vec!["cloudmusic", "netease"];
    } else if aumid.contains("qqmusic") || aumid.contains("tencent") {
        keywords = vec!["qqmusic"];
    } else if aumid.contains("spotify") {
        keywords = vec!["spotify"];
    } else if aumid.contains("kugou") {
        keywords = vec!["kugou"];
    } else if aumid.contains("kuwo") {
        keywords = vec!["kuwo"];
    } else if aumid.contains("foobar") {
        keywords = vec!["foobar2000"];
    }
    // AUMID 本身常含产品名（如 "Netease.CloudMusic_..."）：拆出候选关键词
    let extra: Vec<String> = aumid
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .split('_')
        .filter(|s| s.len() >= 4)
        .map(|s| s.to_string())
        .collect();
    let mut all: Vec<String> = keywords.iter().map(|s| s.to_string()).collect();
    all.extend(extra);
    let refs: Vec<&str> = all.iter().map(|s| s.as_str()).collect();
    Ok(crate::win::focus_process_by_name(&refs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64_decodes() {
        assert_eq!(b64_decode("aGVsbG8="), b"hello");
    }

    #[test]
    fn score_rejects_false_matches() {
        // 网易云搜「夜曲 周杰伦」会给出《默 (Live)》/李荣浩/周杰伦（同名歌手片段命中）——必须拒绝
        let sc = score_song("夜曲", "周杰伦", 226000, "默 (Live)", "李荣浩/周杰伦", 133290, 4);
        assert!(sc < accept_score("周杰伦"), "默(Live) 误配 sc={sc}");
        // 「晴天 (原唱 周杰伦)」/ryavocal 翻唱伴奏 → 拒
        let sc = score_song("晴天", "周杰伦", 269000, "晴天 (原唱 周杰伦)", "ryavocal", 270738, 0);
        assert!(sc < accept_score("周杰伦"), "翻唱晴天 误配 sc={sc}");
        // 正版 QQ：七里香 / 周杰伦（无时长）→ 收
        let sc = score_song("七里香", "周杰伦", 299000, "七里香", "周杰伦", 0, 0);
        assert!(sc >= 60, "七里香 sc={sc}");
        // 海外歌：Shape of You / Ed Sheeran，时长吻合 → 收
        let sc = score_song("Shape of You", "Ed Sheeran", 233000, "Shape of You", "ed sheeran", 233712, 0);
        assert!(sc >= 60, "Shape of You sc={sc}");
        // 多歌手：命中其中一段
        let sc = score_song("布拉格广场", "蔡依林", 294000, "布拉格广场", "蔡依林/周杰伦", 294600, 0);
        assert!(sc >= 60, "布拉格广场 sc={sc}");
    }

    #[test]
    #[ignore]
    fn live_lyrics_multisource() {
        let r = lyric_inner("孤勇者", "陈奕迅", 256000).unwrap();
        assert!(r.contains("[00:"), "孤勇者 lrc missing: {}", &r[..r.len().min(120)]);
        let r2 = lyric_inner("Shape of You", "Ed Sheeran", 233000).unwrap();
        assert!(r2.contains("[00:"), "shape of you lrc missing");
        let r3 = lyric_inner("夜曲", "周杰伦", 226000).unwrap();
        eprintln!("夜曲 => {} chars, head: {}", r3.len(), r3.chars().take(80).collect::<String>());
        assert!(r3.contains("[00:"), "夜曲 lrc missing");
    }

    #[test]
    #[ignore]
    fn live_sources_direct() {
        let t0 = std::time::Instant::now();
        let k = lyric_kugou("晴天", "周杰伦", 269000, t0);
        eprintln!("kugou 晴天 => {:?}", k.as_ref().map(|x| (x.len(), x.chars().take(60).collect::<String>())));
        assert!(k.map(|x| x.contains("[00:")).unwrap_or(false), "kugou 晴天 lrc missing");
        let t1 = std::time::Instant::now();
        let n = lyric_netease("Shape of You", "Ed Sheeran", 233000, t1);
        eprintln!("netease Shape of You => {:?}", n.as_ref().map(|x| (x.len(), x.chars().take(60).collect::<String>())));
        assert!(n.map(|x| x.contains("[00:")).unwrap_or(false), "netease Shape of You lrc missing");
        // 网易云无周杰伦版权：必须返回 None（不能拿翻唱/别的歌凑数）
        let t2 = std::time::Instant::now();
        let bad = lyric_netease("夜曲", "周杰伦", 226000, t2);
        eprintln!("netease 夜曲 => {:?}", bad.as_ref().map(|x| x.len()));
        assert!(bad.is_none(), "netease 夜曲 should reject wrong candidates");
    }
}
