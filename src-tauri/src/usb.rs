// U 盘 / 可移动磁盘：检测 + 安全弹出（设备视图右键菜单调用）
//
// 检测：GetLogicalDriveStringsW 枚举盘符 → GetDriveTypeW == DRIVE_REMOVABLE(2)
//       → GetVolumeInformationW 取卷标/文件系统 → GetDiskFreeSpaceExW 取容量
// 弹出：CreateFileW(\\.\X:) → DeviceIoControl(IOCTL_STORAGE_EJECT_MEDIA) → CloseHandle
// 说明：弹出失败（卷上有独占占用/写缓存未落盘）时把系统错误透传给前端提示，不静默吞掉。

use serde::Serialize;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW,
    GetVolumeInformationW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::WindowsProgramming::DRIVE_REMOVABLE;

/// CTL_CODE(IOCTL_STORAGE_BASE=0x2D, 0x0202, METHOD_BUFFERED, FILE_READ_ACCESS)
const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;

#[derive(Serialize, Clone)]
pub struct UsbDrive {
    pub letter: String, // "E:"
    pub label: String,
    pub fs: String,
    pub total: u64,
    pub free: u64,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn u16_to_string(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

pub fn list_drives() -> Vec<UsbDrive> {
    let mut out = Vec::new();
    unsafe {
        let need = GetLogicalDriveStringsW(None);
        if need == 0 {
            return out;
        }
        let mut buf = vec![0u16; need as usize + 2];
        let m = GetLogicalDriveStringsW(Some(&mut buf)) as usize;
        let mut i = 0usize;
        while i < m {
            let start = i;
            while i < m && buf[i] != 0 {
                i += 1;
            }
            if i > start {
                let root = &buf[start..i];
                let mut wz = root.to_vec();
                wz.push(0);
                let dt = GetDriveTypeW(PCWSTR(wz.as_ptr()));
                if dt == DRIVE_REMOVABLE && root.len() >= 2 {
                    let letter = String::from_utf16_lossy(&root[..2]); // "E:"
                    let mut label_buf = [0u16; 128];
                    let mut fs_buf = [0u16; 32];
                    let _ = GetVolumeInformationW(
                        PCWSTR(wz.as_ptr()),
                        Some(&mut label_buf),
                        None,
                        None,
                        None,
                        Some(&mut fs_buf),
                    );
                    let mut total = 0u64;
                    let mut free = 0u64;
                    let _ = GetDiskFreeSpaceExW(
                        PCWSTR(wz.as_ptr()),
                        None,
                        Some(&mut total),
                        Some(&mut free),
                    );
                    let label = u16_to_string(&label_buf);
                    out.push(UsbDrive {
                        letter,
                        label: if label.is_empty() {
                            "可移动磁盘".to_string()
                        } else {
                            label
                        },
                        fs: u16_to_string(&fs_buf),
                        total,
                        free,
                    });
                }
            }
            i += 1; // 跳过内部分隔 NUL
        }
    }
    out
}

/// 前端首拉/轮询：当前所有可移动磁盘
#[tauri::command]
pub fn usb_drives() -> Vec<UsbDrive> {
    list_drives()
}

/// 打开盘符（资源管理器）
#[tauri::command]
pub fn open_drive(letter: String) -> Result<(), String> {
    let c = letter
        .trim()
        .trim_end_matches(':')
        .trim_end_matches('\\')
        .to_ascii_uppercase();
    let mut chars = c.chars();
    let ok = matches!((chars.next(), chars.next()), (Some(ch), None) if ch.is_ascii_alphabetic());
    if !ok {
        return Err("盘符无效".into());
    }
    std::process::Command::new("explorer.exe")
        .arg(format!("{c}:\\"))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 安全弹出：对 \\.\X: 发 IOCTL_STORAGE_EJECT_MEDIA（与资源管理器「弹出」同路径）
#[tauri::command]
pub fn usb_eject(letter: String) -> Result<(), String> {
    let c = letter
        .trim()
        .trim_end_matches(':')
        .trim_end_matches('\\')
        .trim_end_matches('/')
        .to_ascii_uppercase();
    let mut chars = c.chars();
    let ok = matches!((chars.next(), chars.next()), (Some(ch), None) if ch.is_ascii_alphabetic());
    if !ok {
        return Err("盘符无效".into());
    }
    let dev = format!("\\\\.\\{c}:");
    let wdev = wide(&dev);
    unsafe {
        let h = CreateFileW(
            PCWSTR(wdev.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            HANDLE::default(),
        )
        .map_err(|e| format!("无法打开磁盘 {c}:（{e}）"))?;
        let mut ret = 0u32;
        let r = DeviceIoControl(
            h,
            IOCTL_STORAGE_EJECT_MEDIA,
            None,
            0,
            None,
            0,
            Some(&mut ret),
            None,
        );
        let _ = CloseHandle(h);
        r.map_err(|e| format!("弹出失败（可能仍有文件被占用，或该盘不支持软弹出）：{e}"))
    }
}
