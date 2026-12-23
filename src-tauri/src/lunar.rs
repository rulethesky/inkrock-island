// 农历换算 · 1900-2100 查表法（数据源为公开域 solarlunar/calendar.js 标准表）
//
// LUNAR_INFO 每项 20 位：
//   bits 0-3    ：闰月月份（0 = 无闰月）
//   bit  16     ：闰月是否大月（1 = 30 天）
//   bits 4-15   ：正月至十二月大小月（1 = 30 天，自 0x8000 向右）
// 历法锚点：1900-01-31 = 农历 1900 年正月初一。

use serde::Serialize;

const LUNAR_INFO: [u32; 201] = [
    0x04bd8, 0x04ae0, 0x0a570, 0x054d5, 0x0d260, 0x0d950, 0x16554, 0x056a0, 0x09ad0, 0x055d2, // 1900-1909
    0x04ae0, 0x0a5b6, 0x0a4d0, 0x0d250, 0x1d255, 0x0b540, 0x0d6a0, 0x0ada2, 0x095b0, 0x14977, // 1910-1919
    0x04970, 0x0a4b0, 0x0b4b5, 0x06a50, 0x06d40, 0x1ab54, 0x02b60, 0x09570, 0x052f2, 0x04970, // 1920-1929
    0x06566, 0x0d4a0, 0x0ea50, 0x06e95, 0x05ad0, 0x02b60, 0x186e3, 0x092e0, 0x1c8d7, 0x0c950, // 1930-1939
    0x0d4a0, 0x1d8a6, 0x0b550, 0x056a0, 0x1a5b4, 0x025d0, 0x092d0, 0x0d2b2, 0x0a950, 0x0b557, // 1940-1949
    0x06ca0, 0x0b550, 0x15355, 0x04da0, 0x0a5b0, 0x14573, 0x052b0, 0x0a9a8, 0x0e950, 0x06aa0, // 1950-1959
    0x0aea6, 0x0ab50, 0x04b60, 0x0aae4, 0x0a570, 0x05260, 0x0f263, 0x0d950, 0x05b57, 0x056a0, // 1960-1969
    0x096d0, 0x04dd5, 0x04ad0, 0x0a4d0, 0x0d4d4, 0x0d250, 0x0d558, 0x0b540, 0x0b6a0, 0x195a6, // 1970-1979
    0x095b0, 0x049b0, 0x0a974, 0x0a4b0, 0x0b27a, 0x06a50, 0x06d40, 0x0af46, 0x0ab60, 0x09570, // 1980-1989
    0x04af5, 0x04970, 0x064b0, 0x074a3, 0x0ea50, 0x06b58, 0x05ac0, 0x0ab60, 0x096d5, 0x092e0, // 1990-1999
    0x0c960, 0x0d954, 0x0d4a0, 0x0da50, 0x07552, 0x056a0, 0x0abb7, 0x025d0, 0x092d0, 0x0cab5, // 2000-2009
    0x0a950, 0x0b4a0, 0x0baa4, 0x0ad50, 0x055d9, 0x04ba0, 0x0a5b0, 0x15176, 0x052b0, 0x0a930, // 2010-2019
    0x07954, 0x06aa0, 0x0ad50, 0x05b52, 0x04b60, 0x0a6e6, 0x0a4e0, 0x0d260, 0x0ea65, 0x0d530, // 2020-2029
    0x05aa0, 0x076a3, 0x096d0, 0x04afb, 0x04ad0, 0x0a4d0, 0x1d0b6, 0x0d250, 0x0d520, 0x0dd45, // 2030-2039
    0x0b5a0, 0x056d0, 0x055b2, 0x049b0, 0x0a577, 0x0a4b0, 0x0aa50, 0x1b255, 0x06d20, 0x0ada0, // 2040-2049
    0x14b63, 0x09370, 0x049f8, 0x04970, 0x064b0, 0x168a6, 0x0ea50, 0x06b20, 0x1a6c4, 0x0aae0, // 2050-2059
    0x092e0, 0x0d2e3, 0x0c960, 0x0d557, 0x0d4a0, 0x0da50, 0x05d55, 0x056a0, 0x0a6d0, 0x055d4, // 2060-2069
    0x052d0, 0x0a9b8, 0x0a950, 0x0b4a0, 0x0b6a6, 0x0ad50, 0x055a0, 0x0aba4, 0x0a5b0, 0x052b0, // 2070-2079
    0x0b273, 0x06930, 0x07337, 0x06aa0, 0x0ad50, 0x14b55, 0x04b60, 0x0a570, 0x054e4, 0x0d160, // 2080-2089
    0x0e968, 0x0d520, 0x0daa0, 0x16aa6, 0x056d0, 0x04ae0, 0x0a9d4, 0x0a4d0, 0x0d150, 0x0f252, // 2090-2099
    0x0d520, // 2100-2100
];

/// 历法锚点：1900-01-31 = 农历1900年正月初一（避免手写常数出错，运行时自算）
fn epoch_base() -> i64 {
    days_from_civil(1900, 1, 31)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    // Howard Hinnant 算法：公历日期 → 天序号（以 1970-01-01 = 0）
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn info(y: i64) -> u32 {
    LUNAR_INFO[(y - 1900) as usize]
}

fn leap_month(y: i64) -> usize {
    (info(y) & 0xf) as usize
}

fn leap_days(y: i64) -> i64 {
    if leap_month(y) == 0 {
        0
    } else if info(y) & 0x10000 != 0 {
        30
    } else {
        29
    }
}

fn month_days(y: i64, m: usize) -> i64 {
    // m: 1-12（正月起）
    if info(y) & (0x10000 >> m) != 0 {
        30
    } else {
        29
    }
}

fn lunar_year_days(y: i64) -> i64 {
    let mut sum = 348i64; // 12 × 29 基数
    let mut bit = 0x8000u32;
    while bit > 0x8 {
        if info(y) & bit != 0 {
            sum += 1;
        }
        bit >>= 1;
    }
    sum + leap_days(y)
}

pub struct Lunar {
    pub year: i64,
    pub month: usize, // 1-12
    pub day: i64,     // 1-30
    pub leap: bool,   // 是否闰月
}

/// 公历 → 农历（无效日期返回 None）
pub fn solar_to_lunar(y: i64, m: i64, d: i64) -> Option<Lunar> {
    if !(1900..=2100).contains(&y) {
        return None;
    }
    let mut offset = days_from_civil(y, m, d) - epoch_base(); // 距 1900-01-31 天数
    if offset < 0 {
        return None; // 早于历法锚点
    }
    // 定农历年
    let mut ly = 1900i64;
    loop {
        let dy = lunar_year_days(ly);
        if offset < dy {
            break;
        }
        offset -= dy;
        ly += 1;
        if ly > 2100 {
            return None;
        }
    }
    // 定农历月（含闰月）
    let leap = leap_month(ly);
    let mut lm = 1usize;
    let mut is_leap = false;
    loop {
        // 闰月紧跟其正常月之后
        if !is_leap && leap == lm && offset >= month_days(ly, lm) {
            offset -= month_days(ly, lm);
            is_leap = true;
            continue;
        }
        let dm = if is_leap { leap_days(ly) } else { month_days(ly, lm) };
        if offset < dm {
            break;
        }
        offset -= dm;
        if is_leap {
            is_leap = false;
            lm += 1;
        } else {
            lm += 1;
        }
        if lm > 12 {
            return None; // 数据异常保护
        }
    }
    Some(Lunar { year: ly, month: lm, day: offset + 1, leap: is_leap })
}

const MONTH_NAMES: [&str; 12] = [
    "正月", "二月", "三月", "四月", "五月", "六月",
    "七月", "八月", "九月", "十月", "冬月", "腊月",
];
const DAY_NAMES: [&str; 30] = [
    "初一", "初二", "初三", "初四", "初五", "初六", "初七", "初八", "初九", "初十",
    "十一", "十二", "十三", "十四", "十五", "十六", "十七", "十八", "十九", "二十",
    "廿一", "廿二", "廿三", "廿四", "廿五", "廿六", "廿七", "廿八", "廿九", "三十",
];

/// 日历格显示标签：初一 → 月份名（如"正月"，闰月"闰三月"）；其余 → 日名（如"廿三"）
fn day_label(l: &Lunar) -> String {
    if l.day == 1 {
        let base = MONTH_NAMES[l.month - 1];
        if l.leap {
            format!("闰{base}")
        } else {
            base.to_string()
        }
    } else {
        DAY_NAMES[(l.day - 1) as usize].to_string()
    }
}

#[derive(Serialize, Clone)]
pub struct LunarDay {
    pub d: u32,      // 公历日
    pub label: String,
}

/// 返回公历某月每天的农历标签（一次渲染整月用）
#[tauri::command]
pub fn get_lunar_month(y: i64, m: i64) -> Result<Vec<LunarDay>, String> {
    if !(1..=12).contains(&m) || !(1900..=2100).contains(&y) {
        return Err("invalid month".into());
    }
    let days_in_month = days_from_civil(y, m + 1, 1) - days_from_civil(y, m, 1);
    let mut out = Vec::new();
    for d in 1..=days_in_month {
        let label = match solar_to_lunar(y, m, d) {
            Some(l) => day_label(&l),
            None => String::new(),
        };
        out.push(LunarDay { d: d as u32, label });
    }
    Ok(out)
}

/// 一次性换算（诊断/通用）
#[tauri::command]
pub fn lunar_date(y: i64, m: i64, d: i64) -> Result<String, String> {
    let l = solar_to_lunar(y, m, d).ok_or("out of range")?;
    let leap = if l.leap { "闰" } else { "" };
    Ok(format!(
        "农历{}{}年{}{}{}",
        l.year, "", leap, MONTH_NAMES[l.month - 1], DAY_NAMES[(l.day - 1) as usize]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_anchor() {
        // 历法表锚点：1900-01-31 = 正月初一
        let l = solar_to_lunar(1900, 1, 31).unwrap();
        assert_eq!((l.year, l.month, l.day), (1900, 1, 1));
        // 早于锚点按设计返回 None（表不支持 1899 年）
        assert!(solar_to_lunar(1900, 1, 30).is_none());
    }

    #[test]
    fn anchor_2026_spring_festival() {
        // 2026-02-17 = 农历丙午年正月初一（timor.tech 节假日数据锚点）
        let l = solar_to_lunar(2026, 2, 17).unwrap();
        assert_eq!((l.month, l.day, l.leap), (1, 1, false));
        // 2026-02-16 = 除夕（上一年的腊月廿九或三十）
        let e = solar_to_lunar(2026, 2, 16).unwrap();
        assert_eq!(e.month, 12);
        assert!(e.day == 29 || e.day == 30);
    }

    #[test]
    fn anchor_2024_chunjie_with_leap() {
        // 2024-02-10 = 正月初一；2024 农历有闰... 实际 2023 闰二月，2024 无闰月
        let l = solar_to_lunar(2024, 2, 10).unwrap();
        assert_eq!((l.month, l.day), (1, 1));
        assert_eq!(leap_month(2024), 0);
        // 2025 闰六月：公历 2025-07-25 起为闰六月初一（对照万年历）
        assert_eq!(leap_month(2025), 6);
    }

    #[test]
    fn today_2026_12_10() {
        let l = solar_to_lunar(2026, 12, 10).unwrap();
        // 输出供人工比对：农历 2026 年十月/冬月区间
        let leap = if l.leap { "闰" } else { "" };
        println!("2026-12-10 = 农历 {}年{}{}{}", l.year, leap, MONTH_NAMES[l.month - 1], DAY_NAMES[(l.day - 1) as usize]);
    }
}
