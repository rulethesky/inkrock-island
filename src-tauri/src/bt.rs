// 蓝牙设备与电量 · 状态机版 // ==============================
// 机制（按规格实现）：
// - 发现两路并行，按 MAC 合并：
//   1) WinRT AEP 枚举（BR/EDR 已连接 + BLE 已连接两个选择器，轻量 2.5s 一轮）
//      → 名称/连接态/配对态，MAC 从 AEP Id 解析
//   2) SetupAPI 全类枚举（DIGCF_PRESENT|DIGCF_ALLCLASSES，10s 一轮，重）
//      → 从实例 ID 解析 MAC；读电量值；判定 HFP 节点存在
// - 电量优先级：HFP 系统电量（经典耳机 AT 命令上报）→ BLE 系统电量
//   → GATT 兜底（0x180F 标准电池服务，独立线程 3-4s 超时；版本号作废弃批次，防慢请求拖住状态刷新）。状态模型：每设备记录读数/来源/时间/会话代次，重连沿代次+1 并作废旧读数；读数超 3 分钟过期不显示；降级：读不到电量只显示已连接，绝不填假值，枚举失败沿用上次快照

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::{GUID, HSTRING, Interface, PCWSTR};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothLEDevice};
use windows::Devices::Bluetooth::GenericAttributeProfile::{GattDeviceService, GattServiceUuids};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Storage::Streams::DataReader;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDevicePropertyW,
    SetupDiGetDeviceInstanceIdW, SetupDiDestroyDeviceInfoList, DIGCF_ALLCLASSES,
    DIGCF_PRESENT, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::{
    DEVPROPKEY, DEVPROPTYPE, DEVPKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::{HINSTANCE, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    RegisterDeviceNotificationW, TranslateMessage, DEVICE_NOTIFY_ALL_INTERFACE_CLASSES,
    WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
};
use windows::core::w;

/* ================= 状态表 ================= */

#[derive(Clone)]
struct BtDev {
    mac: u64,
    name: String,
    kind: &'static str, // headset/mouse/keyboard/other
    is_ble: bool,
    connected: bool,
    paired: bool,
    battery: Option<u8>,
    batt_src: Option<&'static str>, // "HFP" | "系统" | "GATT"
    batt_at: Option<Instant>,       // 该读数写入时间（过期判定用）
    charging: Option<bool>,
    session: u64, // 会话代次：重连沿 +1，旧读数作废
    last_seen: Option<Instant>, // 最近任一路扫描见到它的时刻（断开判定用）
    le_miss: u8, // LE 连续缺席计数（2 次才断，防 FromId 偶发失败抖动）
}

/// 前端契约（bt://devices 事件 & bluetooth_devices 命令同构）
#[derive(Serialize, Clone)]
pub struct BtDevice {
    pub name: String,
    pub kind: String,
    pub connected: bool,
    pub paired: bool,
    pub battery: Option<u8>,
    pub source: Option<String>,
    pub charging: Option<bool>,
    pub stale: bool, // 读数超 3 分钟过期
    pub batt_age_secs: Option<u64>, // 读数年龄（秒）：设备卡「N 分钟前更新」模糊度用
}

static STATE: LazyLock<Mutex<HashMap<u64, BtDev>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static EMIT_APP: LazyLock<Mutex<Option<tauri::AppHandle>>> =
    LazyLock::new(|| Mutex::new(None));

const BATT_STALE: Duration = Duration::from_secs(180);

fn kind_of(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if n.contains("headphone") || n.contains("earphone") || n.contains("buds")
        || n.contains("airpods") || n.contains("enco") || n.contains("耳机") {
        return "headset";
    }
    if n.contains("mouse") || n.contains("鼠标") {
        return "mouse";
    }
    if n.contains("keyboard") || n.contains("键盘") {
        return "keyboard";
    }
    "other"
}

static LAST_SNAP: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(String::new()));

/// 推快照：与上次推送内容一致则跳过（轮询 1.2s 一次，无变化时不再重复 emit →
/// 前端不再每 1.2s 重绘整页设备卡）。force=true 用于 60s 节拍刷新读数年龄/stale。
fn snapshot_push(reason: &str) { snapshot_push_ex(reason, false) }
fn snapshot_push_force(reason: &str) { snapshot_push_ex(reason, true) }
fn snapshot_push_ex(reason: &str, force: bool) {
    let app = { EMIT_APP.lock().unwrap().clone() };
    let Some(app) = app else { return };
    let out = collect_snapshot();
    // diff 键不含 batt_age_secs（每秒递增 → 否则永远判"有变化"，轮询每拍都推）
    let key: Vec<_> = out
        .iter()
        .map(|d| {
            (
                d.name.clone(),
                d.kind.clone(),
                d.connected,
                d.paired,
                d.battery,
                d.source.clone(),
                d.charging,
                d.stale,
            )
        })
        .collect();
    let json = serde_json::to_string(&key).unwrap_or_default();
    {
        let mut last = LAST_SNAP.lock().unwrap();
        if !force && *last == json {
            return;
        }
        *last = json;
    }
    eprintln!("[inkrock][bt] push {reason}: {} devices", out.len());
    use tauri::Emitter;
    let _ = app.emit("bt://devices", &out);
}

/// AEP 是否可用（云桌面 DevQuery 受限时 AEP 会持续空单，回退 classic+LE）。
/// 供设置视图「关于·通道状态」展示，让环境限制透明化。
pub fn aep_ok() -> bool {
    AEP_EMPTY_TICKS.load(Ordering::SeqCst) == 0
}

fn collect_snapshot() -> Vec<BtDevice> {
    let now = std::time::Instant::now();
    let mut out: Vec<BtDevice> = Vec::new();
    let st = STATE.lock().unwrap();
    for d in st.values() {
        let stale = d.batt_at.map(|t| t.elapsed() > BATT_STALE).unwrap_or(false);
        // 电量读龄（秒）：设备卡「N 分钟前更新」与过期虚化用；未读过 = None
        let age = d.batt_at.map(|t| now.duration_since(t).as_secs());
        out.push(BtDevice {
            name: d.name.clone(),
            kind: d.kind.to_string(),
            connected: d.connected,
            paired: d.paired,
            // 过期读数不显示（宁可"未上报"也不给陈旧数字）
            battery: if stale { None } else { d.battery },
            source: if stale { None } else { d.batt_src.map(|s| s.to_string()) },
            charging: d.charging,
            stale,
            batt_age_secs: age,
        });
    }
    // 稳定排序：HashMap 迭代顺序随机，快照 diff 去重要求同状态同序列化串
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.kind.cmp(&b.kind)));
    out
}

/* ================= 第 1 路：AEP 枚举（轻量，2.5s） ================= */

struct AepDev {
    mac: u64,
    name: String,
    connected: bool,
    paired: bool,
    is_ble: bool,
}

/// Id 形如 "Bluetooth#BluetoothF8:BA:98:3E:50:D4" /
/// "BluetoothLE#BluetoothLEe9db2b242b33"（LE 无冒号短段，旧解析会失败）/
/// "System.Devices.Aep#...#BluetoothXX"。通用策略：去冒号后取任意 ≥2 位的连续 hex 段的末 12 位（取最后一次）
/// （前缀 System.Devices 等只会产生短段不会命中）
fn parse_mac(s: &str) -> Option<u64> {
    let lower = s.to_lowercase().replace(':', "");
    let mut best: Option<u64> = None;
    let mut run = String::new();
    for ch in lower.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_hexdigit() {
            run.push(ch);
        } else {
            if run.len() >= 12 {
                let tail = &run[run.len() - 12..];
                if let Ok(v) = u64::from_str_radix(tail, 16) {
                    best = Some(v);
                }
            }
            run.clear();
        }
    }
    best
}

fn aep_query(aqs: &str, is_ble: bool) -> Vec<AepDev> {
    let mut out = Vec::new();
    let Ok(op) = DeviceInformation::FindAllAsyncAqsFilter(&HSTRING::from(aqs)) else {
        eprintln!("[inkrock][bt] aep: async create fail");
        return out;
    };
    let Ok(devs) = op.get() else {
        eprintln!("[inkrock][bt] aep: query fail");
        return out;
    };
    let len = devs.Size().unwrap_or(0);
    for i in 0..len {
        let Ok(info) = devs.GetAt(i) else { continue };
        let name = info
            .Name()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let mut mac = 0u64;
        if let Ok(id) = info.Id() {
            mac = parse_mac(&id.to_string_lossy()).unwrap_or(0);
        }
        if mac == 0 {
            // DeviceAddress 属性兜底（IReference<HSTRING>）
            if let Ok(pmap) = info.Properties() {
                if let Ok(v) = pmap.Lookup(&HSTRING::from("System.Devices.Aep.DeviceAddress")) {
                    if let Ok(s) =
                        v.cast::<windows::Foundation::IReference<windows::core::HSTRING>>()
                    {
                        if let Ok(hs) = s.Value() {
                            mac = parse_mac(&hs.to_string_lossy()).unwrap_or(0);
                        }
                    }
                }
            }
        }
        if mac == 0 {
            eprintln!("[inkrock][bt] aep: mac parse fail: {name:?}");
            continue;
        }
        out.push(AepDev {
            mac,
            name,
            connected: true, // 选择器已按已连接过滤
        paired: true,   // 能维持连接的 BR/EDR/BLE 外设必已配对
            is_ble,
        });
    }
    out
}

fn aep_scan() -> Vec<AepDev> {
    let mut v = aep_query(
        "System.Devices.Aep.ProtocolId:=\"{E0CBF06C-CD8B-4647-BB8A-263B43F0F974}\" AND System.Devices.Aep.IsConnected:=System.StructuredQueryType.Boolean#True",
        false,
    );
    v.extend(aep_query(
        "System.Devices.Aep.ProtocolId:=\"{BB7BB05E-5972-42B5-94FC-76EAA7084D49}\" AND System.Devices.Aep.IsConnected:=System.StructuredQueryType.Boolean#True",
        true,
    ));
    v
}

/// AEP 并入状态表：断→连接沿做会话代次 +1 并作废旧读数；扫描缺位的既有设备 = 断开（保留最近快照，勿误沿用）
fn merge_devs(devs: Vec<AepDev>, definite: bool, tag: &str) {
    let seen: Vec<u64> = devs.iter().map(|d| d.mac).collect();
    {
        let mut st = STATE.lock().unwrap();
        for d in devs {
            let entry = st.entry(d.mac).or_insert_with(|| BtDev {
                mac: d.mac,
                name: String::new(),
                kind: "other",
                is_ble: d.is_ble,
                connected: false,
                paired: false,
                battery: None,
                batt_src: None,
                batt_at: None,
                charging: None,
                session: 0,
                last_seen: None,
                le_miss: 0,
            });
            if d.name.len() > entry.name.len() {
                entry.name = d.name.clone();
            }
            entry.is_ble = d.is_ble;
            entry.paired = d.paired;
            if entry.kind == "other" {
                entry.kind = kind_of(&entry.name);
            }
            // 断→连：会话代次 +1，旧读数全部作废（防把上次电量当现在的）
            if !entry.connected && d.connected {
                entry.session += 1;
                entry.battery = None;
                entry.batt_src = None;
                entry.batt_at = None;
                eprintln!(
                    "[inkrock][bt] session {} -> {} ({}) old reads invalidated",
                    entry.session - 1, entry.session, entry.name
                );
            }
            entry.connected = d.connected;
            entry.last_seen = Some(Instant::now());
        }
        if definite {
            // AEP 名单可信：缺位即断开
            for e in st.values_mut() {
                if !seen.contains(&e.mac) {
                    e.connected = false;
                }
            }
        } else {
            // fallback（AEP 空）：classic_aep 查的是【已连接经典设备】全集 → 对经典设备
            // 缺席即断开（旧实现一律等 20s KEEP_ALIVE → 拔出耳机/关机后十几秒才通知）。
            // LE 设备（is_ble）的缺席由 le-probe 连续 miss 计数判定（2 次≈2.4s），
            // 这里仅留 20s 兜底（probe 长时间失败时仍能收敛）。
            const KEEP_ALIVE: Duration = Duration::from_secs(20);
            for e in st.values_mut() {
                if seen.contains(&e.mac) {
                    continue;
                }
                if !e.is_ble {
                    if e.connected {
                        e.connected = false;
                        eprintln!(
                            "[inkrock][bt] {} absent (classic list) -> disconnected",
                            e.name
                        );
                    }
                    continue;
                }
                let stale = e
                    .last_seen
                    .map(|t| t.elapsed() > KEEP_ALIVE)
                    .unwrap_or(true);
                if stale {
                    if e.connected {
                        eprintln!("[inkrock][bt] {} absent >20s -> disconnected", e.name);
                    }
                    e.connected = false;
                }
            }
        }
    }
    snapshot_push(tag);
}

/* ---- AEP 不可用时的发现兜底（云桌面 DevQuery 受限，实测返回 0 设备）----
   classic：BluetoothFindFirstDevice（BR/EDR 已连接，带 MAC，很轻）
   LE：已配对 LE 枚举直连验证（含 GATT 电量，重 → 4 tick 一次） */

static AEP_EMPTY_TICKS: AtomicU64 = AtomicU64::new(0);

fn classic_aep() -> Vec<AepDev> {
    let mut out = Vec::new();
    unsafe {
        use windows::Win32::Devices::Bluetooth::{
            BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindFirstRadio,
            BluetoothFindNextDevice, BluetoothFindRadioClose, BLUETOOTH_DEVICE_INFO,
            BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS,
        };
        let mut find_params = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut radio = windows::Win32::Foundation::HANDLE::default();
        let Ok(_radio_find) = BluetoothFindFirstRadio(&mut find_params, &mut radio) else {
            return out;
        };
        let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: windows::Win32::Foundation::BOOL::from(true),
            fReturnRemembered: windows::Win32::Foundation::BOOL::from(false),
            fReturnUnknown: windows::Win32::Foundation::BOOL::from(false),
            fReturnConnected: windows::Win32::Foundation::BOOL::from(true),
            fIssueInquiry: windows::Win32::Foundation::BOOL::from(false),
            cTimeoutMultiplier: 0,
            hRadio: radio,
        };
        let mut info: BLUETOOTH_DEVICE_INFO = std::mem::zeroed();
        info.dwSize = std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32;
        if let Ok(handle) = BluetoothFindFirstDevice(&search, &mut info) {
            loop {
                let name = {
                    let len = info.szName.iter().position(|&c| c == 0).unwrap_or(0);
                    String::from_utf16_lossy(&info.szName[..len]).trim().to_string()
                };
                let connected = info.fConnected.as_bool();
                if !name.is_empty() && connected {
                    out.push(AepDev {
                        mac: info.Address.Anonymous.ullLong,
                        name,
                        connected: true,
                        paired: true,
                        is_ble: false,
                    });
                }
                if BluetoothFindNextDevice(handle, &mut info).is_err() {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(handle);
        }
        let _ = BluetoothFindRadioClose(_radio_find);
        let _ = windows::Win32::Foundation::CloseHandle(radio);
    }
    out
}

fn merge_aep() {
    let devs = aep_scan();
    if devs.is_empty() {
        // AEP 空（此云桌面 DevQuery 受限，实测常态）：classic 轻量兜底；
        // LE 连接验证转独立线程（spawn_le_probe），不再阻塞本循环——旧实现在
        // 这里同步 paired_le_scan(6s)（每台 FromId 1~2s），把 2.5s 的 AEP 轮询
        // 拖成 8s+，classic 设备连接通知也被连带延迟（"蓝牙通知实时性不够"）。
        let tick = AEP_EMPTY_TICKS.fetch_add(1, Ordering::SeqCst) + 1;
        let fb = classic_aep();
        merge_devs(fb, false, &format!("fallback({tick})"));
        spawn_le_probe();
        return;
    }
    // AEP 正常返回：重置空单计数
    AEP_EMPTY_TICKS.store(0, Ordering::SeqCst);
    let n = devs.len();
    merge_devs(devs, true, &format!("aep({n})"));
}

/* ================= 第 2 路：SetupAPI 全类枚举（10s，重） ================= */

struct SysNode {
    mac: u64,
    name: String, // PnP 显示名（可能带 " Hands-Free AG" 后缀，展示前清洗）
    battery: Option<u8>,
    is_hfp: bool,
}

/// 清洗 PnP 服务节点显示名：去掉服务后缀还原设备本体名
fn clean_bt_name(raw: &str) -> String {
    let suffixes = [" Hands-Free AG", " Hands-Free HF", " AVRCP CT", " AVRCP TG", " Avrcp 传输", " Hands-Free", " AVRCP"];
    let mut cut = raw.len();
    for s in suffixes {
        if let Some(p) = raw.find(s) {
            cut = cut.min(p);
        }
    }
    raw[..cut].trim().to_string()
}

/// 从蓝牙节点实例 ID 里提取远端 MAC。实测格式全家桶（大小写不敏感）：
///   bthenum\DEV_F8BA983E50D4\...
///   bthle\DEV_E9DB2B242B33\...
///   bthenum\{UUID}_VID&..PID&..\7&..&F8BA983E50D4_C00000000   → 经典服务节点
///   bthledevice\{UUID}_DEV_VID&.._E9DB2B242B33\..            → LE 服务节点
///   bthhfenum\...（HFP 音频节点，System 类）
/// 通用策略：枚举器前缀过滤后，取任意 12 位纯 hex 段（GUID 等长段不会误中）
fn parse_inst_mac(inst_lower: &str) -> Option<u64> {
    if !(inst_lower.starts_with("bthenum\\")
        || inst_lower.starts_with("bthle\\")
        || inst_lower.starts_with("bthledevice\\")
        || inst_lower.starts_with("bthhfenum\\"))
    {
        return None;
    }
    for chunk in inst_lower.split(['\\', '_', '&']) {
        if chunk.len() == 12 && chunk.chars().all(|c| c.is_ascii_hexdigit()) {
            return u64::from_str_radix(chunk, 16).ok();
        }
    }
    None
}

fn setupapi_scan() -> Vec<SysNode> {
    let mut out = Vec::new();
    unsafe {
        // 不能限定蓝牙类：HFP/HSP 节点挂在 System 类下，会漏（规格指明）
        let Ok(devs) =
            SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES)
        else {
            eprintln!("[inkrock][bt] setupapi: classdevs fail");
            return out;
        };
        // 电量 DEVPKEY：{104EA319-6EE2-4701-BD47-8DDBF425BBE5} pid 2
// （Windows 蓝牙栈写入，HFP AT 上报与 BLE 均落此属性；实测枚举中
//   OPPO 40% / AirPods 4 100% / kinbas 67%。此前两轮用错 GUID
//   （04EABBE/83DA6326）误判"全系统无电量"，以 daozai 项目为准修复）
        let battery_key = DEVPROPKEY {
            fmtid: GUID::from_values(
                0x104EA319, 0x6EE2, 0x4701, [0xBD, 0x47, 0x8D, 0xDB, 0xF4, 0x25, 0xBB, 0xE5],
            ),
            pid: 2,
        };
        // 名字：DEVPKEY_Device_FriendlyName（{A45C254E-...} pid 14，windows-rs 官方常量）        // 曾用错的 540B947E pid 14 实为驱动服务列表
        let name_key = DEVPKEY_Device_FriendlyName;
        let mut i: u32 = 0;
        loop {
            let mut data = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(devs, i, &mut data).is_err() {
                break;
            }
            i += 1;
            let mut idbuf = [0u16; 512];
            if SetupDiGetDeviceInstanceIdW(devs, &data, Some(&mut idbuf), None).is_err() {
                continue;
            }
            let len = idbuf.iter().position(|&c| c == 0).unwrap_or(0);
            let inst = String::from_utf16_lossy(&idbuf[..len]).to_lowercase();
            let Some(mac) = parse_inst_mac(&inst) else { continue };
            // HFP 节点判定：HFP/HSP AG 服务 UUID（111F HF / 111E handsfree 实测均出现）
            let is_hfp = inst.contains("{0000111f")
                || inst.contains("{0000111e")
                || inst.contains("{00001108");
            // 电量：DEVPROP_TYPE_BYTE，1 字节，≤100
            let mut ptype = DEVPROPTYPE(0);
            let mut level = [0u8; 4];
            let battery = if SetupDiGetDevicePropertyW(
                devs,
                &data,
                &battery_key,
                &mut ptype,
                Some(&mut level),
                None,
                0,
            )
            .is_ok()
                && ptype == windows::Win32::Devices::Properties::DEVPROP_TYPE_BYTE
            {
                (level[0] != 0 && level[0] <= 100).then_some(level[0])
            } else {
                None
            };
            // 名字（FriendlyName 优先，DEVPKEY_NAME 兜底；宽字符）
            let mut ptype2 = DEVPROPTYPE(0);
            let mut nbuf = [0u8; 512];
            let name = if SetupDiGetDevicePropertyW(
                devs,
                &data,
                &name_key,
                &mut ptype2,
                Some(&mut nbuf),
                None,
                0,
            )
            .is_ok()
            {
                let u16s: Vec<u16> = nbuf
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&c| c != 0)
                    .collect();
                String::from_utf16_lossy(&u16s)
            } else {
                String::new()
            };
            if battery.is_some() || is_hfp {
                out.push(SysNode { mac, name, battery, is_hfp });
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(devs);
    }
    out
}

/// 系统读数并入状态表（优先级最高，直接覆盖 GATT 值）；电量节点存在即活跃链路（HFP/BLE 服务节点 DIGCF_PRESENT 即在线）
/// 无条目也创建（发现通道漏掉的设备由此兜底，如 LE Audio 耳机）
fn merge_sys() {
    let nodes = setupapi_scan();
    let mut updated = 0usize;
    {
        let mut st = STATE.lock().unwrap();
        for n in &nodes {
            let clean = clean_bt_name(&n.name);
            // sys 通道只服务【已知条目】：radio 扫描（AEP/classic/LE）才是设备
            // 发现与连接事实的权威。PnP 树会缓存已断开设备的电量（实测 AirPods
            // 断开后 HFP 电量属性仍返回 100%）——若据此建条目或置 connected，
            // 会每 60s "复活 → 20s 后被判死"循环跳变（本轮实测的跳变源）。
            let Some(e) = st.get_mut(&n.mac) else { continue };
            // 无电量节点不再续 last_seen：PnP 树里已断开设备的 HFP 节点/缓存电量
            // 仍会存在（实测 AirPods 断开后仍报 100%），据此续命会让断开断言被
            // 无限推迟（"Windows 显示断开很久才通知"的另一根因）。
            // 连接事实只由 classic / LE 轮询与 DBT 事件决定。
            let Some(b) = n.battery else {
                continue;
            };
            let now = Instant::now();
            // 名字取更短更干净的（去掉服务后缀的本体名）
            if !clean.is_empty() && clean.len() < e.name.len() {
                e.name = clean.clone();
            }
            // 电量只在连接中刷新：断开条目保留旧读数走 3 分钟过期（stale），
            // 重连后 sys 下轮自然回填
            if !e.connected {
                continue;
            }
            e.battery = Some(b);
            e.batt_src = Some(if n.is_hfp { "HFP" } else { "系统" });
            e.batt_at = Some(now);
            updated += 1;
            eprintln!(
                "[inkrock][bt] sys hit {clean:?} = {b}% ({})",
                if n.is_hfp { "HFP" } else { "BLE" }
            );
        }
    }
    eprintln!(
        "[inkrock][bt] sys merge: {updated} battery updates, {} nodes",
        nodes.len()
    );
    // 60s 节拍强制推一次：前端据此刷新电量年龄 / stale 虚化
    snapshot_push_force("sys");
}

/* ================= 第 3 路：GATT 兜底（缺读数即时 + 60s 周期） ================= */

static GATT_VER: AtomicU64 = AtomicU64::new(0);
static GATT_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 已配对 BLE 设备枚举内核（快模式只验连接，慢模式连 GATT 读电量）。
/// 云桌面实测：FromIdAsync ≈1-2s、GATT 读又 2-4s——旧版单一线程 3s 超时把
/// kinbas 扫灭（本轮"鼠标不见"的根因）。快模式 6s / 慢模式 9s。
/// 返回 (已连接设备列表, 扫描是否完整成功)。ok=false（枚举/超时失败）= 结果不可
/// 当作"全部离线"使用，调用方必须跳过断开断言（防一次超时把所有 LE 设备误断）。
fn paired_le_scan(with_battery: bool, timeout_ms: u64) -> (Vec<(u64, String, Option<GattBatt>)>, bool) {
    let ver = GATT_VER.load(Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::channel::<(Vec<(u64, String, Option<GattBatt>)>, bool)>();
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let mut out = Vec::new();
        let Ok(selector) = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true) else {
            eprintln!("[inkrock][bt] le-scan: selector fail");
            let _ = tx.send((out, false));
            return;
        };
        let Ok(op) = DeviceInformation::FindAllAsyncAqsFilter(&selector) else {
            eprintln!("[inkrock][bt] le-scan: async fail");
            let _ = tx.send((out, false));
            return;
        };
        let Ok(devs) = op.get() else {
            eprintln!("[inkrock][bt] le-scan: query fail");
            let _ = tx.send((out, false));
            return;
        };
        let len = devs.Size().unwrap_or(0);
        eprintln!("[inkrock][bt] le-scan: {len} paired, battery={with_battery}");
        for i in 0..len {
            let Ok(info) = devs.GetAt(i) else { continue };
            let name = info
                .Name()
                .map(|s| s.to_string_lossy().trim().to_string())
                .unwrap_or_default();
            let mut mac = 0u64;
            if let Ok(id) = info.Id() {
                let id_s = id.to_string_lossy().to_string();
                mac = parse_mac(&id_s).unwrap_or(0);
                if mac == 0 {
                    eprintln!("[inkrock][bt] le-scan: mac parse fail id={id_s:?}");
                }
            }
            if mac == 0 {
                continue;
            }
            let Ok(id) = info.Id() else { continue };
            let Ok(op2) = BluetoothLEDevice::FromIdAsync(&id) else { continue };
            let Ok(dev) = op2.get() else {
                eprintln!("[inkrock][bt] le-scan: FromId fail {:?}", name);
                continue;
            };
            let conn = dev
                .ConnectionStatus()
                .map(|s| s == BluetoothConnectionStatus::Connected)
                .unwrap_or(false);
            eprintln!("[inkrock][bt] le-scan: {name:?} conn={conn}");
            if conn {
                let level = if with_battery { battery_std(&dev) } else { None };
                out.push((mac, name, level));
            }
        }
        let _ = tx.send((out, true));
    });
    match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok((mut r, ok)) => {
            if GATT_VER.load(Ordering::SeqCst) != ver {
                eprintln!("[inkrock][bt] le-scan: batch superseded, dropped");
                r.clear();
            }
            (r, ok)
        }
        Err(_) => {
            eprintln!("[inkrock][bt] le-scan: TIMEOUT {timeout_ms}ms");
            (vec![], false)
        }
    }
}

/// 电量合并辅助：结果入状态表（可 upsert；仅连接着的才进来）
fn upsert_le(devs: Vec<(u64, String, Option<GattBatt>)>, battery_mode: bool) -> usize {
    let now = Instant::now();
    let mut updates = 0;
    let mut st = STATE.lock().unwrap();
    for (mac, name, level) in devs {
        let e = st.entry(mac).or_insert_with(|| BtDev {
            mac,
            name: name.clone(),
            kind: kind_of(&name),
            is_ble: true,
            connected: false,
            paired: true,
            battery: None,
            batt_src: None,
            batt_at: None,
            charging: None,
            session: 0,
            last_seen: None,
            le_miss: 0,
        });
        if name.len() > e.name.len() {
            e.name = name;
        }
        if !e.connected {
            e.connected = true;
        }
        e.last_seen = Some(Instant::now());
        e.le_miss = 0;
        if battery_mode && level.is_some() && (e.battery.is_none() || e.batt_src == Some("GATT")) {
            // 只有系统路（HFP/系统）未出值或本就是 GATT 读数时才写，
            // 保持系统读取的优先级
            let g = level.unwrap();
            e.battery = Some(g.level);
            e.batt_src = Some("GATT");
            e.batt_at = Some(now);
            if g.charging.is_some() {
                e.charging = g.charging;
            }
            updates += 1;
        }
    }
    updates
}

fn gatt_batch() {
    if GATT_RUNNING.swap(true, Ordering::SeqCst) {
        return; // 已有一轮在跑：并发 GATT 连接会拖慢云桌面
    }
    let ver = GATT_VER.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        // 1) 已配对 LE 直读（LE Audio / BLE 设备的正解通道，慢模式带 GATT）
        let (le_now, _le_ok) = paired_le_scan(true, 9000);
        let hits = upsert_le(le_now, true);
        if hits > 0 {
            eprintln!("[inkrock][bt] gatt(le) {hits} hits ver={ver}");
        }
        // 2) 0x180F AQS 全量（按名合并，双保险）
        for (name, level) in scan_gatt_batteries(ver) {
            let Some(g) = level else { continue };
            let now = Instant::now();
            let norm = |s: &str| s.split_whitespace().collect::<String>().to_lowercase();
            let mut st = STATE.lock().unwrap();
            for e in st.values_mut() {
                if e.battery.is_none() && norm(&e.name) == norm(&name) {
                    e.battery = Some(g.level);
                    e.batt_src = Some("GATT");
                    e.batt_at = Some(now);
                    if g.charging.is_some() {
                        e.charging = g.charging;
                    }
                }
            }
        }
        snapshot_push("gatt");
        GATT_RUNNING.store(false, Ordering::SeqCst);
    });
}

/* ---------- GATT 电量：BAS 1.1（0x2A19 电量 + 0x2BED 供电状态含充电态）----------
   解析参照 daozai bas.rs：状态报文 [flags, low, high, ..]，power=u16le；bit0 电池在位，(power>>5)&3：1=充电 2/3=放电；flags&2 有百分比 */
#[derive(Clone, Copy)]
struct GattBatt {
    level: u8,
    charging: Option<bool>,
}

fn bas_service(level: Option<u8>, status: Option<Vec<u8>>) -> Option<GattBatt> {
    if let Some(b) = status {
        if b.len() >= 3 {
            let power = u16::from_le_bytes([b[1], b[2]]);
            if power & 1 == 0 {
                return None; // 电池不在位
            }
            let charging = match (power >> 5) & 3 {
                1 => Some(true),
                2 | 3 => Some(false),
                _ => None,
            };
            let offset = if b[0] & 1 != 0 { 2 } else { 0 };
            if b[0] & 2 != 0 {
                if let Some(v) = b.get(3 + offset).copied().filter(|v| *v <= 100) {
                    return Some(GattBatt { level: v, charging });
                }
            }
            return level.map(|l| GattBatt { level: l, charging });
        }
    }
    level.map(|l| GattBatt { level: l, charging: None })
}

/// 标准电池服务（0x180F）读取：电量 0x2A19 + 供电状态 0x2BED（充电态）
fn battery_std(dev: &BluetoothLEDevice) -> Option<GattBatt> {
    let battery_svc = GattServiceUuids::Battery().ok()?;
    let result = dev.GetGattServicesForUuidAsync(battery_svc).ok()?.get().ok()?;
    let services = result.Services().ok()?;
    let mut best: Option<GattBatt> = None;
    for i in 0..services.Size().unwrap_or(0) {
        let Ok(svc) = services.GetAt(i) else { continue };
        let Ok(chars) = svc.GetCharacteristicsAsync() else { continue };
        let Ok(chars) = chars.get() else { continue };
        let Ok(clist) = chars.Characteristics() else { continue };
        let mut level: Option<u8> = None;
        let mut status: Option<Vec<u8>> = None;
        for j in 0..clist.Size().unwrap_or(0) {
            let Ok(c) = clist.GetAt(j) else { continue };
            let Ok(uuid) = c.Uuid() else { continue };
            let Ok(read) = c.ReadValueAsync() else { continue };
            let Ok(read) = read.get() else { continue };
            let Ok(buf) = read.Value() else { continue };
            let Ok(reader) = DataReader::FromBuffer(&buf) else { continue };
            let len = buf.Length().unwrap_or(0) as usize;
            if uuid == windows::core::GUID::from_values(
                0x00002A19, 0x0000, 0x1000, [0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
            ) && len == 1
            {
                if let Ok(v) = reader.ReadByte() {
                    if v <= 100 {
                        level = Some(v);
                    }
                }
            } else if uuid == windows::core::GUID::from_values(
                0x00002BED, 0x0000, 0x1000, [0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
            )
            {
                let mut bytes = vec![0u8; len.min(16)];
                let mut ok = true;
                for k in 0..bytes.len() {
                    match reader.ReadByte() {
                        Ok(b) => bytes[k] = b,
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    status = Some(bytes);
                }
            }
        }
        if let Some(c) = bas_service(level, status) {
            best = Some(match best {
                Some(b) if b.level <= c.level => b,
                _ => c,
            });
        }
    }
    best
}

/// 0x180F AQS 全量扫描（Windows 设置页同款数据源；含 0x2BED 充电态）
fn scan_gatt_batteries(ver: u64) -> Vec<(String, Option<GattBatt>)> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<(String, Option<GattBatt>)>>();
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let mut out: Vec<(String, Option<GattBatt>)> = Vec::new();
        let battery_uuid = match GattServiceUuids::Battery() {
            Ok(u) => u,
            Err(_) => {
                let _ = tx.send(out);
                return;
            }
        };
        let Ok(selector) = GattDeviceService::GetDeviceSelectorFromUuid(battery_uuid) else {
            let _ = tx.send(out);
            return;
        };
        let Ok(op) = DeviceInformation::FindAllAsyncAqsFilter(&selector) else {
            let _ = tx.send(out);
            return;
        };
        let Ok(devs) = op.get() else {
            let _ = tx.send(out);
            return;
        };
        let len = devs.Size().unwrap_or(0);
        for i in 0..len {
            let Ok(info) = devs.GetAt(i) else { continue };
            let name = info
                .Name()
                .map(|s| s.to_string_lossy().trim().to_string())
                .unwrap_or_default();
            let Ok(id) = info.Id() else { continue };
            let Ok(op2) = GattDeviceService::FromIdAsync(&id) else { continue };
            let Ok(svc) = op2.get() else { continue };
            let Ok(chars) = svc.GetCharacteristicsAsync() else { continue };
            let Ok(chars) = chars.get() else { continue };
            let Ok(clist) = chars.Characteristics() else { continue };
            let mut level: Option<u8> = None;
            let mut status: Option<Vec<u8>> = None;
            for j in 0..clist.Size().unwrap_or(0) {
                let Ok(c) = clist.GetAt(j) else { continue };
                let Ok(cu) = c.Uuid() else { continue };
                let Ok(rv) = c.ReadValueAsync() else { continue };
                let Ok(rv) = rv.get() else { continue };
                let Ok(buf) = rv.Value() else { continue };
                let Ok(reader) = DataReader::FromBuffer(&buf) else { continue };
                let blen = buf.Length().unwrap_or(0) as usize;
                if cu == windows::core::GUID::from_values(
                    0x00002A19, 0x0000, 0x1000, [0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
                ) && blen == 1
                {
                    if let (Ok(level_b), None) = (reader.ReadByte(), level.as_ref()) {
                        if level_b <= 100 {
                            level = Some(level_b);
                        }
                    }
                } else if cu == windows::core::GUID::from_values(
                    0x00002BED, 0x0000, 0x1000, [0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
                ) && status.is_none()
                {
                    let mut bytes = vec![0u8; blen.min(16)];
                    let mut ok = true;
                    for k in 0..bytes.len() {
                        match reader.ReadByte() {
                            Ok(b) => bytes[k] = b,
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok {
                        status = Some(bytes);
                    }
                }
            }
            if let Some(g) = bas_service(level, status) {
                out.push((name, Some(g)));
            }
        }
        let _ = tx.send(out);
    });
    match rx.recv_timeout(Duration::from_secs(4)) {
        Ok(mut r) => {
            if GATT_VER.load(Ordering::SeqCst) != ver {
                r.clear();
            }
            r
        }
        Err(_) => vec![],
    }
}

/* ================= 三档刷新线程 ================= */

/* ================= DBT 广播监听（毫秒级连接/断开检测） =================
   轮询周期（classic 2.5s / LE 快扫 4 tick≈10s）决定了旧方案"连接动画姗姗来迟"。
   本段注册系统设备接口通知（RegisterDeviceNotificationW 全接口类）：
   - DBT_DEVICEARRIVAL      → 立即触发一次快扫（classic radio 枚举 + LE 直连验证），
     连接事实仍由扫描确认（不轻信广播，防部分 profile 短暂起停误报连接）
   - DBT_DEVICEREMOVECOMPLETE → MAC 记入待断言队列，快扫缺席复核后才置断开
     （双确认：广播移除 + 快扫缺席，防"单 profile 断开但整机仍连"误断）
   快扫线程 RUNNING 防重入；扫描期间新到的断开 MAC 累积，扫完自动补一轮。 */

static DBT_SCAN_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DBT_PENDING_OFF: LazyLock<Mutex<Vec<u64>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static LE_PROBE_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LE_PROBE_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// LE 连接态验证（实测：枚举 24ms + 每台 FromId 31ms，总耗 <100ms —— 足够跟上
/// A 路 1.2s 轮询；旧实现因误以为 FromId 1~2s 而加了 6s 节流，导致 LE 连接/
/// 断开通知要 6~12s，是"Windows 都断开很久才通知"的主因之一）。
/// - 不再节流：每次调用立即跑；跑着时再次调用置 PENDING，结束后自动补一轮；
/// - 缺席判定：连续 miss≥2（≈2.4s）才置断开，防单次 FromId 偶发失败抖动；
///   DBT 移除事件点名的 MAC 单次缺席即断；
/// - 扫描失败（ok=false）直接放弃本轮，绝不把"扫描失败"当"全部离线"。
fn spawn_le_probe() {
    if LE_PROBE_RUNNING.swap(true, Ordering::SeqCst) {
        LE_PROBE_PENDING.store(true, Ordering::SeqCst);
        return;
    }
    std::thread::spawn(|| {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let (fresh, ok) = paired_le_scan(false, 3000);
        if ok {
            let now = Instant::now();
            let mut need_batt = false;
            {
                let mut st = STATE.lock().unwrap();
                let fresh_macs: Vec<u64> = fresh.iter().map(|x| x.0).collect();
                for (mac, name, _) in &fresh {
                    let e = st.entry(*mac).or_insert_with(|| BtDev {
                        mac: *mac,
                        name: name.clone(),
                        kind: kind_of(name),
                        is_ble: true,
                        connected: false,
                        paired: true,
                        battery: None,
                        batt_src: None,
                        batt_at: None,
                        charging: None,
                        session: 0,
                        last_seen: None,
                        le_miss: 0,
                    });
                    if name.len() > e.name.len() {
                        e.name = name.clone();
                    }
                    if !e.connected {
                        e.connected = true;
                        e.session += 1;
                        e.battery = None;
                        e.batt_src = None;
                        e.batt_at = None;
                        eprintln!("[inkrock][bt] {} connected (le-probe)", e.name);
                    }
                    e.last_seen = Some(now);
                    e.le_miss = 0;
                    if e.battery.is_none() {
                        need_batt = true;
                    }
                }
                // DBT 移除事件点名的 MAC：本次缺席即断
                let pending: Vec<u64> = std::mem::take(&mut *DBT_PENDING_OFF.lock().unwrap());
                for e in st.values_mut() {
                    if !e.is_ble || !e.connected {
                        continue;
                    }
                    if fresh_macs.contains(&e.mac) {
                        e.le_miss = 0;
                        continue;
                    }
                    e.le_miss = e.le_miss.saturating_add(1);
                    let by_event = pending.contains(&e.mac);
                    if by_event || e.le_miss >= 2 {
                        e.connected = false;
                        e.le_miss = 0;
                        eprintln!(
                            "[inkrock][bt] {} absent (le{}) -> disconnected",
                            e.name,
                            if by_event { ",dbt" } else { "" }
                        );
                    }
                }
            }
            snapshot_push("le-probe");
            if need_batt {
                gatt_batch();
            }
        }
        LE_PROBE_RUNNING.store(false, Ordering::SeqCst);
        if LE_PROBE_PENDING.swap(false, Ordering::SeqCst) {
            spawn_le_probe();
        }
    });
}

/// DBT 事件入口：arrival / remove 都立即做一轮 classic 快扫（毫秒级）并唤一轮
/// LE 探针（<100ms）→ 设备插拔/开关机的事件路径延迟压到 ~0.1s 级。
fn dbt_queue(arriving: bool, macs: Vec<u64>) {
    if !arriving {
        DBT_PENDING_OFF.lock().unwrap().extend(macs);
    }
    if DBT_SCAN_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let fb = classic_aep();
        merge_devs(fb, false, "dbt");
        spawn_le_probe();
        DBT_SCAN_RUNNING.store(false, Ordering::SeqCst);
    });
}

/// 蓝牙设备路径中滑窗提取 12 位十六进制段并解析为 MAC。
/// GUID 尾巴 00805f9b34fb 等固定段也会成为候选，但与真实设备 MAC 匹配不上，
/// 在断言/合并时自然落空——无需特判。
fn dbt_macs_from_path(path: &str) -> Vec<u64> {
    let b = path.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_hexdigit() {
            i += 1;
            continue;
        }
        let s = i;
        while i < b.len() && b[i].is_ascii_hexdigit() {
            i += 1;
        }
        if i - s == 12 {
            if let Ok(v) = u64::from_str_radix(&path[s..i], 16) {
                out.push(v);
            }
        }
    }
    out
}

#[repr(C)]
struct DevIfNotify {
    size: u32,
    dev_type: u32,
    reserved: u32,
    class_guid: GUID,
    name: [u16; 1],
}

unsafe extern "system" fn dbt_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    const WM_DEVICECHANGE: u32 = 0x0219;
    const DBT_DEVICEARRIVAL: u32 = 0x8000;
    const DBT_DEVICEREMOVECOMPLETE: u32 = 0x8004;
    const DBT_DEVTYP_DEVICEINTERFACE: u32 = 0x00000005;
    if msg == WM_DEVICECHANGE {
        let kind = wp.0 as u32;
        if matches!(kind, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) && lp.0 != 0 {
            let dev_type = *(lp.0 as *const u32).add(1);
            if dev_type == DBT_DEVTYP_DEVICEINTERFACE {
                // DEV_BROADCAST_DEVICEINTERFACE_W：3×u32 头 + 4×u32 GUID + 宽字符路径（偏移 28B）
                let base = lp.0 as *const u16;
                let mut buf = Vec::new();
                for i in 0..512 {
                    let c = *base.add(14 + i);
                    if c == 0 {
                        break;
                    }
                    buf.push(c);
                }
                let path = String::from_utf16_lossy(&buf);
                if path.to_ascii_uppercase().contains("BTH") {
                    eprintln!(
                        "[inkrock][bt] dbt event {} {}",
                        if kind == DBT_DEVICEARRIVAL { "arrival" } else { "remove" },
                        path
                    );
                    dbt_queue(kind == DBT_DEVICEARRIVAL, dbt_macs_from_path(&path));
                }
            }
        }
        return LRESULT(1);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// DBT 监听线程：隐藏顶层窗口 + 全接口类设备通知。
/// 必须是普通顶层窗口——HWND_MESSAGE 的 message-only 窗口收不到系统广播。
pub fn spawn_dbt_watcher() {
    std::thread::spawn(|| unsafe {
        let hmod = GetModuleHandleW(None).unwrap_or_default();
        let cls = WNDCLASSW {
            lpfnWndProc: Some(dbt_wndproc),
            hInstance: hmod.into(),
            lpszClassName: w!("inkrock_dbt_wnd"),
            ..Default::default()
        };
        if RegisterClassW(&cls) == 0 {
            eprintln!("[inkrock][bt] dbt RegisterClass failed");
            return;
        }
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("inkrock_dbt_wnd"),
            w!("inkrock_dbt"),
            WINDOW_STYLE(0), // 隐藏纯接收窗口
            0,
            0,
            0,
            0,
            None,
            None,
            HINSTANCE(hmod.0),
            None,
        ) else {
            eprintln!("[inkrock][bt] dbt CreateWindow failed");
            return;
        };
        // 蓝牙 profile 节点的 arrival/remove 不在默认广播里，必须显式注册
        // 全接口类设备通知（DBT_DEVTYP_DEVICEINTERFACE + ALL_INTERFACE_CLASSES）
        let filter = DevIfNotify {
            size: std::mem::size_of::<DevIfNotify>() as u32,
            dev_type: 5,
            reserved: 0,
            class_guid: GUID::from_values(0, 0, 0, [0; 8]),
            name: [0],
        };
        match RegisterDeviceNotificationW(
            HANDLE(hwnd.0),
            &filter as *const DevIfNotify as *const std::ffi::c_void,
            DEVICE_NOTIFY_ALL_INTERFACE_CLASSES,
        ) {
            Ok(_) => eprintln!("[inkrock][bt] dbt watcher ready (all interface classes)"),
            Err(e) => eprintln!("[inkrock][bt] dbt RegisterDeviceNotification FAILED: {e}"),
        }
        let mut msg = MSG::default();
        loop {
            if GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });
}

pub fn spawn_bt_worker(app: tauri::AppHandle) {
    {
        let mut g = EMIT_APP.lock().unwrap();
        *g = Some(app);
    }
    // A 路：连接态 1.2s（AEP/classic 轻量；LE 扫描已拆到异步探针，不再拖慢本循环）
    std::thread::spawn(|| loop {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        merge_aep();
        // AEP 空（本机常态）时 merge_aep 内部已做：classic 枚举权威合并 +
        // LE 探针立即一轮（不再 6s 节流、不再 12s suspect 二次确认）
        std::thread::sleep(Duration::from_millis(1200));
    });
    // B 路：系统电量 60s（SetupAPI 全类，重；启动错峰）
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(6));
        loop {
            merge_sys();
            std::thread::sleep(Duration::from_secs(60));
        }
    });
    // C 路：GATT 兜底 60s（与 B 路错开 30s）
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        loop {
            gatt_batch();
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

/// 兼容命令：前端首次拉取手动刷新
#[tauri::command]
pub async fn bluetooth_devices() -> Result<Vec<BtDevice>, String> {
    let mut out = collect_snapshot();
    out.sort_by_key(|d| std::cmp::Reverse(d.battery.unwrap_or(0)));
    Ok(out)
}
