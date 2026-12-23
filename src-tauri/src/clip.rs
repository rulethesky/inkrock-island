// 剪贴板监听：800ms 轮询 CF_UNICODETEXT，文本变化即广播到前端

use std::time::Duration;

use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

const POLL_MS: u64 = 800;
const MAX_LEN: usize = 4000; // 超长文本截断，避免面板撑爆

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last: String = String::new();
        loop {
            if let Some(text) = read_clipboard() {
                if !text.is_empty() && text != last {
                    last = text.clone();
                    let _ = app.emit("clipboard://changed", &text);
                }
            }
            std::thread::sleep(Duration::from_millis(POLL_MS));
        }
    });
}

fn read_clipboard() -> Option<String> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return None; // 被其他程序占用，本轮跳过
        }
        let out = read_locked();
        let _ = CloseClipboard();
        out
    }
}

unsafe fn read_locked() -> Option<String> {
    if !IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
        return None;
    }
    let h: HANDLE = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
    let mem = HGLOBAL(h.0);
    let ptr = GlobalLock(mem);
    if ptr.is_null() {
        return None;
    }
    let units = GlobalSize(mem) / 2;
    let slice = std::slice::from_raw_parts(ptr as *const u16, units);
    let len = slice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(units)
        .min(MAX_LEN);
    let text = String::from_utf16_lossy(&slice[..len]);
    let _ = GlobalUnlock(mem);
    Some(text)
}
