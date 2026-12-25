// 系统监控数据源：CPU 占用 / 内存 / 进程列表 / 结束进程
//
// - CPU%：GetSystemTimes 两次采样差值（idle/kernel/user），全局无锁静态缓存。
// - 内存：GlobalMemoryStatusEx（百分比 + 已用/总量 GB）。
// - 进程：ToolHelp32 快照 + OpenProcess 读 WorkingSet 与 CPU 时间差，
//   按内存排序取 Top 10。进程 CPU% 归一到全部逻辑核（任务管理器口径）。
// - 结束进程：TerminateProcess；系统关键进程白名单拦截，防止误杀致瘫。

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use serde::Serialize;
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{
    GetNativeSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

#[derive(Serialize, Clone)]
pub struct HostInfo {
    pub name: String,    // 计算机名
    pub os: String,      // "Windows 11 专业版 23H2"
    pub cpu_name: String, // 处理器型号
    pub cores: u32,      // 逻辑核心
    pub uptime_hm: String, // "3 时 12 分"
}

/// 读注册表 REG_SZ（UTF-16）
fn reg_sz(root: windows::Win32::System::Registry::HKEY, path: &str, val: &str) -> String {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, KEY_READ, REG_VALUE_TYPE,
    };
    use windows::core::{PCWSTR, HSTRING};
    unsafe {
        let sub = HSTRING::from(path);
        let mut h = windows::Win32::System::Registry::HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut h).is_err() {
            return String::new();
        }
        let name = HSTRING::from(val);
        let mut buf = [0u16; 256];
        let mut blen = (buf.len() * 2) as u32;
        let mut ty = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            h,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut blen),
        )
        .is_ok();
        let _ = RegCloseKey(h);
        if !ok {
            return String::new();
        }
        let len = (blen / 2) as usize;
        let s = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
        s.trim_end_matches('\0').trim().to_string()
    }
}

/// 电脑与系统简要信息（监控视图左栏）
#[tauri::command]
pub fn sys_host_info() -> HostInfo {
    // 计算机名
    let name = {
        let mut buf = [0u16; 64];
        let mut len = buf.len() as u32;
        unsafe {
            let ok = windows::Win32::System::WindowsProgramming::GetComputerNameW(
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            if ok {
                String::from_utf16_lossy(&buf[..len as usize])
            } else {
                String::from("—")
            }
        }
    };
    // OS 版本：注册表 ProductName + DisplayVersion（比 RtlGetVersion 更有可读性）
    let os = {
        use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        const CV: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let product = reg_sz(HKEY_LOCAL_MACHINE, CV, "ProductName");
        let display = reg_sz(HKEY_LOCAL_MACHINE, CV, "DisplayVersion");
        match (product.is_empty(), display.is_empty()) {
            (false, false) => format!("{} {}", product, display),
            (false, true) => product,
            _ => String::from("Windows"),
        }
    };
    // CPU 型号
    let cpu_name = {
        use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        reg_sz(
            HKEY_LOCAL_MACHINE,
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        )
    };
    // 开机时长
    let uptime_hm = {
        let ms = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let total_min = ms / 60_000;
        format!("{} 时 {} 分", total_min / 60, total_min % 60)
    };
    HostInfo {
        name,
        os,
        cpu_name,
        cores: core_count(),
        uptime_hm,
    }
}

#[derive(Serialize, Clone)]
pub struct SysStat {
    pub cpu: f64,        // 总占用 %
    pub mem_percent: f64,
    pub mem_used_gb: f64,
    pub mem_total_gb: f64,
}

#[derive(Serialize, Clone)]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
    pub mem_mb: f64,
    pub cpu: f64,        // 归一全部核的 %
    pub mem_percent: f64, // 占总物理内存 %
}

/// 全局 CPU 采样点：(idle, kernel, user) 100ns tick + 时刻
static CPU_LAST: Mutex<Option<((i64, i64, i64), Instant)>> = Mutex::new(None);
/// 每进程 CPU 采样点：pid -> (kernel+user 100ns, 时刻)
static PROC_CPU: LazyLock<Mutex<HashMap<u32, (i64, Instant)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn ft(v: FILETIME) -> i64 {
    ((v.dwHighDateTime as i64) << 32) | v.dwLowDateTime as i64
}

fn core_count() -> u32 {
    unsafe {
        let mut si = SYSTEM_INFO::default();
        GetNativeSystemInfo(&mut si);
        si.dwNumberOfProcessors.max(1)
    }
}

/// CPU 总占用（两次调用间差值；首次调用返回 0 并建立采样点）
#[tauri::command]
pub fn sys_stat() -> SysStat {
    let cpu = unsafe {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let mut pct = 0.0;
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            let now = (ft(idle), ft(kernel), ft(user));
            let mut last = CPU_LAST.lock().unwrap();
            if let Some((prev, _t)) = *last {
                let d_idle = now.0 - prev.0;
                let d_kernel = now.1 - prev.1;
                let d_user = now.2 - prev.2;
                let total = d_kernel + d_user; // kernel 含 idle
                if total > 0 {
                    let busy = (total - d_idle).max(0);
                    pct = busy as f64 * 100.0 / total as f64;
                }
            }
            *last = Some((now, Instant::now()));
        }
        (pct * 10.0).round() / 10.0
    };

    let mem = unsafe {
        let mut st = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut st).is_ok() {
            let total_gb = st.ullTotalPhys as f64 / 1024.0 / 1024.0 / 1024.0;
            let used_gb = (st.ullTotalPhys - st.ullAvailPhys) as f64 / 1024.0 / 1024.0 / 1024.0;
            (
                st.dwMemoryLoad as f64,
                (used_gb * 10.0).round() / 10.0,
                (total_gb * 10.0).round() / 10.0,
            )
        } else {
            (0.0, 0.0, 0.0)
        }
    };

    SysStat {
        cpu,
        mem_percent: mem.0,
        mem_used_gb: mem.1,
        mem_total_gb: mem.2,
    }
}

/// 进程列表响应：procs 不变；icons 为增量图标表（key=进程名小写，
/// value=b64）——known=前端已持有图标数，缓存无新增时返回空表省流量
#[derive(Serialize)]
pub struct ProcsResp {
    pub procs: Vec<ProcInfo>,
    pub icons: HashMap<String, String>,
}

/// 进程 exe 图标缓存（进程名小写 → data:image/png;base64）。
/// 同名进程共享一份；提取一次永久复用（SHGetFileInfo 冷提取 ~几 ms/个）。
static ICON_CACHE: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn proc_exe_path_by_pid(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
        .then(|| String::from_utf16_lossy(&buf[..len as usize]));
        let _ = CloseHandle(h);
        r
    }
}

/// 进程名 → 图标 b64（提取+缓存；同名进程只提取一次）
fn proc_icon(name: &str, pid: u32) -> Option<String> {
    let key = name.to_lowercase();
    if let Some(v) = ICON_CACHE.lock().unwrap().get(&key) {
        return (!v.is_empty()).then(|| v.clone()); // 空串=已知无图标，不重试
    }
    let b64 = proc_exe_path_by_pid(pid)
        .and_then(|exe| crate::notif::exe_icon_b64(&exe))
        .unwrap_or_default();
    ICON_CACHE.lock().unwrap().insert(key.clone(), b64.clone());
    (!b64.is_empty()).then_some(b64)
}

/// 进程列表：全部进程，按内存降序；CPU% 为进程自身两次采样差值，归一全部核。
/// 同时填充图标缓存（known 为前端已持有数，无新增时 icons 为空表）
#[tauri::command]
pub async fn sys_processes(known: Option<u32>) -> Result<ProcsResp, String> {
    tauri::async_runtime::spawn_blocking(move || collect_processes(known))
        .await
        .map_err(|e| e.to_string())
}

fn collect_processes(known: Option<u32>) -> ProcsResp {
    let cores = core_count() as f64;
    // 总物理内存（计算每进程占比）
    let total_phys = unsafe {
        let mut st = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut st).is_ok() {
            st.ullTotalPhys as f64
        } else {
            0.0
        }
    };
    let snap = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) => h,
        Err(_) => {
            return ProcsResp { procs: vec![], icons: HashMap::new() };
        }
    };
    let mut out: Vec<ProcInfo> = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let ok = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while ok {
        let pid = entry.th32ProcessID;
        let name_len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
        let name = String::from_utf16_lossy(&entry.szExeFile[..name_len]);
        if pid != 0 && !name.is_empty() {
            let (mem_mb, cpu) = proc_detail(pid, cores);
            if mem_mb > 0.0 {
                let mem_percent = if total_phys > 0.0 {
                    ((mem_mb * 1024.0 * 1024.0 / total_phys) * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                out.push(ProcInfo { pid, name, mem_mb, cpu, mem_percent });
                let _ = proc_icon(&out.last().unwrap().name, pid); // 图标缓存（同名进程仅提取一次）
            }
        }
        if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
            break;
        }
    }
    let _ = unsafe { CloseHandle(snap) };
    // 清理已退出进程的采样点（防止 Map 无限增长）
    {
        let mut m = PROC_CPU.lock().unwrap();
        let live: std::collections::HashSet<u32> = out.iter().map(|p| p.pid).collect();
        m.retain(|k, _| live.contains(k));
    }
    out.sort_by(|a, b| b.mem_mb.partial_cmp(&a.mem_mb).unwrap_or(std::cmp::Ordering::Equal));
    // 图标缓存增量：仅当有新条目需要下发时才全量返回（3.5s 轮询省流量）
    let known_n = known.unwrap_or(0) as usize;
    let cache_len = ICON_CACHE.lock().unwrap().len();
    let icons = if cache_len > known_n {
        ICON_CACHE.lock().unwrap().clone()
    } else {
        HashMap::new()
    };
    ProcsResp { procs: out, icons }
}

fn proc_detail(pid: u32, cores: f64) -> (f64, f64) {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (0.0, 0.0);
        };
        // 内存
        let mut mc = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let mem_mb = if GetProcessMemoryInfo(h, &mut mc, mc.cb).is_ok() {
            (mc.WorkingSetSize as f64 / 1024.0 / 1024.0 * 10.0).round() / 10.0
        } else {
            0.0
        };
        // CPU（差值）
        let mut cpu = 0.0;
        let mut c = FILETIME::default();
        let mut e = FILETIME::default();
        let mut k = FILETIME::default();
        let mut u = FILETIME::default();
        if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok() {
            let total_ticks = ft(k) + ft(u);
            let now = Instant::now();
            let mut m = PROC_CPU.lock().unwrap();
            if let Some((prev, prev_t)) = m.get(&pid) {
                let d_proc = total_ticks - prev;
                let d_wall = now.duration_since(*prev_t).as_millis() as f64;
                if d_wall > 0.0 {
                    // 100ns tick -> ms = /10000；归一到全部核
                    let ms = d_proc as f64 / 10000.0;
                    cpu = ms / d_wall / cores * 100.0;
                    cpu = (cpu * 10.0).round() / 10.0;
                }
            }
            m.insert(pid, (total_ticks, now));
        }
        let _ = CloseHandle(h);
        (mem_mb, cpu)
    }
}

/// 结束进程。系统关键进程白名单拦截；权限不足/已退出返回错误说明。
#[tauri::command]
pub async fn kill_process(pid: u32) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || kill_process_inner(pid))
        .await
        .map_err(|e| e.to_string())?
}

/// 打开进程可执行文件所在目录（资源管理器选中）：监控视图右键“打开文件位置”。
/// OpenProcess 拿有限查询权 → QueryFullProcessImageNameW 取全路径 →
/// explorer /select, 定位到该文件。
#[tauri::command]
pub async fn open_file_location(pid: u32) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || open_file_location_inner(pid))
        .await
        .map_err(|e| e.to_string())?
}

fn open_file_location_inner(pid: u32) -> Result<String, String> {
    use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Err("无法打开进程（可能已退出或权限不足）".into());
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return Err("读取进程路径失败".into());
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        match std::process::Command::new("explorer.exe")
            .arg("/select,")
            .arg(&path)
            .spawn()
        {
            Ok(_) => Ok(path),
            Err(_) => Err("打开资源管理器失败".into()),
        }
    }
}

fn kill_process_inner(pid: u32) -> Result<String, String> {
    // 关键进程保护：这些进程被杀会立刻蓝屏/瘫痪系统
    const PROTECTED: [&str; 10] = [
        "system", "registry", "smss.exe", "csrss.exe", "wininit.exe",
        "winlogon.exe", "services.exe", "lsass.exe", "svchost.exe", "dwm.exe",
    ];
    if pid <= 4 {
        return Err("系统进程（PID 0-4）不许结束".into());
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Err("无法打开进程（可能已退出或权限不足）".into());
        };
        let mut mc = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let _ = GetProcessMemoryInfo(h, &mut mc, mc.cb);
        let _ = CloseHandle(h);
        // 用快照取名字（不依赖 NtQuery）
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(|e| e.to_string())?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut name = String::new();
        let ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            if entry.th32ProcessID == pid {
                let l = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                name = String::from_utf16_lossy(&entry.szExeFile[..l]).to_lowercase();
                break;
            }
            if Process32NextW(snap, &mut entry).is_err() {
                break;
            }
        }
        let _ = CloseHandle(snap);
        if PROTECTED.iter().any(|p| name == *p) {
            return Err(format!("系统关键进程 {name} 受保护，不许结束"));
        }

        let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return Err("权限不足：无法结束该进程（可用任务管理器管理员权限试试）".into());
        };
        let terminated = TerminateProcess(h, 1).is_ok();
        let _ = CloseHandle(h);
        if terminated {
            // 移除 CPU 采样点
            PROC_CPU.lock().unwrap().remove(&pid);
            Ok(format!("已结束 {name} (PID {pid})"))
        } else {
            Err("结束失败（可能已自行退出）".into())
        }
    }
}

/* ============ 磁盘占用 / CPU 温度（监控告警数据源） ============ */
#[derive(Serialize, Clone)]
pub struct DiskStat {
    pub name: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub percent: f64,
}

#[derive(Serialize, Clone)]
pub struct DiskTempStat {
    pub disks: Vec<DiskStat>,
    pub temp_c: Option<f64>, // 部分台式机/虚拟机无 ACPI 热区传感器 → None
}

/// 温度结果缓存：(采样时刻, 结果)。传感器存在 → 60s 复用；无传感器 → 5 分钟不重试。
/// 旧实现每次调用都 spawn 一个 PowerShell 做 CIM 查询（单进程常驻 ~110MB），
/// 而前端曾每秒调一次 → 每秒拉起一个 110MB 进程；改为原生 WMI 直查 + 缓存。
static TEMP_CACHE: Mutex<Option<(Instant, Option<f64>)>> = Mutex::new(None);
const TEMP_TTL_OK: u64 = 30;
const TEMP_TTL_NONE: u64 = 300;

/// 原生 WMI（ROOT\WMI → MSAcpi_ThermostableZone）读 ACPI 热区最高温，单位 0.1K。
/// 不拉起外部进程；无传感器/无权限时返回 None。
fn read_cpu_temp_wmi() -> Option<f64> {
    use windows::core::{w, BSTR, PCWSTR, VARIANT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::System::Wmi::{
        IWbemClassObject, IWbemLocator, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
        WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let svc = loc
            .ConnectServer(
                &BSTR::from("ROOT\\WMI"),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )
            .ok()?;
        let _ = CoSetProxyBlanket(
            &svc,
            0,
            0,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_DEFAULT,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );
        let en = svc
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT CurrentTemperature FROM MSAcpi_ThermostableZone"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;
        let mut max: Option<f64> = None;
        loop {
            let mut objs: [Option<IWbemClassObject>; 1] = [None];
            let mut ret = 0u32;
            let _ = en.Next(WBEM_INFINITE, &mut objs, &mut ret);
            if ret == 0 {
                break;
            }
            for o in objs.into_iter().flatten() {
                let mut v = VARIANT::default();
                if o.Get(w!("CurrentTemperature"), 0, &mut v, None, None).is_ok() {
                    if let Ok(k) = i32::try_from(&v) {
                        if k > 0 {
                            let c = k as f64 / 10.0 - 273.15;
                            if c > 0.0 && c < 130.0 {
                                max = Some(max.map_or(c, |m| m.max(c)));
                            }
                        }
                    }
                }
            }
        }
        max.map(|c| (c * 10.0).round() / 10.0)
    }
}

fn read_cpu_temp() -> Option<f64> {
    {
        let g = TEMP_CACHE.lock().unwrap();
        if let Some((at, v)) = *g {
            let ttl = if v.is_some() { TEMP_TTL_OK } else { TEMP_TTL_NONE };
            if at.elapsed().as_secs() < ttl {
                return v;
            }
        }
    }
    let v = read_cpu_temp_wmi();
    *TEMP_CACHE.lock().unwrap() = Some((Instant::now(), v));
    v
}

fn disk_temp_stat_inner() -> DiskTempStat {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDriveStringsW};
    let mut disks = Vec::new();
    unsafe {
        let mut buf = [0u16; 256];
        let n = GetLogicalDriveStringsW(Some(&mut buf));
        if n > 0 && (n as usize) <= buf.len() {
            for part in buf[..n as usize].split(|&c| c == 0) {
                if part.is_empty() { continue; }
                let path = PCWSTR(part.as_ptr());
                let mut free = 0u64;
                let mut total = 0u64;
                let mut total_free = 0u64;
                if GetDiskFreeSpaceExW(path, Some(&mut free), Some(&mut total), Some(&mut total_free)).is_ok() && total > 0 {
                    let used = total.saturating_sub(total_free);
                    let name = String::from_utf16_lossy(part).trim_end_matches('\\').to_string();
                    disks.push(DiskStat {
                        name,
                        used_gb: (used as f64 / 1073741824.0 * 10.0).round() / 10.0,
                        total_gb: (total as f64 / 1073741824.0 * 10.0).round() / 10.0,
                        percent: (used as f64 * 1000.0 / total as f64).round() / 10.0,
                    });
                }
            }
        }
    }
    DiskTempStat { disks, temp_c: read_cpu_temp() }
}

/// 异步 + 2.5s 超时兜底：WMI 偶发挂起时不阻塞 IPC 通道
#[tauri::command]
pub async fn disk_temp_stat() -> DiskTempStat {
    let (tx, rx) = tokio::sync::oneshot::channel::<DiskTempStat>();
    tauri::async_runtime::spawn_blocking(move || {
        let _ = tx.send(disk_temp_stat_inner());
    });
    match tokio::time::timeout(std::time::Duration::from_millis(2500), rx).await {
        Ok(Ok(v)) => v,
        _ => DiskTempStat { disks: Vec::new(), temp_c: None },
    }
}
