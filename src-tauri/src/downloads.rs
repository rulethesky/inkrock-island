// 浏览器下载进度悬浮数据源：扫描 %USERPROFILE%\Downloads 中的临时下载文件
// （Chrome/Edge .crdownload、Firefox .part）与正在增长的大文件，按两次采样估算速率。
// 纯只读扫描，不触碰下载内容；无下载时返回空列表。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct DownloadItem {
    pub name: String,       // 去掉临时后缀后的文件名
    pub downloaded_mb: f64, // 已完成字节（MB）
    pub speed_kb: f64,      // 估算速率（KB/s），首次采样为 0
}

static SEEN: LazyLock<Mutex<HashMap<PathBuf, (u64, Instant)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn downloads_dir() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .ok()
        .map(|h| PathBuf::from(h).join("Downloads"))
}

#[tauri::command]
pub fn download_status() -> Vec<DownloadItem> {
    let Some(dir) = downloads_dir() else { return vec![] };
    let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
    let now = Instant::now();
    let mut seen = SEEN.lock().unwrap();
    let mut out = Vec::new();

    for ent in rd.flatten() {
        let Ok(meta) = ent.metadata() else { continue };
        if !meta.is_file() { continue; }
        let name = ent.file_name().to_string_lossy().to_string();
        let path = ent.path();
        let sz = meta.len();
        let tmp = name.ends_with(".crdownload")
            || name.ends_with(".part")
            || name.ends_with(".download");
        let prev = seen.get(&path).copied();
        let growing = prev.map(|(psz, pt)| {
            sz > psz + 1024 && now.duration_since(pt) < Duration::from_secs(45)
        }).unwrap_or(false);
        seen.insert(path, (sz, now));
        if !tmp && !growing { continue; }

        let speed_kb = match prev {
            Some((psz, pt)) => {
                let dt = now.duration_since(pt).as_secs_f64().max(0.05);
                sz.saturating_sub(psz) as f64 / 1024.0 / dt
            }
            None => 0.0,
        };
        let clean = name
            .trim_end_matches(".crdownload")
            .trim_end_matches(".part")
            .trim_end_matches(".download")
            .to_string();
        out.push(DownloadItem {
            name: clean,
            downloaded_mb: (sz as f64 / 1048576.0 * 10.0).round() / 10.0,
            speed_kb: (speed_kb * 10.0).round() / 10.0,
        });
    }
    seen.retain(|p, _| p.exists());
    out.sort_by(|a, b| b.downloaded_mb.partial_cmp(&a.downloaded_mb).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(4);
    out
}
