// 触控板三指手势（Windows Precision Touchpad · Raw Input HID）
//
// 机制：
// - 注册 Raw Input：Usage Page 0x0D (Digitizer) / Usage 0x05 (Touch Pad)，
//   RIDEV_INPUTSINK 收全系统输入 → 隐藏顶层窗口接收 WM_INPUT。
// - 第一次见到某设备：用 GetRawInputDeviceInfoW(RIDI_PREPARSEDDATA) 取系统
//   预解析描述符（HidP_* API），建立触点字段表（X/Y/Tip/Contact ID/Count/Scan Time）。
//   旧实现走 CreateFileW + IOCTL_HID_GET_REPORT_DESCRIPTOR 手写描述符解析，
//   在驱动限制打开设备/描述符含 4 字节条目/非标准排版时会整体失效——已废弃。
// - 每条原始报告经 FrameAssembler 组帧（兼容并行报告与一帧拆多包的混合报告），
//   再交 ptp::Engine 状态机：
//     三指按住滑动 → SendInput 左键拖拽（LeftDown / 相对 Move / LeftUp）
//     三指快速轻点 → SendInput Ctrl+C（复制选中文本）
// - 看门狗线程 40ms tick：报告断流 1.5s 或开关关闭 → 强制 LeftUp，绝不卡左键。
// - 状态经 gesture://status 推送前端（设置页显示设备/帧数/诊断信息）。
//
// 说明：仅支持 Windows 精密触控板（Precision Touchpad）。
// 若系统「三指手势」也分配了功能，会与本功能叠加触发——建议在
// Windows 设置 → 蓝牙和其他设备 → 触摸板 → 三指手势 设为「无」。

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::core::{w, PCWSTR};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidP_GetCaps, HidP_GetUsageValue, HidP_GetUsages, HidP_GetValueCaps, HidP_Input, HIDP_CAPS,
    HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{HANDLE, LPARAM};
use windows::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYBD_EVENT_FLAGS, MOUSEINPUT, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE,
    MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_C, VK_CONTROL,
};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RegisterRawInputDevices,
    RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RAWHID, RIDEV_DEVNOTIFY,
    RIDEV_INPUTSINK,
    RIDI_DEVICEINFO, RIDI_PREPARSEDDATA, RID_INPUT, RID_DEVICE_INFO, RIM_TYPEHID,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetMessageW, GetSystemMetrics, MSG, SM_CXSCREEN, SM_CYSCREEN,
    WINDOW_EX_STYLE, WM_INPUT, WM_INPUT_DEVICE_CHANGE, WS_POPUP,
};

use crate::ptp::{Action, Assembled, Contact, Engine, FrameAssembler, Params};

static DRAG_ON: AtomicBool = AtomicBool::new(true);
static COPY_ON: AtomicBool = AtomicBool::new(true);
static RAW_MSGS: AtomicU64 = AtomicU64::new(0); // WM_INPUT 总条数（含未识别设备）
static REPORTS: AtomicU64 = AtomicU64::new(0); // 已组帧并送入状态机的帧数
static LAST_FINGERS: AtomicU64 = AtomicU64::new(0); // 最近一帧的触点数

static ENGINE: LazyLock<Mutex<Engine>> = LazyLock::new(|| Mutex::new(Engine::default()));
static STATUS: LazyLock<Mutex<GestureStatus>> = LazyLock::new(|| Mutex::new(GestureStatus::default()));
static DESC_INFO: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(String::new()));

/// 原始触点坐标归一化乘数（0..10000），窗口像素位移 = 归一差值 × gx/gy
const COORD_SCALE: f64 = 10000.0;
/// 手感增益（默认 0.55：整个触控板宽度 ≈ 0.55 屏宽，接近 macOS 默认拖移手感；
/// 旧默认 1.15 整板走 1.15 屏宽，实测飞快。设置页「拖移速度」可调 0.35/0.55/0.80）
const MOVE_GAIN_DEFAULT: f64 = 0.55;
static MOVE_GAIN: Mutex<f64> = Mutex::new(MOVE_GAIN_DEFAULT);

#[derive(Serialize, Clone, Default)]
pub struct GestureStatus {
    pub registered: bool,  // Raw Input 注册成功
    pub touchpad: bool,    // 已识别到可用的精密触控板并解析出触点布局
    pub msg: String,
    pub devices: u32,      // 系统枚举到的精密触控板设备数
    pub reports: u64,      // 已完成的触点帧数
    pub raw: u64,          // 收到的原始 HID 消息数
    pub fingers: u64,      // 最近一帧触点数
    pub sys_gesture: bool, // Windows 自带三指手势是否开启
}

#[tauri::command]
pub fn gesture_cfg(drag: bool, copy: bool, speed: Option<f64>) {
    DRAG_ON.store(drag, Ordering::SeqCst);
    COPY_ON.store(copy, Ordering::SeqCst);
    if let Some(s) = speed {
        if s.is_finite() && s > 0.0 {
            if let Ok(mut g) = MOVE_GAIN.lock() {
                *g = s.clamp(0.15, 2.0);
            }
        }
    }
    // 启用三指手势时自动把 Windows 自带三指手势设为「无」：
    // 否则系统三指轻点会同时触发“打开搜索”，三指滑动也会叠加任务视图/切换桌面。
    // 只写 HKCU\...\PrecisionTouchPad 当前用户偏好（与系统设置页同一位置），
    // 用户随时可在系统设置里改回。
    if drag || copy {
        // 老曹 2026-12-23：三指轻点仍弹 Windows 搜索 —— 实测注册表里只有
        // ThreeFingerSlideEnabled=0，ThreeFingerTapEnabled 根本不存在（Win11 缺省即
        // 三指轻点=搜索），旧判定把“缺失”当 0=已关 → 从未写过关闭值。现在缺失视为开启，
        // 且只要启用本功能就无条件写一遍 0（幂等）。
        match apply_sys_off() {
            Ok(()) => {
                if sys_gesture_on() {
                    log_line("auto-disable failed: system 3-finger gestures still on");
                } else {
                    log_line("system 3-finger slide/tap set to none");
                }
            }
            Err(e) => log_line(&format!("auto-disable system 3-finger gestures fail: {e}")),
        }
    }
}

#[tauri::command]
pub fn gesture_status() -> GestureStatus {
    let mut st = STATUS.lock().map(|s| s.clone()).unwrap_or_default();
    st.sys_gesture = sys_gesture_on(); // 每次查询现读注册表（一键设为无后立即反映）
    st.reports = REPORTS.load(Ordering::SeqCst);
    st.raw = RAW_MSGS.load(Ordering::SeqCst);
    st.fingers = LAST_FINGERS.load(Ordering::SeqCst);
    if st.registered && st.touchpad {
        let info = DESC_INFO.lock().map(|s| s.clone()).unwrap_or_default();
        let gain = MOVE_GAIN.lock().map(|g| *g).unwrap_or(MOVE_GAIN_DEFAULT);
        st.msg = format!(
            "精密触控板已就绪 · 已收 {} 帧 · 最近 {} 指 · 原始 {} 条 · 速度 {:.2}×{}{}",
            st.reports,
            st.fingers,
            st.raw,
            gain,
            if info.is_empty() { String::new() } else { format!(" · {info}") },
            if st.sys_gesture { " · ⚠ Windows 三指手势仍开启（轻点会触发系统搜索）" } else { "" }
        );
    } else if st.registered && st.raw > 0 && st.reports == 0 {
        st.msg = format!(
            "已收到 {} 条触控板原始输入，但未能解析触点（详见日志 %APPDATA%\\inkrock-island\\gesture.log）",
            st.raw
        );
    }
    st
}

fn log_line(s: &str) {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = std::path::PathBuf::from(&appdata).join("inkrock-island");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("gesture.log");
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > 256 * 1024 {
                let _ = std::fs::remove_file(&path);
            }
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{s}");
        }
    }
    eprintln!("[inkrock][gesture] {s}");
}

fn set_status(registered: bool, touchpad: bool, msg: &str, app: &AppHandle) {
    let st = GestureStatus {
        registered,
        touchpad,
        msg: msg.to_string(),
        devices: unsafe { count_touchpad_devices() },
        reports: REPORTS.load(Ordering::SeqCst),
        raw: RAW_MSGS.load(Ordering::SeqCst),
        fingers: LAST_FINGERS.load(Ordering::SeqCst),
        sys_gesture: sys_gesture_on(),
    };
    if let Ok(mut s) = STATUS.lock() {
        *s = st.clone();
    }
    let _ = app.emit("gesture://status", st);
}

/* ---------- Windows 自带三指手势冲突检测 / 处理 ---------- */

const PTP_REG: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\PrecisionTouchPad";

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn reg_dword(name: &str) -> Option<u32> {
    unsafe {
        let sub = to_wide(PTP_REG);
        let val = to_wide(name);
        let mut data: u32 = 0;
        let mut sz: u32 = 4;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut core::ffi::c_void),
            Some(&mut sz),
        );
        if r.is_ok() {
            Some(data)
        } else {
            None
        }
    }
}

/// Windows 自带的三指滑动 / 三指轻点是否可能开启（开启时系统会与本功能叠加触发）
/// 【2026-12-23 修复】键缺失（None）必须当作“开启”：Win11 默认三指轻点=打开搜索，
/// 但注册表里该值缺省不存在；旧逻辑 unwrap_or(0) 把缺失当关闭 → 从不写 0，
/// 三指轻点复制同时弹系统搜索。只有明确写回 0 才算关闭。
fn sys_gesture_on() -> bool {
    [
        "ThreeFingerSlideEnabled",
        "ThreeFingerTapEnabled",
        "FourFingerSlideEnabled",
        "FourFingerTapEnabled",
    ]
    .iter()
    .any(|k| reg_dword(k) != Some(0))
}

/// 写入 HKCU 关闭系统三指滑动/轻点（实际工作体）
fn apply_sys_off() -> Result<(), String> {
    unsafe {
        let sub = to_wide(PTP_REG);
        let zero: u32 = 0;
        let mut errs: Vec<String> = Vec::new();
        for name in [
            "ThreeFingerSlideEnabled",
            "ThreeFingerTapEnabled",
            "FourFingerSlideEnabled",
            "FourFingerTapEnabled",
        ] {
            let n = to_wide(name);
            let r = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                PCWSTR(n.as_ptr()),
                REG_DWORD.0,
                Some(&zero as *const u32 as *const core::ffi::c_void),
                4,
            );
            if r.is_err() {
                errs.push(format!("{name}: {r:?}"));
            }
        }
        // 四项必须都写成功才算成功：以读回校验为准
        if sys_gesture_on() {
            let detail = if errs.is_empty() { String::new() } else { format!("（写失败: {}）", errs.join("; ")) };
            return Err(format!("写入后仍检测到三指手势开启（可能被策略/驱动锁定）{detail}"));
        }
    }
    Ok(())
}

/// 一键把 Windows 自带三指滑动 / 三指轻点设为「无」（HKCU 用户偏好，只影响当前用户）
#[tauri::command]
pub fn gesture_set_sys_off() -> Result<bool, String> {
    apply_sys_off()?;
    log_line("system 3-finger gestures set to none");
    Ok(true)
}

/// 打开 Windows 触控板设置页
#[tauri::command]
pub fn open_touchpad_settings() -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:devices-touchpad")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn params() -> Params {
    Params {
        drag: DRAG_ON.load(Ordering::SeqCst),
        copy: COPY_ON.load(Ordering::SeqCst),
    }
}

/* ---------- SendInput 动作执行 ---------- */

fn send_mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32) {
    let inp = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
    }
}

fn send_key(vk: VIRTUAL_KEY, up: bool) {
    let flags: KEYBD_EVENT_FLAGS = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    let inp = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
    }
}

fn send_ctrl_c() {
    send_key(VK_CONTROL, false);
    send_key(VK_C, false);
    send_key(VK_C, true);
    send_key(VK_CONTROL, true);
}

fn send_action(a: Action) {
    match a {
        Action::LeftDown => send_mouse(MOUSEEVENTF_LEFTDOWN, 0, 0),
        Action::LeftUp => send_mouse(MOUSEEVENTF_LEFTUP, 0, 0),
        Action::Move(dx, dy) => send_mouse(MOUSEEVENTF_MOVE, dx, dy),
        Action::Copy => send_ctrl_c(),
    }
}

/* ---------- 设备描述（基于系统预解析数据，稳定兼容各家驱动） ---------- */

#[derive(Clone, Copy)]
struct ValueField {
    usage_page: u16,
    link_collection: u16,
    usage: u16,
    logical_min: i64,
    logical_max: i64,
    report_id: u8,
}

#[derive(Clone, Copy)]
struct ContactField {
    link_collection: u16,
    report_id: u8,
    contact_id: Option<ValueField>,
    x: Option<ValueField>,
    y: Option<ValueField>,
}

struct DevDesc {
    prep: Vec<usize>, // 预解析数据（按 usize 对齐存放）
    has_report_id: bool,
    contacts: Vec<ContactField>,
    count_field: Option<ValueField>,
    scan_field: Option<ValueField>,
    assembler: FrameAssembler,
    logged_reports: u32,
}

impl DevDesc {
    fn ppd(&self) -> PHIDP_PREPARSED_DATA {
        PHIDP_PREPARSED_DATA(self.prep.as_ptr() as isize)
    }
}

static DESCS: LazyLock<Mutex<HashMap<isize, Option<DevDesc>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn caps_has(c: &HIDP_VALUE_CAPS, usage: u16) -> bool {
    if c.IsRange.0 != 0 {
        let r = unsafe { c.Anonymous.Range };
        usage >= r.UsageMin && usage <= r.UsageMax
    } else {
        let r = unsafe { c.Anonymous.NotRange };
        r.Usage == usage
    }
}

/// 读取设备预解析数据并建立触点字段表。失败返回 Err(原因)。
unsafe fn build_desc(device: HANDLE) -> Result<DevDesc, String> {
    let mut size: u32 = 0;
    let r = GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, None, &mut size);
    if r == u32::MAX || size == 0 {
        return Err(format!("RIDI_PREPARSEDDATA size fail (r={r}, size={size})"));
    }
    let words = (size as usize + std::mem::size_of::<usize>() - 1) / std::mem::size_of::<usize>();
    let mut prep = vec![0usize; words.max(1)];
    let mut sz2 = size;
    let got = GetRawInputDeviceInfoW(
        device,
        RIDI_PREPARSEDDATA,
        Some(prep.as_mut_ptr() as *mut core::ffi::c_void),
        &mut sz2,
    );
    if got == u32::MAX {
        return Err("RIDI_PREPARSEDDATA read fail".into());
    }
    let ppd = PHIDP_PREPARSED_DATA(prep.as_ptr() as isize);
    let mut caps = HIDP_CAPS::default();
    let st = HidP_GetCaps(ppd, &mut caps);
    if st != HIDP_STATUS_SUCCESS {
        return Err(format!("HidP_GetCaps fail status=0x{:x}", st.0));
    }
    let n = caps.NumberInputValueCaps as usize;
    let mut vcs = vec![HIDP_VALUE_CAPS::default(); n.max(1)];
    let mut vlen = n as u16;
    if n > 0 {
        let st = HidP_GetValueCaps(HidP_Input, vcs.as_mut_ptr(), &mut vlen, ppd);
        if st != HIDP_STATUS_SUCCESS {
            return Err(format!("HidP_GetValueCaps fail status=0x{:x}", st.0));
        }
    }
    vcs.truncate(vlen as usize);

    let mut has_report_id = false;
    let mut contacts: Vec<ContactField> = Vec::new();
    let mut count_field = None;
    let mut scan_field = None;
    for c in &vcs {
        if c.ReportID != 0 {
            has_report_id = true;
        }
        let mk = |usage: u16| ValueField {
            usage_page: c.UsagePage,
            link_collection: c.LinkCollection,
            usage,
            logical_min: c.LogicalMin as i64,
            logical_max: c.LogicalMax as i64,
            report_id: c.ReportID,
        };
        if c.UsagePage == 0x0D && caps_has(c, 0x54) {
            count_field = Some(mk(0x54));
            continue;
        }
        if c.UsagePage == 0x0D && caps_has(c, 0x56) {
            scan_field = Some(mk(0x56));
            continue;
        }
        let target = if c.UsagePage == 0x0D && caps_has(c, 0x51) {
            0x51
        } else if c.UsagePage == 0x01 && caps_has(c, 0x30) {
            0x30
        } else if c.UsagePage == 0x01 && caps_has(c, 0x31) {
            0x31
        } else {
            continue;
        };
        let idx = match contacts
            .iter()
            .position(|x| x.link_collection == c.LinkCollection && x.report_id == c.ReportID)
        {
            Some(i) => i,
            None => {
                contacts.push(ContactField {
                    link_collection: c.LinkCollection,
                    report_id: c.ReportID,
                    contact_id: None,
                    x: None,
                    y: None,
                });
                contacts.len() - 1
            }
        };
        let vf = mk(target);
        match target {
            0x51 => contacts[idx].contact_id = Some(vf),
            0x30 => contacts[idx].x = Some(vf),
            _ => contacts[idx].y = Some(vf),
        }
    }
    let usable = contacts.iter().filter(|c| c.x.is_some() && c.y.is_some()).count();
    if usable == 0 {
        return Err(format!(
            "no contact fields (caps: usagePage=0x{:x} usage=0x{:x} valueCaps={})",
            caps.UsagePage, caps.Usage, vlen
        ));
    }
    log_line(&format!(
        "desc ok: page=0x{:x} usage=0x{:x} inputLen={} contacts={} count={} scan={} reportId={}",
        caps.UsagePage,
        caps.Usage,
        caps.InputReportByteLength,
        usable,
        count_field.is_some(),
        scan_field.is_some(),
        has_report_id
    ));
    Ok(DevDesc {
        prep,
        has_report_id,
        contacts,
        count_field,
        scan_field,
        assembler: FrameAssembler::default(),
        logged_reports: 0,
    })
}

unsafe fn read_value(f: &ValueField, ppd: PHIDP_PREPARSED_DATA, report: &[u8]) -> Option<u32> {
    let mut v: u32 = 0;
    let st = HidP_GetUsageValue(
        HidP_Input,
        f.usage_page,
        f.link_collection,
        f.usage,
        &mut v,
        ppd,
        report,
    );
    if st == HIDP_STATUS_SUCCESS {
        Some(v)
    } else {
        None
    }
}

unsafe fn read_tip(link_collection: u16, ppd: PHIDP_PREPARSED_DATA, report: &mut [u8]) -> Option<bool> {
    let mut usages = [0u16; 16];
    let mut len: u32 = usages.len() as u32;
    let st = HidP_GetUsages(
        HidP_Input,
        0x0D,
        link_collection,
        usages.as_mut_ptr(),
        &mut len,
        ppd,
        report,
    );
    if st != HIDP_STATUS_SUCCESS {
        return None;
    }
    let n = (len as usize).min(usages.len());
    Some(usages[..n].contains(&0x42))
}

fn norm(v: u32, f: &ValueField) -> i32 {
    let span = (f.logical_max - f.logical_min) as f64;
    let n = if span > 0.0 {
        ((v as i64 - f.logical_min) as f64 / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (n * COORD_SCALE).round() as i32
}

/// 解一条原始 HID 报告 → 组帧结果（None = 与本设备触点报告无关，忽略）
unsafe fn decode_report(desc: &mut DevDesc, rep: &[u8], now: Instant) -> Option<Assembled> {
    if rep.is_empty() {
        return None;
    }
    let rid = if desc.has_report_id { rep[0] } else { 0 };
    let ppd = desc.ppd();
    let count_relevant = desc.count_field.map(|f| f.report_id == rid).unwrap_or(false);
    let mut matching = count_relevant;
    let mut report = rep.to_vec();

    let count = if count_relevant {
        read_value(&desc.count_field.unwrap(), ppd, &report).map(|v| v & 0xFF)
    } else {
        None
    };
    let scan = desc
        .scan_field
        .filter(|f| f.report_id == rid)
        .and_then(|f| read_value(&f, ppd, &report));

    // 需要的触点数：首包 count>0 时按 count；后续混合包 count=0 时按剩余待收数；
    // 无 Contact Count 的旧描述符则按字段表全收
    let mut needed = desc.contacts.len();
    if let Some(c) = count {
        needed = if c != 0 { c as usize } else { desc.assembler.remaining() };
    }
    let mut cs: Vec<Contact> = Vec::new();
    let mut valid = true;
    for cf in &desc.contacts {
        if cf.report_id != rid {
            continue;
        }
        matching = true;
        if cs.len() >= needed {
            break;
        }
        let (Some(xf), Some(yf)) = (cf.x, cf.y) else {
            valid = false;
            break;
        };
        let tip = match read_tip(cf.link_collection, ppd, &mut report) {
            Some(t) => t,
            None => {
                valid = false;
                break;
            }
        };
        let (Some(xv), Some(yv)) = (read_value(&xf, ppd, &report), read_value(&yf, ppd, &report)) else {
            valid = false;
            break;
        };
        let id = match cf.contact_id {
            Some(idf) => read_value(&idf, ppd, &report).unwrap_or(0) as u8,
            // 无 Contact ID 字段：按帧内序号生成合成 id（混合报告里每个包只有
            // 一个触点且 link_collection 相同，用 link_collection 会撞 id 被误丢帧）
            None => (desc.assembler.received() + cs.len()) as u8,
        };
        cs.push(Contact {
            id,
            tip,
            x: norm(xv, &xf),
            y: norm(yv, &yf),
        });
    }
    if !matching {
        return None; // 其它集合（鼠标/配置）的报告：忽略
    }
    if !valid {
        desc.assembler.reset();
        return Some(Assembled::Invalid);
    }
    Some(desc.assembler.push(count, scan, &cs, now))
}

/* ---------- 设备辅助 ---------- */

fn screen_size() -> (f64, f64) {
    unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN) as f64,
            GetSystemMetrics(SM_CYSCREEN) as f64,
        )
    }
}

/// 枚举系统中的精密触控板设备数（Digitizer 0x0D / Touch Pad 0x05）
unsafe fn count_touchpad_devices() -> u32 {
    let cb = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut n: u32 = 0;
    let r = GetRawInputDeviceList(None, &mut n, cb);
    if r == u32::MAX || n == 0 {
        return 0;
    }
    let mut list = vec![RAWINPUTDEVICELIST::default(); n as usize];
    let got = GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut n, cb);
    if got == u32::MAX {
        return 0;
    }
    let mut cnt = 0u32;
    for dev in list.iter().take(n as usize) {
        if dev.dwType != RIM_TYPEHID {
            continue;
        }
        let mut info = RID_DEVICE_INFO {
            cbSize: std::mem::size_of::<RID_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        let mut sz = info.cbSize;
        let k = GetRawInputDeviceInfoW(
            dev.hDevice,
            RIDI_DEVICEINFO,
            Some(&mut info as *mut RID_DEVICE_INFO as *mut core::ffi::c_void),
            &mut sz,
        );
        if k == u32::MAX {
            continue;
        }
        if info.Anonymous.hid.usUsagePage == 0x0D && info.Anonymous.hid.usUsage == 0x05 {
            cnt += 1;
        }
    }
    cnt
}

/* ---------- Raw Input 线程 ---------- */

fn spawn_raw_thread(app: AppHandle) {
    std::thread::spawn(move || unsafe {
        // 隐藏顶层窗口（不显示）：Raw Input 的 WM_INPUT 落到这里。
        // 用顶层窗口而非 message-only 窗口：部分驱动/系统版本对 message-only
        // 窗口的 RIDEV_INPUTSINK 分发不稳定
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("inkrock-ptp"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                log_line(&format!("msg window fail: {e}"));
                set_status(false, false, "手势监听窗口创建失败", &app);
                return;
            }
        };
        let rid = RAWINPUTDEVICE {
            usUsagePage: 0x0D,
            usUsage: 0x05,
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: hwnd,
        };
        match RegisterRawInputDevices(&[rid], std::mem::size_of::<RAWINPUTDEVICE>() as u32) {
            Ok(()) => {
                let devs = count_touchpad_devices();
                log_line(&format!("raw input registered (0x0D/0x05), devices={devs}"));
                let msg = if devs > 0 {
                    format!("监听已启动：检测到 {devs} 个精密触控板设备，用三指轻触一下触控板即可就绪")
                } else {
                    "监听已启动：未发现精密触控板设备（仅支持 Windows 精密触控板）".to_string()
                };
                set_status(true, false, &msg, &app);
            }
            Err(e) => {
                log_line(&format!("raw input register fail: {e}"));
                set_status(false, false, "Raw Input 注册失败，三指手势不可用", &app);
                return;
            }
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_INPUT {
                handle_wm_input(msg.lParam, &app);
            } else if msg.message == WM_INPUT_DEVICE_CHANGE {
                let dev = msg.lParam.0 as isize;
                if let Ok(mut m) = DESCS.lock() {
                    m.remove(&dev);
                }
            }
        }
        let _ = hwnd;
    });
}

unsafe fn handle_wm_input(lparam: LPARAM, app: &AppHandle) {
    let mut size = 0u32;
    let hri = windows::Win32::UI::Input::HRAWINPUT(lparam.0 as *mut core::ffi::c_void);
    let r = GetRawInputData(
        hri,
        RID_INPUT,
        None,
        &mut size,
        std::mem::size_of::<RAWINPUTHEADER>() as u32,
    );
    if r == u32::MAX || size == 0 || size > 64 * 1024 {
        return;
    }
    // u64 对齐缓冲，避免 RAWINPUT 未对齐读取
    let mut buf: Vec<u64> = vec![0u64; (size as usize + 7) / 8 + 1];
    let n = GetRawInputData(
        hri,
        RID_INPUT,
        Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
        &mut size,
        std::mem::size_of::<RAWINPUTHEADER>() as u32,
    );
    if n == u32::MAX || n == 0 {
        return;
    }
    let raw = &*(buf.as_ptr() as *const RAWINPUT);
    if raw.header.dwType != RIM_TYPEHID.0 {
        return;
    }
    RAW_MSGS.fetch_add(1, Ordering::SeqCst);
    let dev = raw.header.hDevice.0 as isize;

    // 首次见到的设备：取预解析数据建字段表（失败缓存 None，避免每条报告重试）
    let need_build = {
        let map = DESCS.lock().unwrap();
        !map.contains_key(&dev)
    };
    if need_build {
        let built = match build_desc(raw.header.hDevice) {
            Ok(d) => {
                if let Ok(mut info) = DESC_INFO.lock() {
                    *info = format!("contacts={}", d.contacts.len());
                }
                set_status(true, true, "已检测到精密触控板，三指手势就绪", app);
                Some(d)
            }
            Err(e) => {
                log_line(&format!("device {dev} descriptor fail: {e}"));
                set_status(
                    true,
                    false,
                    &format!("触控板解析失败：{e}"),
                    app,
                );
                None
            }
        };
        DESCS.lock().unwrap().insert(dev, built);
    }
    let hid: &RAWHID = &raw.data.hid;
    let sz = hid.dwSizeHid as usize;
    let cnt = hid.dwCount as usize;
    if sz == 0 || cnt == 0 || cnt > 64 || sz > 1024 {
        return;
    }
    let data_ptr = hid.bRawData.as_ptr();
    let (sw, sh) = screen_size();
    let gain = MOVE_GAIN.lock().map(|g| *g).unwrap_or(MOVE_GAIN_DEFAULT);
    let gx = sw * gain / COORD_SCALE;
    let gy = sh * gain / COORD_SCALE;
    let p = params();
    let now = Instant::now();

    let mut frames: Vec<Assembled> = Vec::new();
    {
        let mut map = DESCS.lock().unwrap();
        let Some(Some(desc)) = map.get_mut(&dev) else {
            return;
        };
        for k in 0..cnt {
            let rep = std::slice::from_raw_parts(data_ptr.add(k * sz), sz);
            if desc.logged_reports < 2 {
                let hex: String = rep.iter().take(64).map(|b| format!("{b:02x}")).collect();
                log_line(&format!("device {dev} report[{k}] sz={sz}: {hex}"));
                desc.logged_reports += 1;
            }
            if let Some(a) = decode_report(desc, rep, now) {
                frames.push(a);
            }
        }
    }
    if frames.is_empty() {
        return;
    }
    if let Ok(mut eng) = ENGINE.lock() {
        for f in frames {
            match f {
                Assembled::Frame(pts) => {
                    REPORTS.fetch_add(1, Ordering::SeqCst);
                    LAST_FINGERS.store(pts.len() as u64, Ordering::SeqCst);
                    eng.feed(&pts, gx, gy, p, Instant::now(), &mut send_action);
                }
                Assembled::Pending => {}
                Assembled::Invalid => {
                    eng.cancel(&mut send_action);
                }
            }
        }
    }
}

/* ---------- 看门狗线程：断流 / 开关关闭兜底释放左键 ---------- */

fn spawn_watchdog() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_millis(40));
        let p = params();
        if let Ok(mut eng) = ENGINE.lock() {
            eng.tick(p, Instant::now(), &mut send_action);
        }
    });
}

pub fn spawn(app: AppHandle) {
    spawn_raw_thread(app);
    spawn_watchdog();
}
