// 开机自启：HKCU\Software\Microsoft\Windows\CurrentVersion\Run 注册表键。
// 当前用户级，无需管理员权限；与"当前正在运行的 exe"绑定（注册的路径 =
// current_exe）。托盘菜单勾选项开关（默认不启用，用户自己决定）。

use windows::core::{PCWSTR, HSTRING};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_VALUE_TYPE, REG_SZ,
};

const SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VAL_NAME: &str = "InkRockIsland";

/// 是否已注册开机自启（Run 键值存在即视为启用）
pub fn is_enabled() -> bool {
    unsafe {
        let sub = HSTRING::from(SUBKEY);
        let mut h = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut h).is_err() {
            return false;
        }
        let name = HSTRING::from(VAL_NAME);
        let mut ty = REG_VALUE_TYPE::default();
        let mut buf = [0u8; 16];
        let mut blen = buf.len() as u32;
        let ok = RegQueryValueExW(
            h,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut blen),
        )
        .is_ok();
        let _ = RegCloseKey(h);
        ok
    }
}

/// 开/关开机自启；返回最终状态（true=已启用）。
/// 启用时写 REG_SZ（带引号的 exe 完整路径，兼容含空格路径）。
pub fn set_enabled(on: bool) -> Result<bool, String> {
    unsafe {
        let sub = HSTRING::from(SUBKEY);
        let mut h = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_WRITE, &mut h).is_err() {
            return Err("打开注册表 Run 键失败".into());
        }
        let name = HSTRING::from(VAL_NAME);
        let result = if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let mut units: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().collect();
            units.push(0); // REG_SZ 需 null 终止
            let bytes_len = units.len() * 2;
            let bytes = std::slice::from_raw_parts(units.as_ptr().cast::<u8>(), bytes_len);
            RegSetValueExW(h, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes))
        } else {
            RegDeleteValueW(h, PCWSTR(name.as_ptr()))
        };
        let _ = RegCloseKey(h);
        if result.is_ok() {
            Ok(on)
        } else {
            Err(format!("注册表写入失败: code {}", result.0))
        }
    }
}
