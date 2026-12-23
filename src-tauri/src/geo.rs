// 地理定位与城市搜索
// 自动定位三级降级：WinRT Geolocator（系统 GPS/WiFi 定位）
//   → IP 定位（ipapi.co）→ 前端保持默认城市。
// GPS 结果经 BigDataCloud 免费接口逆地理出城市名（中文）。
// 城市搜索用 Open-Meteo Geocoding（免密钥，支持中文/拼音/英文）。

use serde::{Deserialize, Serialize};
use std::time::Duration;

use windows::Devices::Geolocation::Geolocator;
use windows::Foundation::TimeSpan;

/// 自动定位结果。source: "gps"（系统定位） | "ip"（IP 兜底）
#[derive(Serialize, Clone)]
pub struct Located {
    pub source: String,
    pub city: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Serialize, Clone)]
pub struct CityHit {
    pub name: String,
    pub region: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
}

const UA: &str = "inkrock-island/0.1";

fn fetch_json(url: &str) -> Result<serde_json::Value, String> {
    let resp = ureq::get(url)
        .set("User-Agent", UA)
        .timeout(Duration::from_secs(6))
        .call()
        .map_err(|e| e.to_string())?;
    resp.into_json::<serde_json::Value>()
        .map_err(|e| e.to_string())
}

/* ---------- 1. 系统定位（WinRT Geolocator） ---------- */
fn locate_gps() -> Result<(f64, f64), String> {
    let loc = Geolocator::new().map_err(|e| format!("geolocator: {e}"))?;
    // 最多等 8 秒，避免定位服务无响应时卡死（TimeSpan 单位：100ns）
    let op = loc
        .GetGeopositionAsyncWithAgeAndTimeout(
            TimeSpan::default(),
            TimeSpan { Duration: 80_000_000 },
        )
        .map_err(|e| format!("locate: {e}"))?
        .get()
        .map_err(|e| format!("locate: {e}"))?;
    let coord = op.Coordinate().map_err(|e| e.to_string())?;
    let point = coord.Point().map_err(|e| e.to_string())?;
    let pos = point.Position().map_err(|e| e.to_string())?;
    Ok((pos.Latitude, pos.Longitude))
}

/* ---------- 2. 逆地理（GPS 坐标 → 中文城市名） ---------- */
fn reverse_geocode(lat: f64, lon: f64) -> Option<String> {
    let url = format!(
        "https://api.bigdatacloud.net/data/reverse-geocode-client?latitude={lat}&longitude={lon}&localityLanguage=zh"
    );
    let v = fetch_json(&url).ok()?;
    for key in ["city", "locality", "principalSubdivision"] {
        if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

/* ---------- 3. IP 兜底定位（ip-api.com，免密钥，中文城市名） ---------- */
fn locate_ip() -> Result<(String, f64, f64), String> {
    let v = fetch_json("http://ip-api.com/json/?lang=zh-CN")?;
    if v.get("status").and_then(|s| s.as_str()) == Some("fail") {
        return Err("ip-api status=fail".into());
    }
    let lat = v.get("lat").and_then(|x| x.as_f64()).ok_or("ip lat")?;
    let lon = v.get("lon").and_then(|x| x.as_f64()).ok_or("ip lon")?;
    let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("未知城市");
    Ok((city.to_string(), lat, lon))
}

#[tauri::command]
/// async：GPS/网络 IO 不占主线程（同步版会在网络波动时卡死整个 IPC）
pub async fn auto_locate() -> Result<Located, String> {
    match locate_gps() {
        Ok((lat, lon)) => {
            let city = reverse_geocode(lat, lon).unwrap_or_else(|| "当前位置".into());
            Ok(Located { source: "gps".into(), city, lat, lon })
        }
        Err(gps_err) => {
            eprintln!("[inkrock] gps locate failed: {gps_err}, fallback to ip");
            match locate_ip() {
                Ok((city, lat, lon)) => Ok(Located { source: "ip".into(), city, lat, lon }),
                Err(ip_err) => Err(format!("系统定位不可用（{gps_err}），IP 定位失败（{ip_err}）")),
            }
        }
    }
}

/* ---------- 城市搜索（Open-Meteo Geocoding，免密钥） ---------- */
#[derive(Deserialize)]
struct GeoResp {
    #[serde(default)]
    results: Option<Vec<GeoItem>>,
}
#[derive(Deserialize)]
struct GeoItem {
    name: String,
    #[serde(default)]
    admin1: Option<String>,
    #[serde(default)]
    country: Option<String>,
    latitude: f64,
    longitude: f64,
}

#[tauri::command]
/// async：网络 IO 不占主线程
pub async fn search_city(q: String) -> Result<Vec<CityHit>, String> {
    let q = q.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=6&language=zh&format=json",
        urlencoding_lite(&q)
    );
    let v = fetch_json(&url)?;
    let resp: GeoResp = serde_json::from_value(v).map_err(|e| e.to_string())?;
    Ok(resp
        .results
        .unwrap_or_default()
        .into_iter()
        .map(|r| CityHit {
            name: r.name,
            region: r.admin1.unwrap_or_default(),
            country: r.country.unwrap_or_default(),
            lat: r.latitude,
            lon: r.longitude,
        })
        .collect())
}

/// 轻量 URL 转义（避免引入 percent-encoding 依赖）
fn urlencoding_lite(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}
