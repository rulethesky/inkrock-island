// 法定节假日数据源：timor.tech 免费接口（全年接口一次拉齐）
// 缓存：%APPDATA%\inkrock-island\holidays-{year}.json，30 天过期；
// 在线接口不稳定（Cloudflare 拦截/离线）时依次兜底：
//   过期文件缓存（stale 仍可用）→ 内置 2026/2027 国务院放假安排 → 空表。
// 空结果不写内存缓存（只记 60s 失败冷却），避免一次网络失败把整年节假日锁死。

use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Serialize, Clone)]
pub struct DayInfo {
    pub holiday: bool, // true=休假日, false=补班日
    pub name: String,  // "元旦" / "春节前补班"
}

/// 内置兜底：2026 / 2027 年放假安排（来源 timor.tech 缓存快照，离线可用）
const BUILTIN_2026: &str = r#"{"holiday":{"01-01":{"holiday":true,"name":"元旦"},"01-02":{"holiday":true,"name":"元旦"},"01-03":{"holiday":true,"name":"元旦"},"01-04":{"holiday":false,"name":"元旦后补班"},"02-14":{"holiday":false,"name":"春节前补班"},"02-15":{"holiday":true,"name":"春节"},"02-16":{"holiday":true,"name":"除夕"},"02-17":{"holiday":true,"name":"初一"},"02-18":{"holiday":true,"name":"初二"},"02-19":{"holiday":true,"name":"初三"},"02-20":{"holiday":true,"name":"初四"},"02-21":{"holiday":true,"name":"初五"},"02-22":{"holiday":true,"name":"初六"},"02-23":{"holiday":true,"name":"初七"},"02-28":{"holiday":false,"name":"春节后补班"},"04-04":{"holiday":true,"name":"清明节"},"04-05":{"holiday":true,"name":"清明节"},"04-06":{"holiday":true,"name":"清明节"},"05-01":{"holiday":true,"name":"劳动节"},"05-02":{"holiday":true,"name":"劳动节"},"05-03":{"holiday":true,"name":"劳动节"},"05-04":{"holiday":true,"name":"劳动节"},"05-05":{"holiday":true,"name":"劳动节"},"05-09":{"holiday":false,"name":"劳动节后补班"},"06-19":{"holiday":true,"name":"端午节"},"06-20":{"holiday":true,"name":"端午节"},"06-21":{"holiday":true,"name":"端午节"},"09-20":{"holiday":false,"name":"国庆节前补班"},"09-25":{"holiday":true,"name":"中秋节"},"09-26":{"holiday":true,"name":"中秋节"},"09-27":{"holiday":true,"name":"中秋节"},"10-01":{"holiday":true,"name":"国庆节"},"10-02":{"holiday":true,"name":"国庆节"},"10-03":{"holiday":true,"name":"国庆节"},"10-04":{"holiday":true,"name":"国庆节"},"10-05":{"holiday":true,"name":"国庆节"},"10-06":{"holiday":true,"name":"国庆节"},"10-07":{"holiday":true,"name":"国庆节"},"10-10":{"holiday":false,"name":"国庆节后补班"}}}"#;
const BUILTIN_2027: &str = r#"{"holiday":{"01-01":{"holiday":true,"name":"元旦"},"01-02":{"holiday":true,"name":"元旦"},"01-03":{"holiday":true,"name":"元旦"},"01-31":{"holiday":false,"name":"春节前补班"},"02-05":{"holiday":true,"name":"除夕"},"02-06":{"holiday":true,"name":"初一"},"02-07":{"holiday":true,"name":"初二"},"02-08":{"holiday":true,"name":"初三"},"02-09":{"holiday":true,"name":"初四"},"02-10":{"holiday":true,"name":"初五"},"02-11":{"holiday":true,"name":"初六"},"02-12":{"holiday":true,"name":"初七"},"02-13":{"holiday":true,"name":"初八"},"02-14":{"holiday":false,"name":"春节后补班"},"04-03":{"holiday":true,"name":"清明节"},"04-04":{"holiday":true,"name":"清明节"},"04-05":{"holiday":true,"name":"清明节"},"05-01":{"holiday":true,"name":"劳动节"},"05-02":{"holiday":true,"name":"劳动节"},"05-03":{"holiday":true,"name":"劳动节"},"05-04":{"holiday":true,"name":"劳动节"},"05-05":{"holiday":true,"name":"劳动节"},"05-08":{"holiday":false,"name":"劳动节后补班"},"06-09":{"holiday":true,"name":"端午节"},"09-15":{"holiday":true,"name":"中秋节"},"09-26":{"holiday":false,"name":"国庆节前补班"},"10-01":{"holiday":true,"name":"国庆节"},"10-02":{"holiday":true,"name":"国庆节"},"10-03":{"holiday":true,"name":"国庆节"},"10-04":{"holiday":true,"name":"国庆节"},"10-05":{"holiday":true,"name":"国庆节"},"10-06":{"holiday":true,"name":"国庆节"},"10-07":{"holiday":true,"name":"国庆节"},"10-09":{"holiday":false,"name":"国庆节后补班"}}}"#;

fn builtin(year: u32) -> Option<HashMap<String, DayInfo>> {
    let raw = match year {
        2026 => BUILTIN_2026,
        2027 => BUILTIN_2027,
        _ => return None,
    };
    serde_json::from_str::<serde_json::Value>(raw).ok().map(|v| parse(&v))
}

fn cache_path(year: u32) -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(
        PathBuf::from(appdata)
            .join("inkrock-island")
            .join(format!("holidays-{year}.json")),
    )
}

fn parse(resp: &serde_json::Value) -> HashMap<String, DayInfo> {
    let mut out = HashMap::new();
    if let Some(map) = resp.get("holiday").and_then(|h| h.as_object()) {
        for (k, v) in map {
            // key: "01-01" 形式（部分年份可能带 "2026-01-01"，统一取后 5 位）
            let key = if k.len() >= 5 { k[k.len() - 5..].to_string() } else { k.clone() };
            let holiday = v.get("holiday").and_then(|x| x.as_bool()).unwrap_or(false);
            let name = v
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            out.insert(key, DayInfo { holiday, name });
        }
    }
    out
}

/// 读文件缓存：过期也返回（fresh=false）作为兜底
fn read_cache(year: u32) -> Option<(HashMap<String, DayInfo>, bool)> {
    let p = cache_path(year)?;
    let meta = std::fs::metadata(&p).ok()?;
    let modified = meta.modified().ok()?;
    let fresh = modified
        .elapsed()
        .map(|d| d <= Duration::from_secs(30 * 24 * 3600))
        .unwrap_or(false);
    let txt = std::fs::read_to_string(&p).ok()?;
    let map = serde_json::from_str::<serde_json::Value>(&txt).ok().map(|v| parse(&v))?;
    if map.is_empty() {
        return None;
    }
    Some((map, fresh))
}

fn write_cache(year: u32, resp: &serde_json::Value) {
    if let Some(p) = cache_path(year) {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&p, serde_json::to_string(resp).unwrap_or_default());
    }
}

/// 内存缓存：年份 -> (数据, 拉取时间)
static MEM: std::sync::Mutex<Option<(u32, HashMap<String, DayInfo>)>> =
    std::sync::Mutex::new(None);
/// 在线失败冷却：60s 内同一年的重复调用直接返回兜底，不再等网络超时
static FAIL_COOL: std::sync::Mutex<Option<(u32, Instant)>> = std::sync::Mutex::new(None);

#[tauri::command]
/// async：网络/磁盘 IO 不占主线程（同步版会在网络波动时卡死整个 IPC）
pub async fn get_holidays(year: u32) -> HashMap<String, DayInfo> {
    if let Some(guard) = MEM.lock().ok() {
        if let Some((y, m)) = guard.as_ref() {
            if *y == year && !m.is_empty() {
                return m.clone();
            }
        }
    }
    // 文件缓存：过期数据先记作兜底，新鲜则直接用
    let file = read_cache(year);
    if let Some((map, true)) = &file {
        if let Ok(mut g) = MEM.lock() {
            *g = Some((year, map.clone()));
        }
        return map.clone();
    }
    // 在线刷新（失败冷却期内跳过）
    let cooling = FAIL_COOL
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|(y, t)| *y == year && t.elapsed() < Duration::from_secs(60)))
        .unwrap_or(false);
    if !cooling {
        let url = format!("https://timor.tech/api/holiday/year/{year}");
        let fetched: Result<serde_json::Value, String> = ureq::get(&url)
            .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) inkrock-island")
            .timeout(Duration::from_secs(3))
            .call()
            .map_err(|e| e.to_string())
            .and_then(|r| r.into_json::<serde_json::Value>().map_err(|e| e.to_string()));
        if let Ok(v) = fetched {
            let map = parse(&v);
            if !map.is_empty() {
                write_cache(year, &v);
                if let Ok(mut g) = MEM.lock() {
                    *g = Some((year, map.clone()));
                }
                if let Ok(mut g) = FAIL_COOL.lock() {
                    *g = None;
                }
                return map;
            }
        }
        if let Ok(mut g) = FAIL_COOL.lock() {
            *g = Some((year, Instant::now()));
        }
    }
    // 兜底：过期文件缓存 → 内置表 → 空
    let base = file
        .map(|(m, _)| m)
        .or_else(|| builtin(year))
        .unwrap_or_default();
    if !base.is_empty() {
        if let Ok(mut g) = MEM.lock() {
            *g = Some((year, base.clone()));
        }
    }
    base
}
