// 配置持久化：%APPDATA%\inkrock-island\config.json
// 天气位置（auto/manual）、城市名、坐标；inited 标记首次自动定位是否已完成。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
pub struct Config {
    pub mode: String, // "auto" | "manual"
    pub city: String,
    pub lat: f64,
    pub lon: f64,
    pub inited: bool,
    /// 灵动岛锚点（胶囊顶部中心物理坐标）：拖拽后持久化，居中恢复时清除
    #[serde(default)]
    pub pos: Option<[i32; 2]>,
    /// 微信唤起快捷键（三级回退第二级）："ctrl+alt+w" 格式，默认微信官方默认值
    #[serde(default = "default_wx_hotkey")]
    pub wx_hotkey: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: "manual".into(),
            city: "深圳市".into(),
            lat: 22.5431,
            lon: 114.0579,
            inited: false,
            pos: None,
            wx_hotkey: default_wx_hotkey(),
        }
    }
}

fn config_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    let dir = PathBuf::from(appdata).join("inkrock-island");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("config.json"))
}

pub fn load() -> Config {
    let Some(p) = config_path() else { return Config::default() };
    match std::fs::read_to_string(&p) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
        Err(_e) => Config::default(),
    }
}

fn default_wx_hotkey() -> String {
    "ctrl+alt+w".into()
}

/// 主键解析：单个字母 / 数字 / F1-F12 / Space
fn main_vk(part: &str) -> Option<u16> {
    if part.chars().count() == 1 {
        let c = part.chars().next()?;
        if c.is_ascii_alphabetic() {
            return Some(c.to_ascii_uppercase() as u16);
        }
        if c.is_ascii_digit() {
            return Some(c as u16);
        }
        return None;
    }
    if part == "space" {
        return Some(0x20);
    }
    if let Some(rest) = part.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u8>() {
            if (1..=12).contains(&n) {
                return Some(0x70 + n as u16 - 1);
            }
        }
    }
    None
}

/// 解析热键串为 VK 码序列，如 "ctrl+alt+w" → [0x11, 0x12, 0x57]
pub fn parse_hotkey(s: &str) -> Vec<u16> {
    let mut out = Vec::new();
    for part in s.split('+').map(|p| p.trim().to_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => out.push(0x11),
            "alt" | "menu" => out.push(0x12),
            "shift" => out.push(0x10),
            "win" | "meta" => out.push(0x5B),
            _ => {
                if let Some(vk) = main_vk(&part) {
                    out.push(vk);
                }
            }
        }
    }
    out
}

/// 规范化热键串：按 ctrl→alt→shift→win 顺序重排、统一小写；
/// 必须至少一个修饰键 + 恰好一个主键（字母/数字/F1-F12/Space），否则报错。
pub fn normalize_hotkey(s: &str) -> Result<String, String> {
    let mut mods = [false; 4]; // ctrl alt shift win
    let mut main: Option<String> = None;
    for raw in s.split('+') {
        let p = raw.trim().to_lowercase();
        if p.is_empty() {
            continue;
        }
        match p.as_str() {
            "ctrl" | "control" => mods[0] = true,
            "alt" | "menu" => mods[1] = true,
            "shift" => mods[2] = true,
            "win" | "meta" => mods[3] = true,
            _ => {
                if main_vk(&p).is_none() {
                    return Err(format!("不支持的按键：{p}"));
                }
                if main.is_some() {
                    return Err("只能设置一个主键".into());
                }
                main = Some(p);
            }
        }
    }
    if !mods.iter().any(|x| *x) {
        return Err("至少需要一个修饰键（Ctrl / Alt / Shift / Win）".into());
    }
    let Some(main) = main else {
        return Err("缺少主键（字母 / 数字 / F1-F12）".into());
    };
    let mut parts: Vec<String> = Vec::new();
    for (i, name) in ["ctrl", "alt", "shift", "win"].iter().enumerate() {
        if mods[i] {
            parts.push((*name).to_string());
        }
    }
    parts.push(main);
    Ok(parts.join("+"))
}

/// 设置微信唤起快捷键（三级回退第二级），校验通过后持久化到 config.json
#[tauri::command]
pub fn set_wx_hotkey(hotkey: String) -> Result<String, String> {
    let norm = normalize_hotkey(&hotkey)?;
    let mut c = load();
    c.wx_hotkey = norm.clone();
    save(&c)?;
    eprintln!("[inkrock][config] wx_hotkey = {norm}");
    Ok(norm)
}

pub fn save(c: &Config) -> Result<(), String> {
    let p = config_path().ok_or("no APPDATA")?;
    let json = serde_json::to_string_pretty(c).map_err(|e| e.to_string())?;
    std::fs::write(&p, json).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_config() -> Config {
    load()
}

#[tauri::command]
pub fn set_location(mode: String, city: String, lat: f64, lon: f64) -> Result<(), String> {
    let mut c = load();
    c.mode = mode;
    c.city = city;
    c.lat = lat;
    c.lon = lon;
    c.inited = true;
    save(&c)
}

/// 拖拽后保存锚点（win.rs 调用）
pub fn set_pos(x: i32, y: i32) {
    let mut c = load();
    c.pos = Some([x, y]);
    let _ = save(&c);
}

/// 恢复居中：清除保存的锚点
pub fn clear_pos() {
    let mut c = load();
    c.pos = None;
    let _ = save(&c);
}
