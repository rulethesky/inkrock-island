// 天气数据源：Open-Meteo（深圳坐标写死，免密钥）
// 网络不可达时优雅降级为内置示例数据（mock=true），前端显示"示例数据"角标。

use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct OmResp {
    current: OmCurrent,
    hourly: OmHourly,
    daily: OmDaily,
}
#[derive(Deserialize)]
struct OmCurrent {
    temperature_2m: f64,
    relative_humidity_2m: f64,
    weather_code: i32,
    wind_speed_10m: f64,
}
#[derive(Deserialize)]
struct OmHourly {
    time: Vec<String>,
    temperature_2m: Vec<f64>,
    weather_code: Vec<i32>,
}
#[derive(Deserialize)]
#[allow(non_snake_case)]
struct OmDaily {
    time: Vec<String>,
    temperature_2m_max: Vec<f64>,
    temperature_2m_min: Vec<f64>,
    sunrise: Vec<String>,
    sunset: Vec<String>,
    uv_index_max: Vec<f64>,
    weather_code: Vec<i32>,
    // 降水概率 / 体感温度：部分区域 Open-Meteo 无数据（null），全 Option 防解构失败
    #[serde(default)]
    precipitation_probability_max: Vec<Option<f64>>,
    #[serde(default)]
    apparent_temperature_max: Vec<Option<f64>>,
    #[serde(default)]
    apparent_temperature_min: Vec<Option<f64>>,
}

#[derive(Serialize, Clone)]
pub struct HourPoint {
    pub time: String, // "2026-12-10T14:00"
    pub temp: f64,
    pub code: i32,
}

#[derive(Serialize, Clone)]
pub struct DayPoint {
    pub date: String, // "2026-12-15"
    pub t_max: f64,
    pub t_min: f64,
    pub code: i32,
    pub pop: Option<f64>,       // 降水概率 %（Open-Meteo 不可用区域为 None）
    pub app_max: Option<f64>,   // 体感最高
    pub app_min: Option<f64>,   // 体感最低
}

#[derive(Serialize, Clone)]
pub struct Weather {
    pub mock: bool,
    pub city: String,
    pub temp: f64,
    pub humidity: f64,
    pub wind: f64,
    pub code: i32,
    pub t_max: f64,
    pub t_min: f64,
    pub uv: f64,
    pub sunrise: String,
    pub sunset: String,
    pub hours: Vec<HourPoint>,
    pub days: Vec<DayPoint>, // 今天 + 后三天（前端取后三）
}

fn url_for(lat: f64, lon: f64) -> String {
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,relative_humidity_2m,weather_code,wind_speed_10m&hourly=temperature_2m,weather_code&daily=temperature_2m_max,temperature_2m_min,apparent_temperature_max,apparent_temperature_min,precipitation_probability_max,sunrise,sunset,uv_index_max,weather_code&forecast_days=4&timezone=auto"
    )
}

fn real() -> Result<Weather, String> {
    let cfg = crate::config::load();
    let (lat, lon) = (cfg.lat, cfg.lon);
    let resp: OmResp = ureq::get(&url_for(lat, lon))
        .timeout(Duration::from_secs(4))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;

    let pick = |v: &[String]| v.first().cloned().unwrap_or_default();
    let daily = &resp.daily;
    let days = daily
        .time
        .iter()
        .enumerate()
        .take_while(|(i, _)| {
            *i < daily.temperature_2m_max.len()
                && *i < daily.temperature_2m_min.len()
                && *i < daily.weather_code.len()
        })
        .map(|(i, t)| DayPoint {
            date: t.clone(),
            t_max: daily.temperature_2m_max[i],
            t_min: daily.temperature_2m_min[i],
            code: daily.weather_code[i],
            pop: daily.precipitation_probability_max.get(i).copied().flatten(),
            app_max: daily.apparent_temperature_max.get(i).copied().flatten(),
            app_min: daily.apparent_temperature_min.get(i).copied().flatten(),
        })
        .collect();
    let mut hours = Vec::new();
    for (i, t) in resp.hourly.time.iter().enumerate() {
        if i >= resp.hourly.temperature_2m.len() || i >= resp.hourly.weather_code.len() {
            break;
        }
        hours.push(HourPoint {
            time: t.clone(),
            temp: resp.hourly.temperature_2m[i],
            code: resp.hourly.weather_code[i],
        });
    }

    Ok(Weather {
        mock: false,
        city: cfg.city,
        temp: resp.current.temperature_2m,
        humidity: resp.current.relative_humidity_2m,
        wind: resp.current.wind_speed_10m,
        code: resp.current.weather_code,
        t_max: resp.daily.temperature_2m_max.first().copied().unwrap_or(resp.current.temperature_2m),
        t_min: resp.daily.temperature_2m_min.first().copied().unwrap_or(resp.current.temperature_2m),
        uv: resp.daily.uv_index_max.first().copied().unwrap_or(0.0),
        sunrise: pick(&resp.daily.sunrise),
        sunset: pick(&resp.daily.sunset),
        hours,
        days,
    })
}

/// 内置示例数据（网络不可达时的降级兜底）
fn sample() -> Weather {
    let hours = ["14", "15", "16", "17", "18", "19"]
        .iter()
        .enumerate()
        .map(|(i, h)| HourPoint {
            time: format!("2026-12-10T{}:00", h),
            temp: 23.0 - i as f64 * 1.2,
            code: if i < 2 { 0 } else { 3 },
        })
        .collect();
    Weather {
        mock: true,
        city: "深圳市".into(),
        temp: 23.0,
        humidity: 62.0,
        wind: 8.0,
        code: 0,
        t_max: 26.0,
        t_min: 18.0,
        uv: 3.0,
        sunrise: "2026-12-10T06:41".into(),
        sunset: "2026-12-10T17:41".into(),
        hours,
        days: [0, 1, 2, 3]
            .iter()
            .map(|&i| DayPoint {
                date: format!("2026-12-{}", 10 + i),
                t_max: 26.0 - i as f64 * 1.1,
                t_min: 18.0 - i as f64 * 0.4,
                code: [0, 3, 61, 73][i],
                pop: [Some(0.0), Some(10.0), Some(70.0), Some(45.0)][i],
                app_max: Some(26.0 - i as f64 * 1.1 + 2.0),
                app_min: Some(18.0 - i as f64 * 0.4 - 1.5),
            })
            .collect(),
    }
}

/// 同步 command 在 tauri 专用线程执行，4 秒超时不阻塞 UI；
/// 拉取失败视为离线，返回示例数据（mock=true），界面常能渲染。
#[tauri::command]
/// async：网络 IO 不占主线程（同步版会在网络波动时卡死整个 IPC）
pub async fn get_weather() -> Result<Weather, String> {
    match real() {
        Ok(w) => Ok(w),
        Err(_) => Ok(sample()),
    }
}
