// 电池数据源：GetSystemPowerStatus（本机电池真实数据）

use serde::Serialize;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Serialize, Clone)]
pub struct BatteryState {
    pub ac: bool,       // 外接电源
    pub percent: u8,    // 0-100
    pub charging: bool, // 充电中（BatteryFlag & 8）
    pub lifetime_min: u32, // 剩余续航估算（分钟），未知为 0
}

#[tauri::command]
pub fn get_battery() -> Result<BatteryState, String> {
    unsafe {
        let mut sps = SYSTEM_POWER_STATUS::default();
        if !GetSystemPowerStatus(&mut sps).is_ok() {
            return Err("GetSystemPowerStatus failed".into());
        }
        let percent = if sps.BatteryLifePercent == 255 {
            100
        } else {
            sps.BatteryLifePercent
        };
        Ok(BatteryState {
            ac: sps.ACLineStatus == 1,
            percent,
            charging: (sps.BatteryFlag & 8) == 8,
            lifetime_min: if sps.BatteryLifeTime == 0xFFFF_FFFF {
                0
            } else {
                sps.BatteryLifeTime / 60
            },
        })
    }
}
