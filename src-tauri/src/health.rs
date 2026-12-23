// 健康提醒：检测电脑使用时间（键鼠活跃时长）→ 喝水 / 站立提醒
//
// 原理：
// - 用 GetLastInputInfo + GetTickCount 计算“距上次键鼠输入过了多久”（idle）。
// - idle < 60s → 判定为正在使用电脑，累计连续使用时长；
// - 60s ≤ idle < 5min → 短暂离开：暂停计时（不累计、不重置）；
// - idle ≥ 5min → 视为休息：连续使用计时归零（站起来走开了，重新开始计时）。
// - 喝水 / 站立各自有独立计时器：到达设定间隔且对应开关开启 → emit
//   "health://remind" { kind, minutes }；下一轮重新计时。
// - 每 15s emit "health://tick" { cont_secs, total_secs, water_rem, stand_rem… }
//   供设置页显示使用时长与“下次提醒倒计时”。
// - 进度持久化到 %APPDATA%\inkrock-island\health.json：重启/更新不丢累计与
//   本轮计时（离线 < 3 分钟视为连续使用继续计时；离线更久则连续使用与本轮
//   提醒计时归零，但累计使用时长保留）。
// - 开关状态由前端 health_cfg 下发（前端 localStorage 为唯一配置源）。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

const TICK_MS: u64 = 5000; // 采样周期
const ACTIVE_GRACE_MS: u32 = 60_000; // 60s 内有输入 → 正在使用
const BREAK_RESET_MS: u32 = 300_000; // 离开 ≥5 分钟 → 视为休息、重新计时
const STAT_EVERY: u64 = 15; // 统计事件/落盘节流（秒）
const RESUME_GAP_SECS: u64 = 180; // 重启恢复本轮计时的最大离线间隔
const TOTAL_KEEP_SECS: u64 = 7 * 86400; // 累计使用时长保留 7 天

static WATER: AtomicBool = AtomicBool::new(true);
static STAND: AtomicBool = AtomicBool::new(true);
static WATER_MIN: AtomicU32 = AtomicU32::new(45);
static STAND_MIN: AtomicU32 = AtomicU32::new(60);
static CONT_SECS: AtomicU64 = AtomicU64::new(0); // 本次连续使用（秒）
static TOTAL_SECS: AtomicU64 = AtomicU64::new(0); // 累计活跃（秒，跨重启保留）
static W_SINCE: AtomicU64 = AtomicU64::new(0); // 距上次喝水提醒（秒）
static S_SINCE: AtomicU64 = AtomicU64::new(0); // 距上次站立提醒（秒）

/// 前端下发开关与间隔（分钟，钳制 5..=240）
#[tauri::command]
pub fn health_cfg(water: bool, stand: bool, water_min: u32, stand_min: u32) {
    WATER.store(water, Ordering::SeqCst);
    STAND.store(stand, Ordering::SeqCst);
    WATER_MIN.store(water_min.clamp(5, 240), Ordering::SeqCst);
    STAND_MIN.store(stand_min.clamp(5, 240), Ordering::SeqCst);
}

#[derive(Serialize, Clone)]
pub struct HealthStat {
    pub cont_secs: u64,
    pub total_secs: u64,
    /// 距下次提醒剩余秒数；-1 = 对应提醒已关闭
    pub water_rem: i64,
    pub stand_rem: i64,
    pub water_min: u32,
    pub stand_min: u32,
}

fn rem_secs(on: bool, since: u64, min: u32) -> i64 {
    if !on {
        return -1;
    }
    (min as i64 * 60 - since as i64).max(0)
}

fn current_stat() -> HealthStat {
    let water = WATER.load(Ordering::SeqCst);
    let stand = STAND.load(Ordering::SeqCst);
    let wmin = WATER_MIN.load(Ordering::SeqCst);
    let smin = STAND_MIN.load(Ordering::SeqCst);
    HealthStat {
        cont_secs: CONT_SECS.load(Ordering::SeqCst),
        total_secs: TOTAL_SECS.load(Ordering::SeqCst),
        water_rem: rem_secs(water, W_SINCE.load(Ordering::SeqCst), wmin),
        stand_rem: rem_secs(stand, S_SINCE.load(Ordering::SeqCst), smin),
        water_min: wmin,
        stand_min: smin,
    }
}

#[tauri::command]
pub fn health_stat() -> HealthStat {
    current_stat()
}

/* ---------- 状态持久化 ---------- */

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    cont: f64,
    total: f64,
    w_since: f64,
    s_since: f64,
    at: u64, // 保存时刻（Unix 秒）
}

fn state_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    let dir = PathBuf::from(appdata).join("inkrock-island");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("health.json"))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn save_state(cont: f64, total: f64, w_since: f64, s_since: f64) {
    let Some(p) = state_path() else { return };
    let s = Saved {
        cont,
        total,
        w_since,
        s_since,
        at: now_secs(),
    };
    if let Ok(j) = serde_json::to_string(&s) {
        let _ = std::fs::write(p, j);
    }
}

fn load_state() -> Option<Saved> {
    let p = state_path()?;
    let txt = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(&txt).ok()
}

fn idle_ms() -> u32 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            // dwTime/GetTickCount 都是 32 位毫秒计数，wrapping_sub 跨 49.7 天回绕安全
            GetTickCount().wrapping_sub(lii.dwTime)
        } else {
            0
        }
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last = Instant::now();
        let mut cont: f64 = 0.0; // 本次连续使用累计（秒，浮点便于 5s 粒度累加）
        let mut total: f64 = 0.0; // 累计使用（秒，跨重启保留）
        let mut w_since: f64 = 0.0; // 距上次喝水提醒（连续使用秒）
        let mut s_since: f64 = 0.0; // 距上次站立提醒（连续使用秒）
        let mut stat_acc: f64 = 0.0;
        // 恢复上次进度：累计使用时长 7 天内保留；本轮计时离线 ≤3 分钟视为连续继续
        if let Some(s) = load_state() {
            let gap = now_secs().saturating_sub(s.at);
            if s.at > 0 && gap <= TOTAL_KEEP_SECS && s.total.is_finite() && s.total >= 0.0 {
                total = s.total.min(365.0 * 86400.0);
            }
            if s.at > 0 && gap <= RESUME_GAP_SECS {
                cont = s.cont.clamp(0.0, 365.0 * 86400.0);
                w_since = s.w_since.clamp(0.0, 240.0 * 60.0);
                s_since = s.s_since.clamp(0.0, 240.0 * 60.0);
                eprintln!(
                    "[inkrock][health] resume cont={}s total={}s w={}s s={}s (gap={}s)",
                    cont as u64, total as u64, w_since as u64, s_since as u64, gap
                );
            }
        }
        CONT_SECS.store(cont as u64, Ordering::SeqCst);
        TOTAL_SECS.store(total as u64, Ordering::SeqCst);
        W_SINCE.store(w_since as u64, Ordering::SeqCst);
        S_SINCE.store(s_since as u64, Ordering::SeqCst);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(TICK_MS));
            let now = Instant::now();
            let dt = (now - last).as_secs_f64().min(10.0); // 休眠唤醒后不补记超长间隔
            last = now;
            let idle = idle_ms();
            let water = WATER.load(Ordering::SeqCst);
            let stand = STAND.load(Ordering::SeqCst);
            let w_min = WATER_MIN.load(Ordering::SeqCst) as f64;
            let s_min = STAND_MIN.load(Ordering::SeqCst) as f64;

            if idle < ACTIVE_GRACE_MS {
                // 正在使用电脑：累计 + 推进各自计时
                cont += dt;
                total += dt;
                if water {
                    w_since += dt;
                    if w_since >= w_min * 60.0 {
                        w_since = 0.0;
                        save_state(cont, total, w_since, s_since);
                        let _ = app.emit(
                            "health://remind",
                            serde_json::json!({ "kind": "water", "minutes": w_min as u32 }),
                        );
                    }
                } else {
                    w_since = 0.0;
                }
                if stand {
                    s_since += dt;
                    if s_since >= s_min * 60.0 {
                        s_since = 0.0;
                        save_state(cont, total, w_since, s_since);
                        let _ = app.emit(
                            "health://remind",
                            serde_json::json!({ "kind": "stand", "minutes": s_min as u32 }),
                        );
                    }
                } else {
                    s_since = 0.0;
                }
            } else if idle >= BREAK_RESET_MS {
                // 离开够久 = 休息过：连续使用计时与两个提醒计时全部归零
                cont = 0.0;
                w_since = 0.0;
                s_since = 0.0;
            } else {
                // 短暂离开：暂停计时；关闭的开关计时器保持归零
                if !water {
                    w_since = 0.0;
                }
                if !stand {
                    s_since = 0.0;
                }
            }

            CONT_SECS.store(cont as u64, Ordering::SeqCst);
            TOTAL_SECS.store(total as u64, Ordering::SeqCst);
            W_SINCE.store(w_since.min(240.0 * 60.0) as u64, Ordering::SeqCst);
            S_SINCE.store(s_since.min(240.0 * 60.0) as u64, Ordering::SeqCst);
            stat_acc += dt;
            if stat_acc >= STAT_EVERY as f64 {
                stat_acc = 0.0;
                save_state(cont, total, w_since, s_since);
                let _ = app.emit("health://tick", current_stat());
            }
        }
    });
}
