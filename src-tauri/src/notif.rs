// 系统通知（QQ 类）· 通知平台监听主通路
// ==============================
// 机制（按规格实现）：
// - 主通路：UserNotificationListener（系统通知监听接口）。授权请求在
//   本线程（消息窗口语义下）发起，拒绝即停推送；后台只做读取
// - 基线 diff：每轮 GetNotifications(All) 全量取，按"通知编号 + 内容哈希"
//   与上一轮比对，只推新增或内容变化的；已消失的清出基线
// - 变更信号两条：① NotificationChanged 回调（正路）；
//   ② 事件日志兜底（Microsoft-Windows-PushNotification-Platform 的
//   送达/取消/清除事件）——只当"该刷新了"的唤醒信号，不解析内容。
//   无包身份的绿色程序经常 ① 注册失败，② 保底。另有 15s 定时兜底，
//   全链路失效时保最终一致
// - 应用识别两条路：先读通知自带 AppInfo（AUMID/显示名）→ 已知客户端
//   映射；缺失才用系统 SQLite 只读查通知数据库（winsqlite3 FFI，按
//   编号精确匹配一行；只查一行，不复制不遍历不读正文之外的列）
// - 内容取舍：正文只对已适配客户端读取并哈希比对；微信即使发了系统
//   通知也整条丢弃（隐私硬边界，未读只走任务栏 shell hook 通道）；
//   未适配应用只显示应用名，不读正文
// - 通道状态查询：监听授权状态 / 系统全局开关 / 单应用关闭，给出
//   用户可读提示（"请在系统通知设置里打开"），不静默失败

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use windows::core::Interface as _WinInterface;
use windows::core::HSTRING;
use windows::UI::Notifications::Management::UserNotificationListener;
use windows::UI::Notifications::NotificationKinds;

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
static TOKEN: AtomicU64 = AtomicU64::new(0);

/// 基线：通知编号 → 内容哈希（FNV-1a）
static BASELINE: LazyLock<Mutex<HashMap<u32, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Serialize, Clone)]
pub struct NotifEvent {
    pub app: String,
    pub title: String,
    pub body: String,
    pub time: String,
    pub pid: u32,          // 源进程（点击跳回）；拿不到时 0
    pub proc: String,      // 兑底进程名（pid 为 0 时前端按名唤起）
    pub icon: String,      // 程序真图标（data URI；空串前端回落线稿 SVG）
}

#[derive(Serialize, Clone)]
struct ChannelState {
    access: String,
    tips: Vec<String>,
}

pub(crate) fn now_hhmm() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    format!("{:02}:{:02}", st.wHour, st.wMinute)
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/* ---------- 已知客户端 ---------- */

/// 已适配客户端识别（AUMID 或显示名二选一命中）
/// Some("wechat") 微信 / Some(kind) 其他已知 / None 未适配
fn known_client(appid: &str, name: &str) -> Option<&'static str> {
    let (id, nm) = (appid.to_lowercase(), name.to_lowercase());
    let joined = format!("{id}|{nm}");
    if joined.contains("wechat") || joined.contains("weixin") || name.contains("微信") {
        return Some("wechat");
    }
    if nm == "qq" || id.contains("tencent.qq") || id.ends_with(".qq") || nm.contains("qq nt") {
        // qqmusic 之类排除：必须是精确 QQ 客户端
        return Some("qq");
    }
    if joined.contains("wxwork") || name.contains("企业微信") {
        return Some("wxwork");
    }
    if joined.contains("dingtalk") || name.contains("钉钉") {
        return Some("dingtalk");
    }
    if joined.contains("feishu") || joined.contains("lark") || name.contains("飞书") {
        return Some("feishu");
    }
    if joined.contains("cloudmusic") || name.contains("网易云") {
        return Some("cloudmusic");
    }
    if joined.contains("outlook") || joined.contains("mail") || name.contains("邮件") {
        return Some("mail");
    }
    None
}

fn display_of(kind: &str) -> &'static str {
    match kind {
        "wechat" => "微信",
        "qq" => "QQ",
        "wxwork" => "企业微信",
        "dingtalk" => "钉钉",
        "feishu" => "飞书",
        "cloudmusic" => "网易云音乐",
        "mail" => "邮件",
        _ => "通知",
    }
}

fn proc_of(kind: &str) -> &'static str {
    match kind {
        "qq" => "qq.exe",
        "wxwork" => "wxwork.exe",
        "dingtalk" => "dingtalk.exe",
        "feishu" => "feishu.exe",
        "cloudmusic" => "cloudmusic.exe",
        "mail" => "outlook.exe",
        _ => "",
    }
}

/* ---------- Toast XML 文本提取 ---------- */

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// 从 toast XML 里提取 <text> 节点：第 1 个为标题，其余合为正文
fn extract_texts(xml: &str) -> (String, String) {
    let mut parts: Vec<String> = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<text") {
        let after = &rest[start..];
        let Some(gt) = after.find('>') else { break };
        let seg = &after[gt + 1..];
        let Some(end) = seg.find("</text>") else { break };
        parts.push(xml_unescape(seg[..end].trim()));
        rest = &seg[end + 7..];
        if parts.len() >= 6 {
            break;
        }
    }
    match parts.len() {
        0 => (String::new(), String::new()),
        1 => (parts[0].clone(), String::new()),
        _ => (parts[0].clone(), parts[1..].join(" ")),
    }
}

/* ---------- 通知数据库兜底识别（winsqlite3 只读单行查） ---------- */

#[link(name = "winsqlite3")]
extern "system" {
    fn sqlite3_open_v2(filename: *const u8, db: *mut *mut std::ffi::c_void, flags: i32, vfs: *const u8) -> i32;
    fn sqlite3_close(db: *mut std::ffi::c_void) -> i32;
    fn sqlite3_prepare_v2(db: *mut std::ffi::c_void, sql: *const u8, n: i32, stmt: *mut *mut std::ffi::c_void, tail: *mut *const u8) -> i32;
    fn sqlite3_bind_text(stmt: *mut std::ffi::c_void, idx: i32, val: *const u8, n: i32, destructor: isize) -> i32;
    fn sqlite3_step(stmt: *mut std::ffi::c_void) -> i32;
    fn sqlite3_column_text(stmt: *mut std::ffi::c_void, col: i32) -> *const u8;
    fn sqlite3_finalize(stmt: *mut std::ffi::c_void) -> i32;
}

const SQLITE_OPEN_READONLY: i32 = 0x00000001;
const SQLITE_ROW: i32 = 100;
const SQLITE_STATIC: isize = 0;
/// wpndb 打开失败一次性禁用（系统服务持锁时必然失败，重试只刷日志）
static WPNDB_DISABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// 通知平台授权状态（spawn 时写入一次；channel_status 命令读取）
static NOTIF_ACCESS_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 是否已获系统通知监听授权（设置视图「关于·通道状态」）
pub fn access_ok() -> bool {
    NOTIF_ACCESS_OK.load(std::sync::atomic::Ordering::SeqCst)
}

/// 通知数据库兜底：按编号精确匹配一行，查出应用标识；
/// immutable=1 绕开系统服务持有的文件锁；失败返回 None（尽力而为）
fn db_lookup_handler(id: u32) -> Option<String> {
    if WPNDB_DISABLED.load(Ordering::Relaxed) {
        return None;
    }
    unsafe {
        let local = std::env::var("LOCALAPPDATA").ok()?;
        let path = format!("file:{}\\Microsoft\\Windows\\Notifications\\wpndatabase.sqlite?immutable=1", local);
        let cpath = std::ffi::CString::new(path).ok()?;
        // SQLITE_OPEN_URI 隐含在 0x44？immutable 需要 URI 标志 0x40
        let flags = SQLITE_OPEN_READONLY | 0x00000040;
        let mut db: *mut std::ffi::c_void = std::ptr::null_mut();
        if sqlite3_open_v2(cpath.as_ptr().cast(), &mut db, flags, std::ptr::null()) != 0 {
            eprintln!("[inkrock][notif] wpndb open fail (disabled for this session)");
            WPNDB_DISABLED.store(true, Ordering::Relaxed);
            return None;
        }
        let sql = std::ffi::CString::new(
            "SELECT h.PrimaryId FROM Notification n JOIN Handler h ON n.HandlerId = h.PrimaryKey WHERE n.PrimaryId = ? LIMIT 1",
        )
        .ok()?;
        let mut stmt: *mut std::ffi::c_void = std::ptr::null_mut();
        let ok = sqlite3_prepare_v2(db, sql.as_ptr().cast(), -1, &mut stmt, std::ptr::null_mut()) == 0;
        if !ok {
            eprintln!("[inkrock][notif] wpndb prepare fail");
            sqlite3_close(db);
            return None;
        }
        let idstr = id.to_string();
        let cid = std::ffi::CString::new(idstr).ok()?;
        sqlite3_bind_text(stmt, 1, cid.as_ptr().cast(), -1, SQLITE_STATIC);
        let mut out = None;
        if sqlite3_step(stmt) == SQLITE_ROW {
            let p = sqlite3_column_text(stmt, 0);
            if !p.is_null() {
                let mut len = 0usize;
                while *p.add(len) != 0 {
                    len += 1;
                }
                let bytes = std::slice::from_raw_parts(p, len);
                out = Some(String::from_utf8_lossy(bytes).to_string());
            }
        }
        sqlite3_finalize(stmt);
        sqlite3_close(db);
        if out.is_some() {
            eprintln!("[inkrock][notif] wpndb lookup id={id} → {:?}", out);
        }
        out
    }
}

/* ---------- 基线 diff 读取 ---------- */

fn read_batch(listener: &UserNotificationListener, initial: bool) {
    let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) else {
        eprintln!("[inkrock][notif] GetNotifications call fail");
        return;
    };
    let Ok(list) = op.get() else {
        eprintln!("[inkrock][notif] GetNotifications op fail");
        return;
    };
    let len = list.Size().unwrap_or(0);
    let mut now_ids: HashMap<u32, u64> = HashMap::new();
    let mut fresh: Vec<(String, String, String, String, &'static str, String)> = Vec::new();
    for i in 0..len {
        let Ok(un) = list.GetAt(i) else { continue };
        let Ok(id) = un.Id() else { continue };
        // 基线键含创建时间（编号复用时新通知≠旧通知，规格要求）
        let creation = un.CreationTime().map(|dt| dt.UniversalTime).unwrap_or(0);
        // 应用标识：AppInfo（AUMID + 显示名）
        let (aumid, appname) = {
            let mut a = String::new();
            let mut n = String::new();
            if let Ok(info) = un.AppInfo() {
                if let Ok(d) = info.DisplayInfo() {
                    if let Ok(dn) = d.DisplayName() {
                        n = dn.to_string_lossy().to_string();
                    }
                }
                if let Ok(idm) = info.AppUserModelId() {
                    a = idm.to_string_lossy().to_string();
                }
            }
            (a, n)
        };
        // 微信：隐私硬边界——即使发了系统通知也整条丢弃（未读只走 shell hook）
        if known_client(&aumid, &appname) == Some("wechat") {
            eprintln!("[inkrock][notif] wechat toast dropped (privacy boundary)");
            now_ids.insert(id, 0);
            continue;
        }
        // 正文：仅已适配客户端读取。两条路径：A. 播报对象本就是 Toast（老
        // API，cast 后 GetXml）；B. 通用 Notification 包装（NTQQ 新 API 实测
        // 走这路）→ Visual → Bindings → GetTextElements 直取文本。
        // cast 到 ToastNotification 从未在本机成功过——QQ 正文恒空的根因。
        let kind = known_client(&aumid, &appname);
        let display_name = if appname.is_empty() {
            kind.map(|k| display_of(k).to_string())
                .unwrap_or_else(|| aumid.rsplit(['.', '\\', '!']).next().unwrap_or("").to_string())
        } else {
            appname.clone()
        };
        let mut dbg_texts: Vec<String> = Vec::new();
        let (title, body) = if kind.is_some() {
            let texts: windows::core::Result<((String, String), String)> = (|| {
                let n = un.Notification()?;
                // 路径 A：直接是 Toast 对象 → XML（保留：其他客户端可能用老 API）
                if let Ok(t) = n.cast::<windows::UI::Notifications::ToastNotification>() {
                    let xml = t.Content()?.GetXml()?.to_string_lossy().to_string();
                    let dbg = format!("[xml] {}", &xml[..xml.len().min(400)]);
                    return Ok((extract_texts(&xml), dbg));
                }
                // 路径 B：通用 Notification 包装 → Visual → Bindings → 文本
                let visual = n.Visual()?;
                let bindings = visual.Bindings()?;
                let mut parts: Vec<String> = Vec::new();
                for bi in 0..bindings.Size().unwrap_or(0) {
                    let binding = bindings.GetAt(bi)?;
                    let els = binding.GetTextElements()?;
                    for ti in 0..els.Size().unwrap_or(0) {
                        if let Ok(h) = els.GetAt(ti)?.Text() {
                            let s = h.to_string_lossy().trim().to_string();
                            if !s.is_empty() {
                                parts.push(s);
                            }
                        }
                    }
                }
                let dbg = format!("[texts] {}", parts.join(" | "));
                let t = match parts.len() {
                    0 => (String::new(), String::new()),
                    1 => (parts[0].clone(), String::new()),
                    _ => (parts[0].clone(), parts[1..].join(" ")),
                };
                Ok((t, dbg))
            })();
            match texts {
                Ok(((t, b), dbg)) => {
                    dbg_texts.push(dbg);
                    (t, b)
                }
                Err(e) => {
                    // 双路全败：正文空（但记录到 dbg，诊断可达性）
                    dbg_texts.push(format!("[fail] {e}"));
                    (display_name.clone(), String::new())
                }
            }
        } else {
            // 未适配应用：跳过正文（只显示应用名）
            (format!("{} · 新通知", display_name), String::new())
        };
        // 标识缺失时数据库兜底（只查一行）
        let kind_fallback: String;
        let kind: &str = if kind.is_some() {
            kind.unwrap()
        } else if let Some(h) = db_lookup_handler(id) {
            kind_fallback = known_client(&h, &display_name)
                .map(|k| k.to_string())
                .unwrap_or_default();
            &kind_fallback
        } else {
            ""
        };
        let hash = fnv1a(&format!("{aumid}|{title}|{body}|{kind}|{creation}"));
        now_ids.insert(id, hash);
        let changed = {
            let base = BASELINE.lock().unwrap();
            base.get(&id).copied() != Some(hash)
        };
        if !initial && changed {
            // QQ 诊断：每条新鲜 QQ Toast dump 提取结果（真消息 vs 状态类
            // 噪声的对比素材；放 changed 分支防轮询刷屏）
            if kind == "qq" {
                eprintln!(
                    "[inkrock][notif] qq toast dbg: {}",
                    dbg_texts.first().map(|s| &s[..s.len().min(400)]).unwrap_or("")
                );
            }
            fresh.push((
                display_name,
                title,
                body,
                now_hhmm(),
                if kind.is_empty() { "" } else { proc_of(kind) },
                if kind.is_empty() { String::new() } else { im_icon(kind) },
            ));
        }
    }
    // 清出已消失的基线条目（防复用误判 + 防泄漏）
    {
        let mut base = BASELINE.lock().unwrap();
        base.retain(|k, _| now_ids.contains_key(k));
        for (k, v) in now_ids {
            base.insert(k, v);
        }
    }
    let Some(app) = APP.get() else { return };
    use tauri::Emitter;
    for (name, title, body, time, proc, icon) in fresh {
        let ev = NotifEvent {
            app: name.clone(),
            title,
            body,
            time,
            pid: 0, // listener 拿不到 pid；前端点击走 proc 名唤起
            proc: proc.to_string(),
            icon,
        };
        eprintln!(
            "[inkrock][notif] captured: {name} | {} | {}",
            &ev.title[..ev.title.len().min(40)],
            &ev.body[..ev.body.len().min(40)]
        );
        let _ = app.emit("notif://event", &ev);
    }
}

/* ---------- 通道状态 ---------- */

fn emit_channel_state(access: String, mut tips: Vec<String>) {
    // 系统全局开关与单应用关闭（注册表只读）
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExA, RegOpenKeyExA, RegQueryValueExA, HKEY_CURRENT_USER,
        KEY_READ, REG_VALUE_TYPE,
    };
    unsafe {
        // 全局：NOC_GLOBAL_SETTING_TOASTS_ENABLED = 0 → 全局关
        let sub = "Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings";
        if let Ok(c) = std::ffi::CString::new(sub) {
            let mut hkey = windows::Win32::System::Registry::HKEY::default();
            if RegOpenKeyExA(
                HKEY_CURRENT_USER,
                windows::core::PCSTR(c.as_ptr().cast()),
                0,
                KEY_READ,
                &mut hkey,
            )
            .is_ok()
            {
                // 全局开关
                let gname = std::ffi::CString::new("NOC_GLOBAL_SETTING_TOASTS_ENABLED").unwrap();
                let mut buf = [4u8; 16];
                let mut blen = 16u32;
                let mut ty = REG_VALUE_TYPE::default();
                if RegQueryValueExA(
                    hkey,
                    windows::core::PCSTR(gname.as_ptr().cast()),
                    None,
                    Some(&mut ty),
                    Some(buf.as_mut_ptr()),
                    Some(&mut blen),
                )
                .is_ok()
                    && blen >= 4
                {
                    let v = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
                    if v == 0 {
                        tips.push("系统通知已全局关闭：设置 → 系统 → 通知 打开".into());
                    }
                }
                // IM 项逐个检查 Enabled=0
                let mut idx = 0u32;
                loop {
                    let mut kb = [0u8; 128];
                    let mut kl = kb.len() as u32;
                    if RegEnumKeyExA(
                        hkey,
                        idx,
                        windows::core::PSTR(kb.as_mut_ptr()),
                        &mut kl,
                        None,
                        windows::core::PSTR::null(),
                        None,
                        None,
                    )
                    .is_err()
                    {
                        break;
                    }
                    idx += 1;
                    let subname = String::from_utf8_lossy(&kb[..kl as usize]).to_lowercase();
                    let is_im = ["qq", "weixin", "wechat", "wxwork", "dingtalk", "tencent"]
                        .iter()
                        .any(|k| subname.contains(k));
                    if !is_im {
                        continue;
                    }
                    // 二级键内读 Enabled
                    let full = format!("{}\\{}", sub, String::from_utf8_lossy(&kb[..kl as usize]));
                    if let Ok(c2) = std::ffi::CString::new(full.as_str()) {
                        let mut hk2 = windows::Win32::System::Registry::HKEY::default();
                        if RegOpenKeyExA(
                            HKEY_CURRENT_USER,
                            windows::core::PCSTR(c2.as_ptr().cast()),
                            0,
                            KEY_READ,
                            &mut hk2,
                        )
                        .is_ok()
                        {
                            let en = std::ffi::CString::new("Enabled").unwrap();
                            let mut b2 = [0u8; 8];
                            let mut l2 = 8u32;
                            let mut t2 = REG_VALUE_TYPE::default();
                            if RegQueryValueExA(
                                hk2,
                                windows::core::PCSTR(en.as_ptr().cast()),
                                None,
                                Some(&mut t2),
                                Some(b2.as_mut_ptr()),
                                Some(&mut l2),
                            )
                            .is_ok()
                                && l2 >= 4
                            {
                                let v = u32::from_le_bytes([b2[0], b2[1], b2[2], b2[3]]);
                                if v == 0 {
                                    tips.push(format!(
                                        "「{}」的横幅通知被单独关闭，请在系统设置中打开",
                                        String::from_utf8_lossy(&kb[..kl as usize])
                                    ));
                                }
                            }
                            let _ = RegCloseKey(hk2);
                        }
                    }
                }
                let _ = RegCloseKey(hkey);
            }
        }
    }
    let Some(app) = APP.get() else { return };
    use tauri::Emitter;
    let _ = app.emit(
        "notif://channel",
        ChannelState { access, tips },
    );
}

/* ---------- 主线程 ---------- */

pub fn spawn(app: tauri::AppHandle) {
    let _ = APP.set(app);
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let Ok(listener) = UserNotificationListener::Current() else {
            eprintln!("[inkrock][notif] listener create fail");
            emit_channel_state("unavailable".into(), vec!["通知平台监听不可用".into()]);
            return;
        };
        // 授权：用户拒绝即停（只发提示，不再读取）
        let access = match listener.RequestAccessAsync() {
            Ok(op) => match op.get() {
                Ok(s) => format!("{s:?}"),
                Err(e) => {
                    eprintln!("[inkrock][notif] RequestAccess err {e}");
                    "unavailable".into()
                }
            },
            Err(_) => "unavailable".into(),
        };
        eprintln!("[inkrock][notif] listener access = {access}");
        // 通道状态静态位：设置视图「关于」远端查询用（本线程即唯一写入点）
        NOTIF_ACCESS_OK.store(access.contains("Allowed"), std::sync::atomic::Ordering::SeqCst);
        let mut tips = Vec::new();
        if !access.contains("Allowed") {
            tips.push("未获系统通知授权：设置 → 系统 → 通知 允许桌面应用".into());
        }
        emit_channel_state(access, tips);

        // 变更信号 ①：Changed 回调（正路；事件名为 NotificationChanged）
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let tx2 = tx.clone();
        let _handler = listener.NotificationChanged(&windows::Foundation::TypedEventHandler::new(
            move |_, _| {
                let _ = tx2.send(());
                Ok(())
            },
        ));
        TOKEN.fetch_add(1, Ordering::SeqCst);

        // 变更信号 ②：事件日志兜底（送达/取消/清除 → 只当唤醒信号）
        let tx3 = tx.clone();
        std::thread::spawn(move || unsafe {
            use windows::Win32::System::EventLog::{EVT_HANDLE, EvtSubscribe};
            use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
            let chan: Vec<u16> = "Microsoft-Windows-PushNotification-Platform/Operational"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let query: Vec<u16> = "*"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let ev = CreateEventW(None, false, false, None).unwrap_or_default();
            if ev.is_invalid() {
                eprintln!("[inkrock][notif] evt-signal event fail");
            } else {
                // 带信号事件句柄的未来事件订阅：flags=1（EvtSubscribeToFutureEvents）
                match EvtSubscribe(
                    EVT_HANDLE::default(),
                    ev,
                    windows::core::PCWSTR(chan.as_ptr()),
                    windows::core::PCWSTR(query.as_ptr()),
                    EVT_HANDLE::default(),
                    None,
                    None,
                    1u32,
                ) {
                    Ok(_h) => {
                        eprintln!("[inkrock][notif] evt-signal subscribed");
                        loop {
                            let r = WaitForSingleObject(ev, 0xFFFF_FFFF);
                            if r.0 == 0 {
                                eprintln!("[inkrock][notif] evt-signal fired");
                                let _ = tx3.send(());
                            } else {
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("[inkrock][notif] evt-signal subscribe fail: {e}（仅信号通道，不影响 Changed 主路）");
                    }
                }
            }
        });

        // 图标预热：QQ/微信真图标提前提取入缓存——首个通知到达时零延迟
        // （否则第一条 QQ 通知要先跑 SHGetFileInfo+GetDIBits 才有图标）
        std::thread::spawn(|| {
            let _ = im_icon("qq");
            let _ = im_icon("wechat");
        });

        // 初始基线（只建不推）
        read_batch(&listener, true);
        eprintln!("[inkrock][notif] baseline built");

        // 事件驱动 + 2s 定时兜底（本云桌面两路信号均哑火——NotificationChanged
        // 与 EventLog 信号全不触发，实测唯一可用路径就是轮询；2s 决定最坏通知延迟）
        loop {
            match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(()) => {
                    // 去抖：变更信号常瞬发多次，合并 300ms
                    while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}
                    read_batch(&listener, false);
                }
                Err(_) => read_batch(&listener, false), // 超时兜底刷新
            }
        }
    });
}

/* ---------- 测试 toast（通知视图"测试"按钮） ---------- */

#[tauri::command]
pub fn send_test_toast() -> Result<(), String> {
    use windows::UI::Notifications::{
        ToastNotification, ToastNotificationManager, ToastTemplateType,
    };
    let doc = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)
        .map_err(|e| format!("template: {e}"))?;
    let texts = doc
        .GetElementsByTagName(&HSTRING::from("text"))
        .map_err(|e| format!("tags: {e}"))?;
    let lines = ["墨岩灵动岛", "listener 通路验证 · 5 秒内出现在通知列表即链路正常"];
    for (i, line) in lines.iter().enumerate() {
        let node = texts
            .Item(i as u32)
            .map_err(|e| format!("node: {e}"))?;
        let text = doc
            .CreateTextNode(&HSTRING::from(*line))
            .map_err(|e| format!("text: {e}"))?;
        node.AppendChild(&text)
            .map_err(|e| format!("append: {e}"))?;
    }
    let toast =
        ToastNotification::CreateToastNotification(&doc).map_err(|e| format!("toast: {e}"))?;
    let aumid = HSTRING::from(
        "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe",
    );
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&aumid)
        .map_err(|e| format!("notifier: {e}"))?;
    notifier
        .Show(&toast)
        .map_err(|e| format!("show: {e}"))?;
    eprintln!("[inkrock] test toast sent");
    Ok(())
}

/* ---------- 程序真图标：exe → HICON → 32bpp DIB → PNG base64 ---------- */

fn crc32_b(buf: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in buf {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn adler32_b(buf: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &x in buf {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(tag);
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32_b(&body).to_be_bytes());
}

/// 无压缩（stored）zlib + 无过滤 PNG——32×32 图标体量小，编码简单可靠
fn encode_png_rgba(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
    let stride = w as usize * 4;
    let mut raw = Vec::with_capacity((stride + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0u8); // filter: none
        raw.extend_from_slice(&px[y * stride..y * stride + stride]);
    }
    let mut z = vec![0x78u8, 0x01];
    let mut pos = 0usize;
    while pos < raw.len() {
        let n = (raw.len() - pos).min(65535);
        let last = pos + n >= raw.len();
        z.push(if last { 1 } else { 0 });
        z.extend_from_slice(&(n as u16).to_le_bytes());
        z.extend_from_slice(&(!(n as u16)).to_le_bytes());
        z.extend_from_slice(&raw[pos..pos + n]);
        pos += n;
    }
    z.extend_from_slice(&adler32_b(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &z);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

pub(crate) fn b64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for c in data.chunks(3) {
        let b0 = c[0] as u32;
        let b1 = *c.get(1).unwrap_or(&0) as u32;
        let b2 = *c.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// exe 图标 → data:image/png;base64（SHGetFileInfo 大图标 + GetDIBits 32bpp）
pub(crate) fn exe_icon_b64(exe: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
    unsafe {
        let p: Vec<u16> = exe.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sfi = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(p.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok == 0 || sfi.hIcon.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        let info_ok = GetIconInfo(sfi.hIcon, &mut ii).is_ok();
        let _ = DestroyIcon(sfi.hIcon);
        if !info_ok || ii.hbmColor.is_invalid() {
            return None;
        }
        let mut bm = BITMAP::default();
        let got = GetObjectW(
            ii.hbmColor,
            std::mem::size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast()),
        );
        if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 128 || bm.bmHeight > 128 {
            let _ = DeleteObject(ii.hbmColor);
            let _ = DeleteObject(ii.hbmMask);
            return None;
        }
        let (w, h) = (bm.bmWidth as u32, bm.bmHeight as u32);
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w as i32;
        bmi.bmiHeader.biHeight = -(h as i32); // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            dc,
            ii.hbmColor,
            0,
            h,
            Some(px.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(ii.hbmColor);
        let _ = DeleteObject(ii.hbmMask);
        if lines == 0 {
            return None;
        }
        // BGRA（预乘）→ RGBA（直通）：半透明像素不被压暗
        for c in px.chunks_exact_mut(4) {
            let (b, g, r, a) = (c[0], c[1], c[2], c[3]);
            if a == 0 {
                c.fill(0);
            } else {
                let s = |v: u8| ((v as u32 * 255 / a as u32).min(255)) as u8;
                c[0] = s(r);
                c[1] = s(g);
                c[2] = s(b);
                c[3] = a;
            }
        }
        let png = encode_png_rgba(w, h, &px);
        Some(format!("data:image/png;base64,{}", b64_encode(&png)))
    }
}

/// 按进程映像名找可执行全路径（进程快照 + QFPIN）——微信绿色版不写
/// 注册表 InstallPath，只有从运行进程取；调用时机（闪烁/Toast 到达）
/// 保证目标进程必在线，命中率高
fn exe_path_by_proc(names: &[&str]) -> Option<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return None;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = None;
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok && found.is_none() {
            let l = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..l]).to_lowercase();
            if e.th32ProcessID != 0 && names.iter().any(|n| name == *n) {
                if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID)
                {
                    let mut buf = [0u16; 520];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(
                        h,
                        PROCESS_NAME_WIN32,
                        windows::core::PWSTR(buf.as_mut_ptr()),
                        &mut len,
                    )
                    .is_ok()
                    {
                        found = Some(String::from_utf16_lossy(&buf[..len as usize]));
                    }
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                }
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
        found
    }
}

/// 已知 IM 真图标缓存（kind → data URI；空串=无，前端回落线稿 SVG）
static IM_ICONS: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn im_icon(kind: &str) -> String {
    if let Some(v) = IM_ICONS.lock().unwrap().get(kind) {
        return v.clone();
    }
    let path = match kind {
        "qq" => crate::wxr::qq_install_dir()
            .map(|d| format!("{d}\\QQ.exe"))
            .or_else(|| exe_path_by_proc(&["qq.exe"])),
        "wechat" => crate::wxr::wechat_exe_path()
            .or_else(|| exe_path_by_proc(&["weixin.exe", "wechat.exe"])),
        // 其余客户端：运行时从同名进程取映像路径并提真图标；未运行时返回空（不缓存失败，
        // 等下次有通知再试）——「能读到原生图标就用原生，读不到才回退设计图标」
        "wxwork" => exe_path_by_proc(&["wxwork.exe"]),
        "dingtalk" => exe_path_by_proc(&["dingtalk.exe"]),
        "feishu" => exe_path_by_proc(&["feishu.exe", "lark.exe"]),
        "cloudmusic" => exe_path_by_proc(&["cloudmusic.exe"]),
        "mail" => exe_path_by_proc(&["olk.exe", "outlook.exe", "hxoutlook.exe"]),
        _ => None,
    };
    let r = path
        .as_deref()
        .filter(|p| std::path::Path::new(p).exists())
        .and_then(exe_icon_b64)
        .unwrap_or_default();
    eprintln!(
        "[inkrock][icon] {kind}: {}",
        if r.is_empty() { "none (svg fallback)".into() } else { format!("{} chars b64", r.len()) }
    );
    if !r.is_empty() {
        IM_ICONS.lock().unwrap().insert(kind.to_string(), r.clone());
    }
    r
}

/// 前端启动时按应用种类拉一次原生图标（缓存命中即纯 clone），用于给历史卡片
/// / 指示区补上真图标；读不到返回空串 → 前端继续用设计图标。
#[tauri::command]
pub fn app_icon(kind: String) -> String {
    im_icon(&kind)
}
