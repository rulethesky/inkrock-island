// 麦克风 / 摄像头占用监测
//
// 数据源有两条：
//
// 1) 摄像头（主通路，实时）：扫描系统句柄表，找任何进程持有的 KS 设备句柄
//    `\Device\KSENUM#...`。实测 Win11 26300 上 ConsentStore 的 LastUsedTime* 已不再
//    实时更新（ffmpeg 直连采集、Chrome getUserMedia、系统相机 App 全程零写入），
//    所以旧的注册表轮询在这台机器上永远报 false。但无论 DirectShow(ffmpeg) /
//    Chromium(Chrome) / 系统相机(WindowsCamera)，采集期间宿主进程都持有
//    `\Device\KSENUM#00000001` 之类的内核流设备句柄；音频采集/播放不会产生这类句柄。
//    做法：NtQuerySystemInformation(SystemExtendedHandleInformation) 枚举全系统句柄 →
//    只看 File 类型 → DuplicateHandle + GetFileType==FILE_TYPE_UNKNOWN（跳过管道/磁盘，
//    避免跨进程查询同步管道名时阻塞）→ NtQueryObject(ObjectNameInformation) 看名字。
//    每 0.6s 扫一遍，单次约十几毫秒。
//
// 2) 麦克风（注册表兜底）：Windows 10 1903+ 给每个应用记录设备使用起止时间，位于注册表：
//   HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone
//   HKCU\...\ConsentStore\webcam
// 子键 = 打包应用 ID（如 Microsoft.WindowsCamera_8wekyb3d8bbwe）或 NonPackaged
// （其下再按 exe 路径编码分键，如 C:#Program Files#...#WeChat.exe）。
// 每个键下 LastUsedTimeStart / LastUsedTimeStop（QWORD FILETIME）：
//   Stop == 0 且 Start != 0 → 正在使用
// 摄像头 = 句柄检测 OR 注册表（旧系统注册表有效时双保险）；麦克风仅注册表。
// 状态变化才 emit "media://status" { mic, cam, mic_app, cam_app }。

use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, DuplicateHandle, ERROR_SUCCESS, HANDLE, DUPLICATE_SAME_ACCESS,
};
use windows::Win32::Media::Audio::{
    eCapture, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_UNKNOWN};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_DUP_HANDLE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

const CONSENT_ROOT: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore";

#[derive(Serialize, Clone, PartialEq, Default)]
pub struct MediaUse {
    pub mic: bool,
    pub cam: bool,
    pub mic_app: String,
    pub cam_app: String,
    pub mic_icon: String,
    pub cam_icon: String,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 读 QWORD 值（缺失/类型不符返回 0）
unsafe fn value_u64(h: HKEY, name: &str) -> u64 {
    let wn = wide(name);
    let mut ty = REG_VALUE_TYPE(0);
    let mut data: u64 = 0;
    let mut cb: u32 = 8;
    let r = RegQueryValueExW(
        h,
        PCWSTR(wn.as_ptr()),
        None,
        Some(&mut ty),
        Some(&mut data as *mut u64 as *mut u8),
        Some(&mut cb),
    );
    if r == ERROR_SUCCESS && ty.0 == 11 && cb == 8 {
        data
    } else {
        0
    }
}

unsafe fn in_use(h: HKEY) -> bool {
    value_u64(h, "LastUsedTimeStop") == 0 && value_u64(h, "LastUsedTimeStart") != 0
}

/// 子键名 → 可读应用名：NonPackaged 的编码路径取末段 exe 名；打包应用 ID 取首段
fn pretty(sub: &str) -> String {
    if sub.contains('#') {
        let leaf = sub.rsplit('#').next().unwrap_or(sub);
        let leaf = leaf
            .strip_suffix(".exe")
            .or_else(|| leaf.strip_suffix(".EXE"))
            .unwrap_or(leaf);
        return leaf.to_string();
    }
    sub.split('_').next().unwrap_or(sub).to_string()
}

/// 返回 (占用中, 应用名, exe 全路径可还原时给出)
unsafe fn scan_cap(cap: &str) -> (bool, String, String) {
    let mut root = HKEY::default();
    let path = format!("{CONSENT_ROOT}\\{cap}");
    let wp = wide(&path);
    if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(wp.as_ptr()), 0, KEY_READ, &mut root) != ERROR_SUCCESS
    {
        return (false, String::new(), String::new());
    }
    let mut used = false;
    let mut app = String::new();
    let mut exe = String::new();
    let mut idx = 0u32;
    loop {
        let mut nb = [0u16; 512];
        let mut nl = nb.len() as u32;
        let r = RegEnumKeyExW(
            root,
            idx,
            PWSTR(nb.as_mut_ptr()),
            &mut nl,
            None,
            PWSTR::null(),
            None,
            None,
        );
        if r != ERROR_SUCCESS {
            break;
        }
        idx += 1;
        let sub = String::from_utf16_lossy(&nb[..nl as usize]);
        let ws = wide(&sub);
        let mut h = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(ws.as_ptr()), 0, KEY_READ, &mut h) == ERROR_SUCCESS {
            if sub.eq_ignore_ascii_case("NonPackaged") {
                // 桌面程序（exe）挂在 NonPackaged 下，再枚举一层
                let mut j = 0u32;
                loop {
                    let mut nb2 = [0u16; 1024];
                    let mut l2 = nb2.len() as u32;
                    let r2 = RegEnumKeyExW(
                        h,
                        j,
                        PWSTR(nb2.as_mut_ptr()),
                        &mut l2,
                        None,
                        PWSTR::null(),
                        None,
                        None,
                    );
                    if r2 != ERROR_SUCCESS {
                        break;
                    }
                    j += 1;
                    let sub2 = String::from_utf16_lossy(&nb2[..l2 as usize]);
                    let ws2 = wide(&sub2);
                    let mut h2 = HKEY::default();
                    if RegOpenKeyExW(h, PCWSTR(ws2.as_ptr()), 0, KEY_READ, &mut h2)
                        == ERROR_SUCCESS
                    {
                        if !used && in_use(h2) {
                            used = true;
                            app = pretty(&sub2);
                            // NonPackaged 子键名是编码后的 exe 路径（C:#Program Files#...#xx.exe）
                            exe = sub2.replace('#', "\\");
                        }
                        let _ = RegCloseKey(h2);
                    }
                }
            } else if !used && in_use(h) {
                used = true;
                app = pretty(&sub);
            }
            let _ = RegCloseKey(h);
        }
    }
    let _ = RegCloseKey(root);
    (used, app, exe)
}

// ============ 摄像头：KS 设备句柄检测（实时） ============

const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
const SYSTEM_EXTENDED_HANDLE_INFORMATION: u32 = 64;
const OBJECT_NAME_INFORMATION: u32 = 1;

type FnNtQuerySystemInformation =
    unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
type FnNtQueryObject = unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;

fn ntdll_fns() -> Option<(FnNtQuerySystemInformation, FnNtQueryObject)> {
    unsafe {
        let h = GetModuleHandleW(windows::core::w!("ntdll.dll")).ok()?;
        let a = GetProcAddress(
            h,
            windows::core::PCSTR(b"NtQuerySystemInformation\0".as_ptr()),
        )?;
        let b = GetProcAddress(h, windows::core::PCSTR(b"NtQueryObject\0".as_ptr()))?;
        Some((std::mem::transmute(a), std::mem::transmute(b)))
    }
}

/// SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX（x64 = 40 字节）
#[repr(C)]
#[derive(Clone, Copy)]
struct HandleEntry {
    _object: u64,
    pid: u64,
    handle: u64,
    _granted_access: u32,
    _creator_backtrace: u16,
    object_type: u16,
    _handle_attributes: u32,
    _reserved: u32,
}

// ============ 麦克风：WASAPI 音频会话实时检测 ============

/// 正在录音的进程 pid：枚举所有「捕获端点（麦克风）」上的 WASAPI 音频会话，
/// 状态为 Active 的即当前正在采集音频。比注册表 ConsentStore 实时（后者在
/// Win11 26300 上 LastUsedTime* 冻结不更新），且直接带 pid → 可拿程序名与图标。
unsafe fn mic_session_pid() -> Option<u32> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let enumr: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let coll = enumr.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE).ok()?;
    let n = coll.GetCount().ok()?;
    for i in 0..n {
        let Ok(dev) = coll.Item(i) else { continue };
        let Ok(sm) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            continue;
        };
        let Ok(en) = sm.GetSessionEnumerator() else { continue };
        let Ok(cnt) = en.GetCount() else { continue };
        for j in 0..cnt {
            let Ok(ctl) = en.GetSession(j) else { continue };
            let Ok(st) = ctl.GetState() else { continue };
            if st != AudioSessionStateActive {
                continue;
            }
            let Ok(c2) = windows::core::Interface::cast::<IAudioSessionControl2>(&ctl) else {
                continue;
            };
            if let Ok(pid) = c2.GetProcessId() {
                if pid != 0 && pid != std::process::id() {
                    return Some(pid);
                }
            }
        }
    }
    None
}

/// 取持有 `\Device\KSENUM#...` 句柄的进程：(进程名去 .exe, exe 全路径)；没有则 None。
/// 仅 64 位进程有效（本项目只编 x86_64-pc-windows-msvc）。
fn camera_holder() -> Option<(String, String)> {
    #[cfg(not(target_pointer_width = "64"))]
    {
        return None;
    }

    let (ntqsi, ntqo) = ntdll_fns()?;
    // 必须先开自己的文件句柄、再拉句柄表快照。
    // NtQuerySystemInformation 返回的是调用那一刻的快照，快照之后才打开的句柄不在表里，
    // 拿它去表里查 ObjectTypeIndex 会永远落空（v189 就是因此 file_oti=None、检测恒失效）。
    let my_file = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::File::open(p).ok())?;
    let my_fh = my_file.as_raw_handle() as usize as u64;
    unsafe {
        // ---- 1) 拉全系统句柄表 ----
        let mut buf: Vec<u8> = vec![0u8; 1 << 24];
        let mut ret: u32 = 0;
        loop {
            let st = ntqsi(
                SYSTEM_EXTENDED_HANDLE_INFORMATION,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut ret,
            );
            if st == STATUS_INFO_LENGTH_MISMATCH {
                let need = (ret as usize).saturating_add(1 << 16).max(buf.len() * 2);
                buf.resize(need, 0);
                continue;
            }
            if st < 0 {
                return None;
            }
            break;
        }
        let raw = buf.as_ptr();
        let count = std::ptr::read_unaligned(raw as *const usize);
        let entries = raw.add(std::mem::size_of::<usize>() * 2) as *const HandleEntry;
        if count == 0 || count > 4_000_000 {
            return None;
        }

        // ---- 2) 在快照里定位自己那个文件句柄，动态取 File 对象的 ObjectTypeIndex ----
        let my_pid = GetCurrentProcessId() as u64;
        let mut file_oti = 0u16;
        for i in 0..count {
            let e = std::ptr::read_unaligned(entries.add(i));
            if e.pid == my_pid && e.handle == my_fh {
                file_oti = e.object_type;
                break;
            }
        }
        if file_oti == 0 {
            return None;
        }

        // ---- 3) 只查 File 类型句柄：dup → GetFileType==UNKNOWN → NtQueryObject 取名 ----
        let me = GetCurrentProcess();
        let mut procs: HashMap<u64, Option<HANDLE>> = HashMap::new();
        let mut holder: Option<(String, String)> = None;
        for i in 0..count {
            let e = std::ptr::read_unaligned(entries.add(i));
            if e.object_type != file_oti || e.pid == 0 || e.pid == my_pid {
                continue;
            }
            let hp = *procs.entry(e.pid).or_insert_with(|| {
                OpenProcess(PROCESS_DUP_HANDLE, false, e.pid as u32)
                    .ok()
                    .filter(|h| !h.is_invalid())
            });
            let Some(hp) = hp else { continue };
            let mut dh = HANDLE::default();
            if DuplicateHandle(
                hp,
                HANDLE(e.handle as usize as *mut c_void),
                me,
                &mut dh,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
            .is_err()
            {
                continue;
            }
            // 管道/磁盘/控制台一律不查名（跨进程查同步管道名会阻塞挂死）
            if GetFileType(dh) != FILE_TYPE_UNKNOWN {
                let _ = CloseHandle(dh);
                continue;
            }
            let mut nb = [0u8; 1024];
            let mut nlen: u32 = 0;
            let st = ntqo(
                dh,
                OBJECT_NAME_INFORMATION,
                nb.as_mut_ptr() as *mut c_void,
                nb.len() as u32,
                &mut nlen,
            );
            let _ = CloseHandle(dh);
            if st != 0 && st != STATUS_BUFFER_OVERFLOW {
                continue;
            }
            // UNICODE_STRING{ Length u16, MaximumLength u16, pad4, Buffer u64 } + 内联字符串 @16
            let name_len = u16::from_le_bytes([nb[0], nb[1]]) as usize;
            if name_len < 2 || 16 + name_len > nb.len() {
                continue;
            }
            let units: Vec<u16> = nb[16..16 + name_len]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let name = String::from_utf16_lossy(&units);
            if name.starts_with("\\Device\\KSENUM#") {
                holder = Some(proc_info(e.pid as u32));
                break;
            }
        }
        for (_, hp) in procs {
            if let Some(h) = hp {
                let _ = CloseHandle(h);
            }
        }
        holder
    }
}

/// pid → (进程可执行文件名去 .exe, exe 全路径)；失败回退 pid 数字 + 空路径
fn proc_info(pid: u32) -> (String, String) {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (pid.to_string(), String::new());
        };
        let mut buf = [0u16; 520];
        let mut n = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        if !ok || n == 0 {
            return (pid.to_string(), String::new());
        }
        let full = String::from_utf16_lossy(&buf[..n as usize]);
        let leaf = full.rsplit(['\\', '/']).next().unwrap_or(&full);
        let leaf = leaf
            .strip_suffix(".exe")
            .or_else(|| leaf.strip_suffix(".EXE"))
            .unwrap_or(leaf);
        (leaf.to_string(), full)
    }
}

// ============ 占用程序图标（exe → data:image/png;base64，按路径缓存） ============

static ICON_CACHE: std::sync::LazyLock<Mutex<HashMap<String, String>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn icon_for(exe: &str) -> String {
    if exe.is_empty() {
        return String::new();
    }
    if let Some(v) = ICON_CACHE.lock().unwrap().get(exe) {
        return v.clone();
    }
    let v = crate::notif::exe_icon_b64(exe).unwrap_or_default();
    ICON_CACHE.lock().unwrap().insert(exe.to_string(), v.clone());
    v
}

pub fn current_status() -> MediaUse {
    // 麦克风：WASAPI 捕获会话（实时、带 pid）优先；注册表仅作旧系统兜底
    let mic_pid = unsafe { mic_session_pid() };
    let (mic, mic_app, mic_exe) = match mic_pid {
        Some(pid) => {
            let (app, exe) = proc_info(pid);
            (true, app, exe)
        }
        None => unsafe { scan_cap("microphone") },
    };
    let (reg_cam, reg_cam_app, reg_cam_exe) = unsafe { scan_cap("webcam") };
    let ks_cam = camera_holder();
    let cam = reg_cam || ks_cam.is_some();
    let (cam_app, cam_exe) = match ks_cam {
        Some((app, exe)) => (app, exe),
        None if reg_cam => (reg_cam_app, reg_cam_exe),
        _ => (String::new(), String::new()),
    };
    let mic_icon = if mic { icon_for(&mic_exe) } else { String::new() };
    let cam_icon = if cam { icon_for(&cam_exe) } else { String::new() };
    MediaUse { mic, cam, mic_app, cam_app, mic_icon, cam_icon }
}

/// 前端启动时拉一次当前状态（事件只在「变化」时推送，避免首帧错过）
#[tauri::command]
pub fn media_status() -> MediaUse {
    current_status()
}

static LAST: Mutex<Option<MediaUse>> = Mutex::new(None);

/// 诊断日志：状态变化写 %TEMP%\inkrock_media.log（GUI 子系统里 eprintln 看不到）
fn log_line(s: String) {
    use std::io::Write;
    let p = std::env::temp_dir().join("inkrock_media.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{ts}] {s}");
    }
}

pub fn spawn(app: AppHandle) {
    let _ = std::fs::write(std::env::temp_dir().join("inkrock_media.log"), "");
    std::thread::spawn(move || loop {
        let t0 = std::time::Instant::now();
        let st = current_status();
        let cost = t0.elapsed().as_millis() as u64;
        let changed = {
            let mut g = LAST.lock().unwrap();
            if g.as_ref() == Some(&st) {
                false
            } else {
                *g = Some(st.clone());
                true
            }
        };
        if changed {
            let line = format!(
                "[inkrock][media] mic={}({}) cam={}({}) icon={}/{} scan={}ms",
                st.mic,
                st.mic_app,
                st.cam,
                st.cam_app,
                if st.mic_icon.is_empty() { 0 } else { st.mic_icon.len() },
                if st.cam_icon.is_empty() { 0 } else { st.cam_icon.len() },
                cost
            );
            eprintln!("{line}");
            log_line(line);
            let _ = app.emit("media://status", &st);
        }
        // 目标是 260ms 一轮：扫描耗时从间隔里扣，扫描本身够快时约 3~4 次/秒，
        // 保住「开摄像头就亮、一停就灭」的实时感；下限 70ms 防忙等。
        std::thread::sleep(std::time::Duration::from_millis(260u64.saturating_sub(cost).max(70)));
    });
}
