// 微信未读 · Shell Hook 事件通道
// ==============================
// 机制（按规格实现）：
// - 核心 = 事件，非轮询：隐藏窗口注册 RegisterShellHookWindow，接收
//   资源管理器广播的 闪烁(HSHELL_FLASH 0x8006) / 窗口激活(4) /
//   粗暴激活(HSHELL_RUDEAPPACTIVATED 0x8004)，消息携带目标窗口句柄
// - 归属判定：句柄 → 进程可执行全路径，与注册表微信安装路径比对
//   （Tencent\WeChat、Tencent\Weixin、weixin:/ 协议处理器），文件名兜底；
//   显式排除 WeChatAppEx(小程序)/WeType(输入法)/wxwork(企微)
// - 账号维度：一进程一账号，指纹 = pid + 进程创建时间（防 pid 复用）
// - 去抖：同账号 5s 内连续闪烁合并；句柄保留供点击回跳
// - 已读判定：闪烁发生时该账号正在前台（正在看）→ 直接已读；
//   激活/粗暴激活到微信窗口 → 已读
// - 稳定性：TaskbarCreated（资源管理器重启）→ 重挂钩；ChangeWindowMessageFilterEx
//   显式放行两条消息（管理员运行时系统默认拦低权限来源消息）
// - 边界：只有"有/无未读"红点语义，无条数
// - 点击三级回退：主窗口前置 → 唤起快捷键（config.wx_hotkey，默认 ctrl+alt+w）
//   → 托盘 UIA 无障碍点击（自动先展开溢出区），每步失败记诊断日志

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetForegroundWindow,
    GetWindowTextW, GetWindowThreadProcessId, GetMessageW, IsIconic, IsWindowVisible,
    RegisterClassW, TranslateMessage, SW_SHOWNORMAL, ChangeWindowMessageFilterEx,
    RegisterWindowMessageW, MSG, MSGFLT_ALLOW, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
};

const HSHELL_WINDOWACTIVATED: u32 = 4;
const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004; // 32772
const HSHELL_FLASH: u32 = 0x8006;             // 32776

static SHELL_MSG: AtomicU32 = AtomicU32::new(0);
static TASKBAR_MSG: AtomicU32 = AtomicU32::new(0);
// shell hook 成功位（spawn 时写入；channel_status 命令读取）
static WX_HOOK_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 微信 shell hook 是否就绪（设置视图「关于·通道状态」）
pub fn hook_ok() -> bool {
    WX_HOOK_OK.load(Ordering::SeqCst)
}
static APP: OnceLock<AppHandle> = OnceLock::new();

#[derive(Clone)]
struct Acc {
    hwnd: usize, // 最后一次闪烁的窗口句柄（点击回跳用）
    last_flash: Instant,
    unread: bool,
    kind: &'static str, // "wx" | "qq"：弹层图标与 pill 来源分流用
}

/// 账号表：指纹 = pid + 进程创建时间（进程重启 ≠ 同一账号）
static ACCOUNTS: LazyLock<Mutex<HashMap<u64, Acc>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Serialize, Clone)]
struct WxUnread {
    any: bool,       // 有任一 IM 账号未读（红点）
    accounts: usize, // 有未读的账号数（进程数，不是消息数）
    wechat: bool,    // 任一微信账号未读
    qq: bool,        // 任一 QQ 账号未读
    qq_icon: String, // QQ exe 真图标（data URI；空串前端回落线稿）——QQ 弹层用
    card: Option<WxCard>, // 未读上升沿携带的无内容卡片（隐私边界：不带正文）
}

/// 微信闪烁上升沿生成的无内容卡片：入前端通知列表 → 自动归入「消息」
/// 分类（QQ 不生成——QQ 走 Toast 通道已有内容卡片，避免重复建卡）
#[derive(Serialize, Clone)]
struct WxCard {
    app: &'static str,
    title: &'static str,
    time: String,
    pid: u32,
    proc: &'static str,
    icon: String, // exe 真图标（data URI；空串时前端回落线稿 SVG）
}

fn emit_state() {
    emit_state_with(None);
}

fn emit_state_with(card: Option<WxCard>) {
    let Some(app) = APP.get() else { return };
    let mut any = false;
    let mut n = 0;
    let mut wechat = false;
    let mut qq = false;
    {
        let accs = ACCOUNTS.lock().unwrap();
        for a in accs.values() {
            if a.unread {
                any = true;
                n += 1;
                if a.kind == "qq" {
                    qq = true;
                } else {
                    wechat = true;
                }
            }
        }
    }
    let qq_icon = crate::notif::im_icon("qq"); // 有缓存，纯 clone；QQ 弹层真图标
    let _ = app.emit("wx://unread", WxUnread { any, accounts: n, wechat, qq, qq_icon, card });
}

/* ---------- 归属判定 ---------- */

/// 进程可执行全路径（小写；失败空串）
fn process_path_of(hwnd: HWND) -> (u32, String) {
    unsafe {
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return (0, String::new());
        }
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (pid, String::new());
        };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let name = if QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
            && len > 0
        {
            String::from_utf16_lossy(&buf[..len as usize]).to_lowercase()
        } else {
            String::new()
        };
        let _ = windows::Win32::Foundation::CloseHandle(h);
        (pid, name)
    }
}

/// 进程创建时间指纹（防 pid 复用把旧账号当新的）
fn process_creation(pid: u32) -> u64 {
    unsafe {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return 0;
        };
        let mut c = FILETIME::default();
        let mut t = FILETIME::default();
        let mut k = FILETIME::default();
        let mut u = FILETIME::default();
        let ok = GetProcessTimes(h, &mut c, &mut t, &mut k, &mut u).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if !ok {
            return 0;
        }
        ((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64
    }
}

/// 注册表里微信的安装路径集合（3.x WeChat / 4.x Weixin / 协议处理器）
pub(crate) fn wechat_install_dirs() -> Vec<String> {
    let mut out = Vec::new();
    let read_reg = |hive: HKEY, sub: Vec<u16>, val: &str| -> Option<String> {
        let mut buf = [0u16; 512];
        let mut blen = buf.len() as u32 * 2;
        let vname = to_utf16(val);
        let ok = unsafe {
            RegGetValueW(
                hive,
                PCWSTR(sub.as_ptr()),
                windows::core::PCWSTR(vname.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut blen),
            )
            .is_ok()
        };
        if !ok {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..blen as usize / 2]);
        Some(s).filter(|s| !s.is_empty())
    };
    let hive_keys: [(HKEY, &str); 6] = [
        (HKEY_CURRENT_USER, "Software\\Tencent\\WeChat"),
        (HKEY_CURRENT_USER, "Software\\Tencent\\Weixin"),
        (HKEY_LOCAL_MACHINE, "Software\\Tencent\\WeChat"),
        (HKEY_LOCAL_MACHINE, "Software\\Tencent\\Weixin"),
        (HKEY_LOCAL_MACHINE, "Software\\WOW6432Node\\Tencent\\WeChat"),
        (HKEY_LOCAL_MACHINE, "Software\\WOW6432Node\\Tencent\\Weixin"),
    ];
    for (hive, sub) in hive_keys {
        if let Some(dir) = read_reg(hive, to_utf16(sub), "InstallPath") {
            out.push(dir.to_lowercase());
        }
    }
    // 协议处理器：weixin:// 与 wechat:// 的 open command（含 exe 全路径）
    for proto in ["weixin", "wechat"] {
        let sub = format!("Software\\Classes\\{}\\shell\\open\\command", proto);
        if let Some(cmd) = read_reg(HKEY_CURRENT_USER, to_utf16(&sub), "") {
            // 去引号取第一段
            let path = cmd.trim_start_matches('"').split('"').next().unwrap_or("");
            if let Some(dir) = path.rsplit_once('\\').map(|(d, _)| d) {
                out.push(dir.to_lowercase());
            }
        }
    }
    out
}

/// 微信主程序全路径（注册表安装目录 + Weixin.exe/WeChat.exe 取存在者）
pub(crate) fn wechat_exe_path() -> Option<String> {
    for d in wechat_install_dirs() {
        for n in ["weixin.exe", "wechat.exe"] {
            let p = format!("{d}\\{n}");
            if std::path::Path::new(&p).exists() {
                return Some(p);
            }
        }
    }
    None
}

fn to_utf16(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 句柄属于微信个人版？（完整路径强匹配 → 文件名兜底；排除小程序/输入法/企微）
fn classify_wechat(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let iname = path.rsplit('\\').next().unwrap_or("");
    // 排除名单先行（同为微信系但不是主程序）
    if matches!(
        iname,
        "wechatappex.exe" | "wetype.exe" | "wxwork.exe" | "wechatstore.exe"
    ) || iname.contains("wetype") || iname.contains("appex")
    {
        return false;
    }
    if iname == "wechat.exe" || iname == "weixin.exe" {
        // 强路径验证：exe 应落在注册表登记的安装目录里
        let exe_dir = path.rsplit_once('\\').map(|(d, _)| d).unwrap_or("");
        if exe_dir.is_empty() {
            return true; // 拿不到目录时文件名兜底
        }
        let dirs = wechat_install_dirs();
        if dirs.is_empty() {
            return true; // 注册表无记录（绿色版等）→ 文件名兜底
        }
        return dirs.iter().any(|d| exe_dir.starts_with(d.as_str()));
    }
    false
}

/// 句柄属于 QQ？（NTQQ 主程序 qq.exe；排除保护进程/小程序/音乐浏览器管家等）
fn classify_qq(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let iname = path.rsplit('\\').next().unwrap_or("");
    // 排除名单先行：文件名相似但不是聊天主程序
    if matches!(
        iname,
        "qqprotect.exe" | "qqexternal.exe" | "qqsclauncher.exe" | "qqmusic.exe"
            | "qqbrowser.exe" | "qqdownload.exe" | "qqpcmgr.exe" | "qqpcrtp.exe"
    ) || iname.contains("qqprotect")
        || iname.contains("qqsclauncher")
    {
        return false;
    }
    if iname == "qq.exe" {
        // 路径双保险：官方新旧 QQ 均装在 \Tencent\ 目录下；拿不到目录时文件名兑底
        if let Some((dir, _)) = path.rsplit_once('\\') {
            if dir.contains("\\tencent\\") {
                return true;
            }
        }
        return true;
    }
    false
}

fn foreground_pid() -> u32 {
    unsafe {
        let fg = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        pid
    }
}

/* ---------- 事件处理 ---------- */

fn handle_shell_event(kind: u32, hwnd: HWND) {
    let (pid, path) = process_path_of(hwnd);
    if pid == 0 {
        return;
    }
    let im = if classify_wechat(&path) {
        "wx"
    } else if classify_qq(&path) {
        "qq"
    } else {
        return; // 非微信/QQ：尽早退出（回调线程不做重活的设计原则）
    };
    let fp = (pid as u64) ^ (process_creation(pid).rotate_left(24));
    match kind {
        HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => {
            // 用户进微信/QQ看了看 → 该 kind 已读。
            // 【2026-12-23】旧实现只按 fp(pid+创建时间)精确匹配：QQNT 是多进程
            // 架构，任务栏闪烁窗口与主窗口/聊天窗口可能不在同一 qq.exe 进程，
            // 激活的 pid 对不上 → unread 永不清零。前端 wxQq/wxWx 一直挂 true，
            // 卡片读完/标记已读后展开仍跳通知视图（老曹反馈）。改为任一同类 IM
            // 窗口被激活即清该 kind 全部账号未读；再次来消息时 flash 能正常重新置位。
            let mut accs = ACCOUNTS.lock().unwrap();
            let mut changed = false;
            for a in accs.values_mut() {
                if a.kind == im && a.unread {
                    a.unread = false;
                    changed = true;
                }
            }
            drop(accs);
            if changed {
                eprintln!("[inkrock][wx] {im} read (activated pid={pid})");
                emit_state();
            }
        }
        HSHELL_FLASH => {
            let reading_now = foreground_pid() == pid; // 闪的是当前正在看的窗口 → 已读
            let now = Instant::now();
            let mut accs = ACCOUNTS.lock().unwrap();
            let entry = accs.entry(fp).or_insert(Acc {
                hwnd: hwnd.0 as usize,
                last_flash: now,
                unread: false,
                kind: im,
            });
            entry.hwnd = hwnd.0 as usize; // 保留最后句柄，点击回跳用
            if reading_now {
                if entry.unread {
                    entry.unread = false;
                    eprintln!("[inkrock][wx] account {pid} read (foreground flash)");
                    drop(accs);
                    emit_state();
                }
                return;
            }
            // 幂等去抖：同一账号已处于未读态时，后续任何闪烁只是重复提醒，
            // 不再重发事件/卡片（旧实现 5s 后重发 card → 前端重复建卡并重复弹胶囊，
            // 是“没新消息也弹通知”的根因之一）。只有从未读→读→再闪烁才是新消息。
            if entry.unread {
                entry.last_flash = now;
                return;
            }
            entry.unread = true;
            entry.last_flash = now;
            // 微信未读上升沿 → 无内容卡片（隐私边界：只报“有新消息”，
            // 不带任何正文；点击卡片经 wx_focus 三级回退跳回微信）
            let card = if im == "wx" {
                Some(WxCard {
                    app: "微信",
                    title: "新消息",
                    time: crate::notif::now_hhmm(),
                    pid,
                    proc: "Weixin.exe",
                    icon: crate::notif::im_icon("wechat"),
                })
            } else {
                None // QQ：Toast 通道已有内容卡片，闪烁不重复建卡
            };
            eprintln!("[inkrock][wx] {im} account {pid} UNREAD (flash hwnd={:x})", hwnd.0 as usize);
            drop(accs);
            emit_state_with(card);
        }
        _ => {}
    }
}

/* ---------- 消息窗口 ---------- */

unsafe extern "system" fn wx_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let shell = SHELL_MSG.load(Ordering::Relaxed);
    let taskbar = TASKBAR_MSG.load(Ordering::Relaxed);
    if msg == shell {
        // lParam = 目标窗口句柄；wParam = shell 事件码
        let kind = wp.0 as u32;
        let target = HWND(lp.0 as *mut _);
        if matches!(kind, HSHELL_FLASH | HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED) {
            let raw = target.0 as usize;
            std::thread::spawn(move || {
                let h = HWND(raw as *mut _);
                handle_shell_event(kind, h);
            });
        }
        return LRESULT(0);
    }
    if msg == taskbar {
        // 资源管理器重启：任务栏重建，钩子失效 → 重新注册
        let _ = windows::Win32::UI::WindowsAndMessaging::DeregisterShellHookWindow(hwnd);
        let _ = windows::Win32::UI::WindowsAndMessaging::RegisterShellHookWindow(hwnd);
        reapply_filters(hwnd);
        eprintln!("[inkrock][wx] taskbar recreated, hook re-registered");
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn reapply_filters(hwnd: HWND) {
    unsafe {
        let shell = SHELL_MSG.load(Ordering::Relaxed);
        let taskbar = TASKBAR_MSG.load(Ordering::Relaxed);
        if shell != 0 {
            let _ = ChangeWindowMessageFilterEx(hwnd, shell, MSGFLT_ALLOW, None);
        }
        if taskbar != 0 {
            let _ = ChangeWindowMessageFilterEx(hwnd, taskbar, MSGFLT_ALLOW, None);
        }
    }
}

pub fn spawn(app: AppHandle) {
    let _ = APP.set(app);
    std::thread::spawn(|| unsafe {
        let hmod = GetModuleHandleW(None).unwrap_or_default();
        let cls = WNDCLASSW {
            lpfnWndProc: Some(wx_wndproc),
            hInstance: hmod.into(),
            lpszClassName: w!("inkrock_wx_wnd"),
            ..Default::default()
        };
        if RegisterClassW(&cls) == 0 {
            eprintln!("[inkrock][wx] RegisterClass failed");
            return;
        }
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("inkrock_wx_wnd"),
            w!("inkrock_wx"),
            WINDOW_STYLE(0), // 不可见纯接收窗口
            0,
            0,
            0,
            0,
            None,
            None,
            windows::Win32::Foundation::HINSTANCE(hmod.0),
            None,
        ) else {
            eprintln!("[inkrock][wx] CreateWindow failed");
            return;
        };
        SHELL_MSG.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::SeqCst);
        TASKBAR_MSG.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::SeqCst);
        // 注册 shell 钩子 + 消息过滤（管理员运行时系统默认拦截 explorer 来源消息）
        reapply_filters(hwnd);
        if windows::Win32::UI::WindowsAndMessaging::RegisterShellHookWindow(hwnd).as_bool() {
            eprintln!(
                "[inkrock][wx] shell hook installed (msg={}, taskbar={})",
                SHELL_MSG.load(Ordering::Relaxed),
                TASKBAR_MSG.load(Ordering::Relaxed)
            );
            // 通道状态静态位：设置视图「关于」远端查询用
            WX_HOOK_OK.store(true, Ordering::SeqCst);
        } else {
            eprintln!("[inkrock][wx] RegisterShellHookWindow FAILED");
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

/* ---------- 点击三级回退（微信 / QQ 通用） ---------- */

#[tauri::command]
pub fn wx_focus(pid: u32, hwnd: f64) -> Result<bool, String> {
    eprintln!("[inkrock][wx] focus account pid={pid} hwnd={hwnd:.0}");
    // 第 1 级：找该进程可见主窗口并前置（最直接）
    if crate::win::focus_app(pid) {
        eprintln!("[inkrock][wx] focus L1 ok (main window)");
        return Ok(true);
    }
    eprintln!("[inkrock][wx] focus L1 fail → L2 hotkey");
    // 第 2 级：配置的唤起快捷键（默认 ctrl+alt+w，微信官方默认）
    let keys = crate::config::parse_hotkey(&crate::config::load().wx_hotkey);
    if !keys.is_empty() && pid != 0 {
        std::thread::spawn(move || {
            use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS};
            unsafe {
                for k in &keys {
                    keybd_event(*k as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
                    std::thread::sleep(Duration::from_millis(60));
                }
                for k in keys.iter().rev() {
                    keybd_event(*k as u8, 0, KEYBD_EVENT_FLAGS(2), 0); // KEYEVENTF_KEYUP
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
            std::thread::sleep(Duration::from_millis(700));
            // 快捷键唤起后确认前台已是微信（否则继续 L3）
            if foreground_pid() == pid {
                eprintln!("[inkrock][wx] focus L2 ok (hotkey)");
                return;
            }
            eprintln!("[inkrock][wx] focus L2 no foreground switch → L3 tray");
            if !tray_click_im("wx") {
                eprintln!("[inkrock][wx] focus L3 fail (tray invoke)");
            }
        });
        return Ok(true);
    }
    // 第 3 级：托盘 UIA 无障碍点击
    if tray_click_im("wx") {
        eprintln!("[inkrock][wx] focus L3 ok (tray)");
        return Ok(true);
    }
    Err("三级回退全部失败".into())
}

/// 注册表读 NTQQ 安装目录（HKLM\...\Tencent\QQNT → Install，NTQQ 9.9+
/// 标准写法；失败返回 None）
pub(crate) fn qq_install_dir() -> Option<String> {
    for (hive, sub) in [
        (HKEY_LOCAL_MACHINE, "Software\\WOW6432Node\\Tencent\\QQNT"),
        (HKEY_LOCAL_MACHINE, "Software\\Tencent\\QQNT"),
        (HKEY_CURRENT_USER, "Software\\Tencent\\QQNT"),
    ] {
        let mut buf = [0u16; 512];
        let mut blen = buf.len() as u32 * 2;
        let sub16 = to_utf16(sub);
        let val16 = to_utf16("Install");
        let ok = unsafe {
            RegGetValueW(
                hive,
                PCWSTR(sub16.as_ptr()),
                PCWSTR(val16.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut blen),
            )
            .is_ok()
        };
        if ok {
            let dir = String::from_utf16_lossy(&buf[..blen as usize / 2]);
            // RegGetValueW 返回长度含尾部 null：一并清 null/空白/尾随反斜杠
            // （否则拼出 "D:\Tencent\QQNT\0\QQ.exe" 永远 exists=false）
            let dir = dir
                .trim_end_matches('\u{0}')
                .trim_end()
                .trim_end_matches('\\')
                .to_string();
            if !dir.is_empty() {
                return Some(dir);
            }
        }
    }
    None
}

/// 进程快照里全部 QQ.exe 的 pid（NTQQ 多进程架构，窗口可能在任一进程）
fn qq_pids() -> Vec<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return vec![];
        };
        let mut out = Vec::new();
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            if String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase() == "qq.exe" {
                out.push(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
        out
    }
}

/// QQ 专属窗口唤起：按 pid 直取窗口（最小化主面板 158×26 伪尺寸直接
/// 认领，不经通用宽度过滤）；隐藏窗口不接管——那是「收进托盘」语义，
/// 交给 L3 托盘 UIA / L4 启动兑底
fn qq_window_activate() -> bool {
    struct QQWinScan {
        pids: Vec<u32>,
        wins: Vec<(isize, i32)>, // (hwnd, score)
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut QQWinScan);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !ctx.pids.contains(&pid) {
            return BOOL(1);
        }
        let vis = IsWindowVisible(hwnd).as_bool();
        let iconic = IsIconic(hwnd).as_bool();
        if !vis && !iconic {
            return BOOL(1);
        }
        let mut buf = [0u16; 64];
        let n = GetWindowTextW(hwnd, &mut buf) as usize;
        let title_qq = String::from_utf16_lossy(&buf[..n]) == "QQ";
        // 评分：最小化带 QQ 标题（收到任务栏的主面板）最优先
        let mut s = 0;
        if vis {
            s += 1;
        }
        if iconic {
            s += 4;
        }
        if title_qq {
            s += 3;
        }
        ctx.wins.push((hwnd.0 as isize, s));
        BOOL(1)
    }
    let pids = qq_pids();
    if pids.is_empty() {
        return false;
    }
    let mut ctx = QQWinScan { pids, wins: Vec::new() };
    unsafe {
        let lparam = LPARAM(&mut ctx as *mut QQWinScan as isize);
        let _ = EnumWindows(Some(cb), lparam);
    }
    let Some(&(hwnd, s)) = ctx.wins.iter().max_by_key(|w| w.1) else {
        return false;
    };
    eprintln!(
        "[inkrock][wx] qq window pick hwnd={hwnd:16X} score={s} ({} candidates)",
        ctx.wins.len()
    );
    crate::win::activate_window(HWND(hwnd as *mut _))
}

/// QQ 唤起（多级回退）：L1 pid 窗口 → L2b 快照 pid 直取（最小化主
/// 面板）→ L2 通用按名 → L3 托盘 UIA（"QQ:" 前缀图标）→ L4 注册表
/// 安装目录启动（QQ 单实例机制唤起已有实例的主面板）
#[tauri::command]
pub fn qq_focus(pid: u32) -> Result<bool, String> {
    eprintln!("[inkrock][wx] qq focus pid={pid}");
    // L1：通知携带的 pid（QQ.exe 发 Toast 的进程）找可见主窗口
    if pid != 0 && crate::win::focus_app(pid) {
        eprintln!("[inkrock][wx] qq focus L1 ok (pid window)");
        return Ok(true);
    }
    // L2b：QQ 专属——快照拿全部 QQ.exe pid，按 pid 直取窗口还原；
    // 最小化主面板（伪尺寸 158×26）直接认领，不经宽度过滤
    if qq_window_activate() {
        eprintln!("[inkrock][wx] qq focus L2b ok (pid window)");
        return Ok(true);
    }
    // L2：按进程名找主窗口（Toast 可能由别的 QQ 子进程发出）
    if crate::win::focus_by_name("QQ.exe".into()) {
        eprintln!("[inkrock][wx] qq focus L2 ok (by name)");
        return Ok(true);
    }
    // L3：托盘 UIA 点击（面板收在托盘时的标准路径）
    if tray_click_im("qq") {
        eprintln!("[inkrock][wx] qq focus L3 ok (tray)");
        return Ok(true);
    }
    // L4：注册表 NTQQ 安装目录直接启动 QQ.exe——QQ 单实例机制会把
    // 已有实例的主面板唤起前置（面板隐藏/托盘名不匹配时的终极兑底）
    if let Some(dir) = qq_install_dir() {
        let exe = format!("{dir}\\QQ.exe");
        if std::path::Path::new(&exe).exists() {
            let exe16 = to_utf16(&exe);
            let hinst = unsafe {
                windows::Win32::UI::Shell::ShellExecuteW(
                    None,
                    windows::core::w!("open"),
                    PCWSTR(exe16.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            if hinst.0 as isize > 32 {
                eprintln!("[inkrock][wx] qq focus L4 ok (launch {exe})");
                return Ok(true);
            }
            eprintln!("[inkrock][wx] qq focus L4 ShellExecute fail");
        } else {
            eprintln!("[inkrock][wx] qq focus L4 exe not found: {exe}");
        }
    }
    eprintln!("[inkrock][wx] qq focus ALL FAIL");
    Err("QQ 唤起失败".into())
}

/// 托盘 UIA 点击 IM 图标（必要时先展开溢出区）；kind："wx"=微信，"qq"=QQ。
/// QQ 匹配用精确名（l=="qq"/含"腾讯qq"），避免误中 QQ 音乐/浏览器等同前缀图标
fn tray_click_im(kind: &str) -> bool {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
        let uia: windows::Win32::UI::Accessibility::IUIAutomation =
            match windows::Win32::System::Com::CoCreateInstance(
                &windows::Win32::UI::Accessibility::CUIAutomation,
                None,
                windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
            ) {
                Ok(u) => u,
                Err(_) => return false,
            };
        use windows::Win32::UI::Accessibility::{
            IUIAutomationInvokePattern, TreeScope_Descendants, UIA_InvokePatternId,
        };
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

        let is_im_name = |n: &str| {
            // NTQQ 托盘图标名带前导空格（“ QQ: 615723533”）——先 trim 再匹配
            let l = n.trim().to_lowercase();
            if kind == "qq" {
                // NTQQ 托盘图标名形如 "QQ: 615723533\n声音: 开启消息提醒框..."
                l == "qq" || l.starts_with("qq:") || l.contains("腾讯qq")
            } else {
                l.contains("微信") || l.contains("weixin") || l.contains("wechat")
            }
        };

        let try_invoke_in = |hwnd: HWND| -> bool {
            let Ok(el) = uia.ElementFromHandle(hwnd) else { return false };
            let Ok(cond) = uia.CreateTrueCondition() else { return false };
            let Ok(arr) = el.FindAll(TreeScope_Descendants, &cond) else { return false };
            for i in 0..arr.Length().unwrap_or(0) {
                if let Ok(e) = arr.GetElement(i) {
                    if let Ok(name) = e.CurrentName() {
                        let name = name.to_string();
                        if is_im_name(&name) {
                            if let Ok(p) =
                                e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                            {
                                if p.Invoke().is_ok() {
                                    eprintln!("[inkrock][wx] tray invoke: {name:?}");
                                    return true;
                                }
                            }
                        }
                    }
                }
            }
            false
        };

        // 常驻区：Shell_TrayWnd（勾选“始终显示”的图标在这里）
        let tray = FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or_default();
        if !tray.0.is_null() {
            if try_invoke_in(tray) {
                return true;
            }
        }
        // 溢出区：NotifyIconOverflowWindow（Win10）/ TopLevelWindowForOverflowXamlIsland（Win11）
        let overflow = FindWindowW(w!("NotifyIconOverflowWindow"), None).unwrap_or_default();
        if !overflow.0.is_null() {
            if try_invoke_in(overflow) {
                return true;
            }
        }
        // 隐藏图标未展开：先点“显示隐藏的图标”按钮，再重试溢出区
        let t2 = FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or_default();
        if let Ok(el) = uia.ElementFromHandle(t2) {
            let Ok(cond) = uia.CreateTrueCondition() else { return false };
            let Ok(arr) = el.FindAll(TreeScope_Descendants, &cond) else { return false };
            for i in 0..arr.Length().unwrap_or(0) {
                if let Ok(e) = arr.GetElement(i) {
                    if let Ok(name) = e.CurrentName() {
                        let name = name.to_string();
                        if name.contains("显示隐藏") || name.to_lowercase().contains("hidden icons") {
                            if let Ok(p) = e
                                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                            {
                                let _ = p.Invoke();
                                std::thread::sleep(Duration::from_millis(450));
                            }
                            break;
                        }
                    }
                }
            }
        }
        let overflow2 = FindWindowW(w!("NotifyIconOverflowWindow"), None).unwrap_or_default();
        if !overflow2.0.is_null() {
            if try_invoke_in(overflow2) {
                return true;
            }
        }
        // 诊断：全链失败时 dump 托盘/溢出区元素名——托盘名不匹配类
        // 问题（如 QQ 图标实际叫法不同）靠这份清单直接定位
        eprintln!("[inkrock][wx] tray [{kind}] all fail — dump tray element names:");
        let dump = |hwnd: HWND, tag: &str| {
            let Ok(el) = uia.ElementFromHandle(hwnd) else { return };
            let Ok(cond) = uia.CreateTrueCondition() else { return };
            let Ok(arr) = el.FindAll(TreeScope_Descendants, &cond) else { return };
            for i in 0..arr.Length().unwrap_or(0) {
                if let Ok(e) = arr.GetElement(i) {
                    if let Ok(name) = e.CurrentName() {
                        let name = name.to_string();
                        if !name.is_empty() {
                            eprintln!("  [{tag}] {name}");
                        }
                    }
                }
            }
        };
        if !tray.0.is_null() {
            dump(tray, "tray");
        }
        if !overflow2.0.is_null() {
            dump(overflow2, "overflow");
        }
        false
    }
}
