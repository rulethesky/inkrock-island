// Win32 层：热区形状裁剪 + 锚点定位 + 拖拽 + 导航条态几何 + 输入模式
//
// 原理：
// - 岛窗口常带 WS_EX_NOACTIVATE（点击不抢焦点）。
// - 点击穿透不靠 WS_EX_TRANSPARENT（云桌面 DWM 下，对 Chromium 子窗口
//   树摘/恢复该标志会让 DWM 合成面停在旧帧甚至整窗消失，实测
//   “胶囊不见了”的真凶），改用 SetWindowRgn：窗口只“存在”于前端上报
//   的热区矩形（胶囊/面板）内——区域外系统视为窗口不存在，点击与
//   悬停自然穿透到下层；区域内正常命中，hover/点击全走原生事件。
// - 窗口尺寸固定 = 内容 + 四周阴影余量（resize 是闪烁之源，固定后
//   展开/收起纯 CSS morph）；rgn 向外扩 16px 容纳阴影与圆角。
// - 锚点（anchor）= 胶囊顶部中心的物理屏幕坐标：拖拽/恢复居中都改
//   锚点，持久化到 config.json。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateRectRgn, CreateRoundRectRgn, DeleteObject,
    HBRUSH, HGDIOBJ, RDW_ALLCHILDREN, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW,
    InvalidateRect, RedrawWindow, SetWindowRgn,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    VK_I, VK_LBUTTON, VK_N,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    GetWindowRect, IsIconic, IsWindowVisible, MSG, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, EnumWindows, GWL_EXSTYLE, GWL_STYLE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOMOVE,
    SWP_NOZORDER, SWP_FRAMECHANGED, WM_HOTKEY, WM_MOUSEACTIVATE, MA_NOACTIVATE, WM_ERASEBKGND,
    WM_NCPAINT, WM_APP,
    WS_EX_NOACTIVATE,
    WS_CAPTION, WS_SYSMENU, WS_THICKFRAME, WS_MINIMIZEBOX, WS_MAXIMIZEBOX,
};

// 子类（comctl32）：本 crate 版本未导出 SetWindowSubclass，手动 FFI 声明
type SubclassProc = Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT>;
extern "system" {
    fn SetWindowSubclass(h: HWND, pfn: SubclassProc, id: usize, data: usize) -> i32;
    fn DefSubclassProc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT;
}

pub static HWND_ISLAND: AtomicUsize = AtomicUsize::new(0);
/// 热键闸门：关闭时 Ctrl+Alt+I 不触发（注册保持，仅忽略事件——避免频繁
/// 注册/注销的竞态；设置视图开关直接控制这里）
static HOTKEY_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// 导航条热键（Ctrl+Alt+N）独立闸门：与「全局热键 Ctrl+Alt+I」开关互不影响
/// （修复：旧实现共用 HOTKEY_ENABLED，关闭 Ctrl+Alt+I 时 Ctrl+Alt+N 一起失效）
static NAVKEY_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// 设置视图开关：热键闸门（true=启用 Ctrl+Alt+I）
#[tauri::command]
pub fn set_hotkey_enabled(on: bool) {
    HOTKEY_ENABLED.store(on, Ordering::SeqCst);
}

/// 设置视图开关：小白条热键闸门（true=启用 Ctrl+Alt+N）
#[tauri::command]
pub fn set_navkey_enabled(on: bool) {
    NAVKEY_ENABLED.store(on, Ordering::SeqCst);
}

/* ---------- 外观主题：窗口背景材质（亚克力） + 重绘擦底刷 ---------- */

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}
#[repr(C)]
struct WinCompAttrData {
    attrib: u32,
    data: *mut core::ffi::c_void,
    size_of_data: usize,
}

/// user32!SetWindowCompositionAttribute 无导入库符号，运行时解析（Win10 1809+ 存在）
unsafe fn set_window_composition_attr(hwnd: HWND, data: *mut WinCompAttrData) {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    if let Ok(user32) = GetModuleHandleW(windows::core::w!("user32.dll")) {
        let p = GetProcAddress(
            user32,
            windows::core::PCSTR(b"SetWindowCompositionAttribute\0".as_ptr()),
        );
        if let Some(p) = p {
            let f: unsafe extern "system" fn(HWND, *mut WinCompAttrData) -> i32 =
                std::mem::transmute(p);
            let _ = f(hwnd, data);
        }
    }
}

/// 当前主题窗口底色（COLORREF = 0x00BBGGRR）：顶层类擦底刷 + WebView2 子窗口类刷子
/// 必须同色。旧实现把 WebView2 子窗口类刷子固定为深黑（darken_webview_children），
/// 亮色主题下白色胶囊圆角抗锯齿边缘与这层深色底混合 → 外圈一圈黑色像素阶梯
/// （浅/亮壁纸下"锯齿感更明显"的直接原因）。
static THEME_COLOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x0007_0606);

/// 把 WebView2 子孙窗口（Chrome_WidgetWin / RenderWidget / WebView 类）的背景刷
/// 刷成指定颜色：这些窗口类共用类刷，切主题时必须同步，否则浅色主题边缘混黑。
unsafe fn tint_webview_children(root: HWND, brush: HBRUSH) {
    struct TintCtx {
        brush: HBRUSH,
    }
    unsafe extern "system" fn enum_tint(h: HWND, lp: LPARAM) -> BOOL {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClassNameW, SetClassLongPtrW, GCLP_HBRBACKGROUND,
        };
        let ctx = &*(lp.0 as *const TintCtx);
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, &mut cls);
        let name = String::from_utf16_lossy(&cls[..n as usize]);
        if name.starts_with("Chrome_WidgetWin")
            || name.contains("Chrome_RenderWidget")
            || name.contains("WebView")
        {
            let _ = SetClassLongPtrW(h, GCLP_HBRBACKGROUND, ctx.brush.0 as isize);
        }
        BOOL(1)
    }
    let ctx = TintCtx { brush };
    let _ = EnumChildWindows(
        root,
        Some(enum_tint),
        LPARAM(&ctx as *const TintCtx as isize),
    );
}

/// 主题切换：同步窗口底色刷（顶层 + WebView2 子窗口）并关闭/清理系统亚克力通道。
/// 亚克力/流光玻璃不再走 ACCENT_ENABLE_ACRYLICBLURBEHIND：
///   该通道对整个窗口矩形生效、不遵循 SetWindowRgn → 透明区域被涂成灰板
///   （切视图时整块灰色闪烁），且半透明底上白字可读性差；改由 CSS 自绘不透明
///   玻璃材质（渐变 + 高光 + 色散 + 噪点），这里只设置与主题一致的擦底刷，
///   并显式写 state=0 清掉旧版切主题残留的模糊合成。
#[tauri::command]
pub fn set_backdrop(theme: String, color: Option<String>) {
    let Some(hwnd) = hwnd() else { return };
    let color: u32 = match theme.as_str() {
        "light" => 0x00F7F5F4,   // #F4F5F7
        "acrylic" => 0x00211B19, // #191B21
        "liquid" => 0x001F1511,  // RGB(17,21,31) 流光玻璃兜底底色
        "custom" => color
            .as_deref()
            .and_then(|h| {
                let h = h.trim().trim_start_matches('#');
                (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten()
            })
            .map(|rgb| {
                let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
                r | (g << 8) | (b << 16)
            })
            .unwrap_or(0x001A1614),
        _ => 0x00070606,         // 深色 #060607
    };
    THEME_COLOR.store(color, Ordering::SeqCst);
    unsafe {
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::Graphics::Gdi::CreateSolidBrush;
        use windows::Win32::UI::WindowsAndMessaging::{SetClassLongPtrW, GCLP_HBRBACKGROUND};
        let brush = CreateSolidBrush(COLORREF(color));
        if !brush.is_invalid() {
            let _ = SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush.0 as isize);
            tint_webview_children(hwnd, brush);
        }
        let mut pol = AccentPolicy {
            accent_state: 0,
            accent_flags: 0,
            gradient_color: 0,
            animation_id: 0,
        };
        let mut data = WinCompAttrData {
            attrib: 19,
            data: &mut pol as *mut AccentPolicy as *mut core::ffi::c_void,
            size_of_data: std::mem::size_of::<AccentPolicy>(),
        };
        set_window_composition_attr(hwnd, &mut data);
        // SWCA 会把 DWMWA_BORDER_COLOR 重置为默认 → 重新压制 DWM 边框
        suppress_dwm_border(hwnd);
    }
}


/// 当前热键闸门状态（about/channel_status 用）
pub fn hotkey_enabled() -> bool {
    HOTKEY_ENABLED.load(Ordering::SeqCst)
}
/// 热区（视口内 CSS 像素）：x, y, w, h
static HOT_CSS: Mutex<Option<(f64, f64, f64, f64)>> = Mutex::new(None);
/// 命中判定外扩（CSS px）：左/上/右/下。只影响 hot_contains（鼠标/悬浮判定），
/// 不进入 rgn —— 横条命中域外扩（左右 30 / 下 8）若直接进 rgn，会让窗口 rgn
/// 比视觉横条大一圈，失焦时那一圈无内容区域被白色底层填白（白边同源）。
static HIT_PAD: Mutex<(f64, f64, f64, f64)> = Mutex::new((0.0, 0.0, 0.0, 0.0));

/// 设置命中判定外扩（CSS px，l/t/r/b）；rgn 仍按 set_hot_rect 的视觉盒。
#[tauri::command]
pub fn set_hit_pad(l: f64, t: f64, r: f64, b: f64) {
    if let Ok(mut g) = HIT_PAD.lock() {
        *g = (l.max(0.0), t.max(0.0), r.max(0.0), b.max(0.0));
    }
}
/// 当前窗口 rgn（物理像素矩形 + 圆角直径），去重高频重复上报 & 作为 rgn 动画起点
#[derive(Clone, Copy, PartialEq, Eq)]
struct RgnBox {
    l: i32,
    t: i32,
    r: i32,
    b: i32,
    rad: i32, // 圆角直径（物理 px，CreateRoundRectRgn 的 w/h 椭圆径）
}
static RGN_STATE: Mutex<Option<RgnBox>> = Mutex::new(None);

/// 【2026-12-22 白色边框一闪·常驻圆角裁剪】面板展开态 rgn 【永远】裁成面板圆角
/// （不再只在输入框聚焦期间）：圆角外侧的 spandrel 不属于窗口区域，任何画在窗口
/// 表面下方的系统/DWM 标题栏残影（浅蓝白块 + "K" 字，实测像素 (217,242,255)）都
/// 画不进来。v185 的"仅输入框聚焦时圆角"只挡住了激活路径；实测点顶部 tab 切换
/// 视图（面板高度形变动画，rgn.rad 从 0 插值 → 前几帧接近矩形）同样会把 spandrel
/// 露出来 → "切换视图也能出现 / 不是这里闪就是那里闪"。改成常驻后稳定态与动画中
/// rgn 恒为圆角，残影无路可出。
/// 面板 CSS border-radius 26px × 2 = 圆角直径（CSS px，物理换算 × DPR）
const PANEL_RADIUS_DIAM_CSS: f64 = 52.0;
/// 静态 rgn 在视觉轮廓外再放出的物理像素余量。
/// 1-bit CreateRoundRectRgn 的圆弧本身是阶梯；把它落在 CSS 抗锯齿弧线外侧的
/// 透明区（4px 环），可见边缘就完全由 WebView 的 CSS border-radius 抗锯齿绘制，
/// 不会出现「圆角台阶/锯齿」。
const RGN_PAD: i32 = 4;

/// 圆角裁剪的圆角直径（物理 px）；入参为已外扩 RGN_PAD 的 rgn 盒。
/// - 面板：视觉圆角直径(52 CSS px × DPR) + 2×PAD，使 rgn 弧线贴在外侧。
/// - 胶囊/横条等小形状：整颗 pill，直径 = 外扩后盒高（= 视觉高 + 2×PAD）。
fn guard_rad(l: i32, t: i32, r: i32, b: i32, scale: f64, pad: i32) -> i32 {
    let w = r - l;
    let h = b - t;
    if w <= 2 || h <= 2 {
        return 0;
    }
    if h < 200 || w < 200 {
        return (w.min(h) & !1).max(2);
    }
    let d = (PANEL_RADIUS_DIAM_CSS * scale).round() as i32 + 2 * pad;
    d.min(w).min(h).max(2) & !1
}

/// 锚点：胶囊顶部中心的物理屏幕坐标（默认屏幕顶部水平居中）
static ANCHOR: Mutex<(i32, i32)> = Mutex::new((0, 0));

/// 窗口尺寸已固定（main.rs 启动时按最大视图 + 阴影余量一次设定），
/// 阴影余量直接编入固定尺寸，不再需要常量。
/// 胶囊在视口内的 CSS 顶部偏移（style.css #capsule / #panel top:6px）——
/// 这段视口区域同时用于渲染阴影上缘，避免顶部被裁出方角虚影
const CAP_TOP_CSS: f64 = 1.0; // 胶囊距屏幕顶端（CSS px）；窗口 y = 6px 物理余量 + 本值×DPR

pub(crate) fn hwnd() -> Option<HWND> {
    let raw = HWND_ISLAND.load(Ordering::SeqCst);
    (raw != 0).then(|| HWND(raw as *mut _))
}

fn dpi_scale(h: HWND) -> f64 {
    unsafe { GetDpiForWindow(h) as f64 / 96.0 }
}

fn screen_size() -> (i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

/// 锚点夹在屏幕内（防拖出视野）
fn clamp_anchor(a: &mut (i32, i32)) {
    let (sw, sh) = screen_size();
    a.0 = a.0.clamp(80, (sw - 80).max(80));
    a.1 = a.1.clamp(6 + (CAP_TOP_CSS * 1.75) as i32, sh.saturating_sub(120));
}

/// 初始化锚点：config 有保存值则恢复，否则屏幕顶部居中；随后立即按锚点摆位
pub fn init_anchor() {
    {
        let mut a = ANCHOR.lock().unwrap();
        if let Some(saved) = crate::config::load().pos {
            *a = (saved[0], saved[1]);
            clamp_anchor(&mut a);
        } else {
            let (sw, _) = screen_size();
        *a = (sw / 2, 6 + (CAP_TOP_CSS * 1.75) as i32);
        }
    }
    apply_anchor_pos();
}

// 记录窗口句柄并设置初始扩展样式：仅 NOACTIVATE（点击不抢焦点）。
// 点击穿透改由热区 rgn 实现（见模块头注释）；不碰 WS_EX_TRANSPARENT。
// 参数用裸指针：tauri 内部 window crate 与本 crate 的 HWND 类型来自不同 windows 版本。
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
}

pub fn init_window(hwnd_ptr: *mut core::ffi::c_void) {
    let hwnd = HWND(hwnd_ptr);
    HWND_ISLAND.store(hwnd.0 as usize, Ordering::SeqCst);
    unsafe {
        // 1ms 定时器精度：rgn 形变动画线程以 ~8ms 帧距睡眠，默认 15.6ms
        // 粒度会让 sleep(8ms) 抖到 15ms 以上 → 动画掉帧不均匀（"通知动画不流畅"）
        let _ = timeBeginPeriod(1);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
        // 顶层窗口类深色擦底刷【重新启用 2026-12-18 17:14】：
        // 第 2 步摘除是为了定位"黑条"来源（真凶是 #capShade，已被删）；
        // 摘掉后 rgn 抗锯齿外扩的 1 物理 px 透明环在 RedrawWindow/重合成
        // 瞬间被窗口默认白色擦底刷填白 → 点输入框 / 点设置时边缘闪白边。
        // 挂 #060607 深刷：擦底也是深色，与岛体同色不可见。
        let brush = windows::Win32::Graphics::Gdi::CreateSolidBrush(
            windows::Win32::Foundation::COLORREF(0x070606),
        );
        if !brush.is_invalid() {
            windows::Win32::UI::WindowsAndMessaging::SetClassLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GCLP_HBRBACKGROUND,
                brush.0 as isize,
            );
        }
    }
    // 初始热区 = 胶囊默认位置（顶部居中），JS 启动后 reportHot 校准
    {
        let mut g = HOT_CSS.lock().unwrap();
        if g.is_none() {
            *g = Some((190.0, 6.0, 160.0, 44.0));
        }
    }
    apply_hot_region();
}

/// 静态轮廓 rgn = DOM 盒的外接**矩形**（CreateRectRgn，1-bit 只切直线边）。
/// 【2026-12-21 16:xx 锯齿白边根治】旧实现用 CreateRoundRectRgn 把圆角交给 1-bit rgn
/// 硬裁 + 外扩 1 物理 px 同色环模拟抗锯齿：1-bit 的圆弧是像素阶梯，外圈环色无论取
/// 本体色（黑边）还是中间调（灰白锯齿边）都掩盖不了台阶——真机上就是「严重锯齿白边」。
/// 现改为：rgn 只按外接矩形裁（直边无阶梯，作用仅限命中/点击穿透），圆角视觉完全
/// 交给 WebView2 在透明窗口上绘制的 CSS border-radius 抗锯齿圆弧（可见边缘 = AA）。
/// 圆角外的四个极小三角留在 rgn 内（≤ r²(1-π/4)，几 px 宽），仅影响角落点击命中，可忽略。
fn apply_hot_region() {
    let Some(hwnd) = hwnd() else { return };
    let Some((x, y, w, h)) = hot_rect() else { return };
    unsafe {
        let scale = dpi_scale(hwnd);
        let vl = (x * scale).floor() as i32;
        let vt = (y * scale).floor() as i32;
        let mut vr = ((x + w) * scale).ceil() as i32;
        let mut vb = ((y + h) * scale).ceil() as i32;
        if vr <= vl || vb <= vt {
            return;
        }
        let mut wr = RECT::default();
        let (max_w, max_h) = if GetWindowRect(hwnd, &mut wr).is_ok() {
            (
                (wr.right - wr.left).max(1) as i32,
                (wr.bottom - wr.top).max(1) as i32,
            )
        } else {
            (1080, 1520)
        };
        vr = vr.min(max_w);
        vb = vb.min(max_h);
        if vr <= vl || vb <= vt {
            return;
        }
        // 视觉盒向外扩 RGN_PAD 物理 px：rgn 的 1-bit 圆弧落在 CSS 抗锯齿弧线外侧的
        // 透明区，圆角边缘由 WebView CSS 抗锯齿完整绘制，彻底消除圆角锯齿。
        let l = (vl - RGN_PAD).clamp(0, (max_w - 2).max(0));
        let t = (vt - RGN_PAD).clamp(0, (max_h - 2).max(0));
        let r = (vr + RGN_PAD).clamp(l + 1, max_w);
        let b = (vb + RGN_PAD).clamp(t + 1, max_h);
        let rad = guard_rad(l, t, r, b, scale, RGN_PAD);
        set_rgn_box(hwnd, RgnBox { l, t, r, b, rad });
        // 静态 rgn 落定（收起→胶囊 / 展开→面板 / 宽度变化）时重压 DWM 边框，
        // 防止属性被重置后沿新轮廓画 1px 浅色边框（胶囊白弧线）
        suppress_dwm_border(hwnd);
        // 静态 rgn 落定后再清一次框架层（失活残留的 1px 激活态高光边框，见 refresh_frame_now）
        schedule_frame_refresh();
    }
}

/// 【2026-12-22 17:3x 白边残留根治】实测（hook 抓帧 + ctypes 验证）：
/// 点输入框 → set_input_mode(true) 激活窗口后，DWM 给窗口画 1px 激活态高光边框
/// （胶囊 rgn 顶/左缘 (225,255,255)/(221,239,246) 亮线）；点其他程序失活、收回成胶囊后
/// 这 1px 边框仍残留在合成层上并沿新 rgn 轮廓重画。DWMWA_BORDER_COLOR=NONE 重发、
/// SWP_FRAMECHANGED、EXSTYLE toggle、重设 rgn 全部无效；唯独 RedrawWindow 带
/// RDW_FRAME 重绘非客户区能清掉（实测 (225,255,255)→壁纸色，无残留）。
/// 不带 RDW_ALLCHILDREN：不碰 WebView2 子窗口，避免子窗口默认白底擦除闪白块。
fn refresh_frame_now(h: HWND) {
    unsafe {
        let _ = RedrawWindow(h, None, None, RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW);
    }
}

/// 失活 → DWM 同步框架层有延迟：立即 PostMessage 一次 + 60ms 后再清一次（窗口线程执行）
const WM_APP_FRAME: u32 = WM_APP + 0x52;

fn schedule_frame_refresh() {
    let Some(h) = hwnd() else { return };
    let raw = h.0 as isize;
    // 立即排到窗口消息队列（不阻塞调用线程）
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            h,
            WM_APP_FRAME,
            WPARAM(0),
            LPARAM(0),
        );
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        let h = HWND(raw as *mut _);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                h,
                WM_APP_FRAME,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

/// 应用一个圆角矩形 rgn（rgn 变化由 DWM 合成层直接裁形，无需也不得让 WebView2 重绘）。
/// 【2026-12-22 白框根治】旧实现在 rgn 变化时 `InvalidateRect + RedrawWindow(RDW_INVALIDATE
/// | RDW_ALLCHILDREN)` 顺带无效化窗口树——RDW_ALLCHILDREN 把 WebView2 子窗口一并拉进
/// WM_PAINT：子窗口在 DirectComposition 交出下一帧之前用自身默认白底擦除，页面里唯一的
/// 透明像素区（静态 rgn = 面板外接矩形后，圆角外侧四个 spandrel）被刷成白色楔形，持续
/// 到 Chromium 下一帧合成（数百 ms）→「点外收起后再点设置 / 日历输入框冒出白色条框」。
/// SetWindowRgn(hrgn, bRedraw=TRUE) 自带区域差集重绘，全程不触碰任何子窗口。
fn set_rgn_box(hwnd: HWND, bx: RgnBox) -> bool {
    if bx.r <= bx.l || bx.b <= bx.t {
        return false;
    }
    {
        let mut st = RGN_STATE.lock().unwrap();
        if *st == Some(bx) {
            return true;
        }
        *st = Some(bx);
    }
    unsafe {
        let w = (bx.r - bx.l).max(1);
        let h = (bx.b - bx.t).max(1);
        // rad<=1 = 静态矩形盒（圆角由 CSS 抗锯齿绘制）；rad>1 = 形变动画中的圆角轮廓
        let hrgn = if bx.rad <= 1 {
            CreateRectRgn(bx.l, bx.t, bx.r, bx.b)
        } else {
            let rad = bx.rad.min(w).max(2) & !1;
            CreateRoundRectRgn(bx.l, bx.t, bx.r, bx.b, rad.min(w).max(1), rad.min(h).max(1))
        };
        if hrgn.is_invalid() {
            return false;
        }
        if SetWindowRgn(hwnd, hrgn, BOOL(1)) == 0 {
            let _ = DeleteObject(HGDIOBJ(hrgn.0));
            return false;
        }
    }
    true
}

/// 形状形变动画（iOS 灵动岛式）：**rgn 只做矩形包络**，真正的圆角过渡由前端
/// 在 `#island` 上以 CSS `clip-path: inset(... round ...)` 逐帧绘制（由 WebView
/// 抗锯齿渲染，无 1-bit 阶梯锯齿）。Rust 侧只把窗口 rgn 立即扩成「当前 rgn ∪
/// 目标形状」的外接矩形，保证动画过程中 WebView 绘制的形状永远不被窗口裁切；
/// 动画结束前端调 set_hot_rect 上报静态轮廓，rgn 再收回为外扩圆角盒。
/// 目标 rect 为 CSS 像素；rad/ms/曲线由前端自用，此处保留以兼容调用签名。
#[tauri::command]
pub fn anim_hot_rect(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rad: f64,
    ms: u64,
    c1x: f64,
    c1y: f64,
    c2x: f64,
    c2y: f64,
) {
    let Some(hwnd) = hwnd() else { return };
    let _ = (rad, ms, c1x, c1y, c2x, c2y);
    // 热区立即切到终态（观者命中判定从动画起点就按终态形状）
    if let Ok(mut g) = HOT_CSS.lock() {
        *g = Some((x, y, w, h));
    }
    let scale = dpi_scale(hwnd);
    let mut wr = RECT::default();
    let (max_w, max_h) = unsafe {
        if GetWindowRect(hwnd, &mut wr).is_ok() {
            ((wr.right - wr.left).max(1), (wr.bottom - wr.top).max(1))
        } else {
            (1080, 1520)
        }
    };
    let tl = ((x * scale).floor() as i32).clamp(0, max_w - 2);
    let tt = ((y * scale).floor() as i32).clamp(0, max_h - 2);
    let tr = (((x + w) * scale).ceil() as i32).clamp(tl + 1, max_w);
    let tb = (((y + h) * scale).ceil() as i32).clamp(tt + 1, max_h);
    // 包络 = 当前 rgn 盒 ∪ 目标盒（矩形，rad=0）：动画期间不裁圆角
    let cur = *RGN_STATE.lock().unwrap();
    let (l, t, r, b) = match cur {
        Some(c) => (tl.min(c.l), tt.min(c.t), tr.max(c.r), tb.max(c.b)),
        None => (tl, tt, tr, tb),
    };
    let env = RgnBox {
        l: l.clamp(0, max_w - 2),
        t: t.clamp(0, max_h - 2),
        r: r.clamp(l + 1, max_w),
        b: b.clamp(t + 1, max_h),
        rad: 0,
    };
    let _ = set_rgn_box(hwnd, env);
    suppress_dwm_border(hwnd);
}

/// 仅扩大窗口 rgn 包络以容纳临时浮层（滚轮反馈条等），不触碰 HOT_CSS 命中判定。
/// 浮层消失后由前端 reportHotCapsuleLayout / navBarRgnReport 收回静态轮廓。
#[tauri::command]
pub fn grow_rgn(x: f64, y: f64, w: f64, h: f64) {
    let Some(hwnd) = hwnd() else { return };
    let scale = dpi_scale(hwnd);
    let mut wr = RECT::default();
    let (max_w, max_h) = unsafe {
        if GetWindowRect(hwnd, &mut wr).is_ok() {
            ((wr.right - wr.left).max(1), (wr.bottom - wr.top).max(1))
        } else {
            (1080, 1520)
        }
    };
    let tl = ((x * scale).floor() as i32).clamp(0, max_w - 2);
    let tt = ((y * scale).floor() as i32).clamp(0, max_h - 2);
    let tr = (((x + w) * scale).ceil() as i32).clamp(tl + 1, max_w);
    let tb = (((y + h) * scale).ceil() as i32).clamp(tt + 1, max_h);
    let cur = *RGN_STATE.lock().unwrap();
    let (l, t, r, b) = match cur {
        Some(c) => (tl.min(c.l), tt.min(c.t), tr.max(c.r), tb.max(c.b)),
        None => (tl, tt, tr, tb),
    };
    let env = RgnBox {
        l: l.clamp(0, max_w - 2),
        t: t.clamp(0, max_h - 2),
        r: r.clamp(l + 1, max_w),
        b: b.clamp(t + 1, max_h),
        rad: 0,
    };
    let _ = set_rgn_box(hwnd, env);
    suppress_dwm_border(hwnd);
}

/// 强制重绘（透明分层窗口"隐身"防线）：
/// 仅 RedrawWindow 全量子窗口同步重绘，【不做 SWP_FRAMECHANGED】——
/// FRAMECHANGED 会强制 DWM 重建合成链，新表面裸露白底一瞬，本身就是
/// 白闪触发器（"点一下闪一下"的教训：修复动作不能比病灶更频繁地
/// 触发重建）。FRAMECHANGED 仅保留在 render-check 自愈路径
/// （仅 force_recompose 自愈路径才用 recompose_impl 抖动）。
#[tauri::command]
pub fn force_repaint() {
    let Some(hwnd) = hwnd() else { return };
    unsafe {
        let _ = InvalidateRect(hwnd, None, true);
        let _ = RedrawWindow(
            hwnd,
            None,
            None,
            RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN,
        );
        // 不再 SetWindowPos(SWP_FRAMECHANGED)：该调用强制 DWM 重建合成链，
        // 新表面裸露白底——常规防线反而成了白闪来源
    }
}

/// 逐级加固版：FRAMECHANGED 无效时的高 1px 抖动，强制 WebView 重建设备面
/// （透明窗口隐身的终极唤醒手段）。
#[tauri::command]
pub fn force_recompose() {
    let Some(hwnd) = hwnd() else { return };
    recompose_impl(hwnd);
}

/// 尺寸抖动内核（启动补帧/意外隐身时唤醒合成面用，不参与正常交互路径）：
/// h → h+1 → h 两步 SetWindowPos 触发 DWM 重定向表面重建。
fn recompose_impl(hwnd: HWND) {
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        let _ = SetWindowPos(hwnd, None, r.left, r.top, w, h + 1, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = SetWindowPos(hwnd, None, r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = InvalidateRect(hwnd, None, true);
    }
}

fn hot_rect() -> Option<(f64, f64, f64, f64)> {
    *HOT_CSS.lock().unwrap()
}

/// 物理屏幕坐标是否落在当前热区内（hover 兜底用，换算回 hot_detail 语义）。
/// 含【贴顶条带护栏】：光标水平位置在热区内、垂直位置在热区上边 7 CSS px
/// 以内（含热区上缘缝隙）一律视为命中。
/// 护栏的存在理由（run126 日志铁证）：横条命中域 y 从 0 起、面板布局盒
/// y 从 2 起——两域之间有 y∈[0,2) 的缝隙。用户悬停横条时习惯把光标顶到
/// 屏幕最上沿（物理 y 0~3px），恰好落在缝里：
///   命中横条域 → watcher 850ms kick 展开 → 面板域不含缝 → 判"光标不在"
///   → 450ms force-collapse → 又命中横条域 → kick ……
/// 即"悬停小横条一直展开收回"的 1.5~2s 周期死循环（胶囊态同理：胶囊
/// 域 y=1 起，与面板域 y=2 起之间同样有缝）。护栏让两域判定在贴顶区
/// 同源，循环从机制上断根。
unsafe fn hot_contains(px: i32, py: i32) -> bool {
    let Some(hwnd) = hwnd() else { return false };
    let Some((hx, hy, hw, hh)) = hot_rect() else { return false };
    let mut origin = POINT::default();
    if !ClientToScreen(hwnd, &mut origin).as_bool() {
        return false;
    }
    let scale = dpi_scale(hwnd);
    let cx = (px - origin.x) as f64 / scale;
    let cy = (py - origin.y) as f64 / scale;
    let (pl, pt_, pr, pb) = *HIT_PAD.lock().unwrap();
    let in_x = cx >= hx - pl && cx <= hx + hw + pr;
    let inside = in_x && cy >= hy - pt_ && cy <= hy + hh + pb;
    // 贴顶容差收窄到 2 CSS px：小白条是为“不遮挡操作内容”而生，命中域只保留
    // 视觉横条本身 + 极小容差（旧 7px 会在横条上方形成隐形拦截带）
    let top_strip = in_x && cy >= hy - 2.0 && cy < hy;
    inside || top_strip
}

/// 指针监视线程：hover 兜底 + 离热区快速收回（点击穿透与 hover 命中已由
/// 热区 rgn 原生完成；旧 Alt 躲闪已改为热键 Ctrl+Alt+N 切导航条态）。
/// 兜底：Chromium 偶发丢失 mouseenter（实测约 12%，注入/合成事件场景更高），
/// 光标在热区驻留 850ms 仍未展开时通知前端强制展开，根治“偶发悬停无反应”。
pub fn spawn_watcher(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        use tauri::Emitter;
        let mut hover_ticks: u32 = 0;
        let mut kicked = false;
        // 收回兑底：光标离热区持续时长 + 本轮是否已发过收回事件
        let mut outside_since: Option<std::time::Instant> = None;
        let mut collapse_sent = false;
        // 光标全局坐标推送（胶囊默认内容「灵动的眼睛」瞳孔跟随）：位置变化才发
        let mut last_cur = (i32::MIN, i32::MIN);
        loop {
            unsafe {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    if (pt.x, pt.y) != last_cur {
                        last_cur = (pt.x, pt.y);
                        let _ = app.emit("cursor://pos", (pt.x, pt.y));
                    }
                    let in_hot = hot_contains(pt.x, pt.y);
                    // hover 兜底：驻留计数（33ms/tick，850ms ≈ 26 tick）
                    if in_hot {
                        hover_ticks = hover_ticks.saturating_add(1);
                        if hover_ticks == 26 && !kicked {
                            kicked = true;
                            let _ = app.emit("kick://hover", ());
                        }
                    } else {
                        hover_ticks = 0;
                        kicked = false;
                    }
                    // 收回兑底：rgn 裁剪下窗口在热区外对系统“不存在”，
                    // 鼠标移出后 Chromium 收不到任何事件（mouseleave 不触发），
                    // 前端只剩 8s idle 兑底——“收回反应慢”的根因。
                    // 面板态（热区高 > 100 CSS px ≠ 胶囊 30px）+ 光标在热区外
                    // 持续 450ms（左键按住 = 滚动条拖拽/拖面板，暂停计时）
                    // → emit force-collapse 让前端立即收回。
                    // 【唯一收回判定源】（450ms：JS mouseleave 路径删除后的
                    // 快速收回补偿）
                    let panel_now = matches!(hot_rect(), Some((_, _, _, hh)) if hh > 100.0);
                    let lbtn = GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000 != 0;
                    if in_hot {
                        outside_since = None;
                        collapse_sent = false;
                    } else if panel_now && !lbtn {
                        let since = *outside_since.get_or_insert(std::time::Instant::now());
                        if !collapse_sent
                            && since.elapsed() >= std::time::Duration::from_millis(450)
                        {
                            collapse_sent = true;
                            let _ = app.emit("force-collapse", ());
                        }
                    } else {
                        outside_since = None;
                    }
                    // （Alt 躲闪已下线：改为热键 Ctrl+Alt+N 切导航条态，见 spawn_hotkey）
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(33));
        }
    });
}

/// 全局热键：Ctrl+Alt+I 呼出/收起灵动岛（系统级拦截，不占用其他程序快捷键：
/// RegisterHotKey 注册后组合键只在注册者消息队列出现）。
/// 挂在后台线程的消息队列上（hwnd=None，无需窗口）——云桌面下窗口消息
/// 钩子不可靠，线程队列最稳。被托盘隐藏时先恢复显示再通知前端切换。
pub fn spawn_hotkey(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        use tauri::Emitter;
        const HK_TOGGLE: i32 = 1;
        const HK_NAV: i32 = 2;
        unsafe {
            // MOD_NOREPEAT：按住不重触发
            let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
            if let Err(e) = RegisterHotKey(None, HK_TOGGLE, mods, VK_I.0 as u32) {
                eprintln!("[inkrock][hotkey] register fail: {e}");
                return;
            }
            // 热键 2：Ctrl+Alt+N → 胶囊任意状态切导航条态（原 Alt 躲闪的替代）
            if let Err(e) = RegisterHotKey(None, HK_NAV, mods, VK_N.0 as u32) {
                eprintln!("[inkrock][hotkey] nav register fail: {e}");
            } else {
                eprintln!("[inkrock][hotkey] Ctrl+Alt+N registered");
            }
            eprintln!("[inkrock][hotkey] Ctrl+Alt+I registered");
            let mut msg = MSG::default();
            loop {
                // GetMessage 返回 >0=取到消息 0=WM_QUIT（不会发生） -1=错误
                if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                    break;
                }
                if msg.message == WM_HOTKEY {
                    match msg.wParam.0 as i32 {
                        HK_NAV => {
                            // Ctrl+Alt+N 独立闸门（设置「热键切小白条」开关）
                            if !NAVKEY_ENABLED.load(Ordering::SeqCst) {
                                continue;
                            }
                            // 导航条热键：托盘隐藏时先恢复
                            if let Some(h) = hwnd() {
                                if !IsWindowVisible(h).as_bool() {
                                    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOW};
                                    let _ = ShowWindow(h, SW_SHOW);
                                    let _ = InvalidateRect(h, None, true);
                                }
                            }
                            eprintln!("[inkrock][hotkey] nav toggled");
                            let _ = app.emit("hotkey://nav", ());
                        }
                        _ => {
                            // Ctrl+Alt+I 闸门（设置「全局热键 Ctrl+Alt+I」开关）
                            if !HOTKEY_ENABLED.load(Ordering::SeqCst) {
                                continue;
                            }
                            eprintln!("[inkrock][hotkey] toggled");
                            // 托盘隐藏时先恢复
                            if let Some(h) = hwnd() {
                                if !IsWindowVisible(h).as_bool() {
                                    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOW};
                                    let _ = ShowWindow(h, SW_SHOW);
                                    let _ = InvalidateRect(h, None, true);
                                }
                            }
                            let _ = app.emit("hotkey://toggle", ());
                        }
                    }
                }
            }
            let _ = UnregisterHotKey(None, HK_TOGGLE);
            let _ = UnregisterHotKey(None, HK_NAV);
        }
    });
}

/* 小白条态窗口贴合屏幕物理顶端：锚点姿态窗口 y=6 物理（胶囊 1px CSS 悬浮语义），
   横线态 wants y=0（真贴边）。navOn 调 on=true，navOff（回胶囊）调 on=false
   恢复锚点摆位。展开/收回过程中不动窗口（横线用户窗口一直在 y=0）。 */
#[tauri::command]
pub fn nav_flush(on: bool) {
    let Some(hwnd) = hwnd() else { return };
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        if on && r.top != 0 {
            let _ = SetWindowPos(hwnd, None, r.left, 0, 0, 0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            eprintln!("[inkrock][nav] flush top 0→ (was {})", r.top);
        } else if !on {
            apply_anchor_pos();
        }
    }
}

/// 前端上报热区（视口内 CSS 像素；物理换算在 apply_hot_region 内完成）。
#[tauri::command]
pub fn set_hot_rect(x: f64, y: f64, w: f64, h: f64) {
    if let Ok(mut g) = HOT_CSS.lock() {
        *g = Some((x, y, w, h));
    }
    apply_hot_region();
}

#[tauri::command]
pub fn dbg_ping(tag: String) {
    eprintln!("[inkrock] ping: {tag}");
    // 形态诊断日志（只记状态转换 tag，不含通知正文）：复现「白/浅灰横条」时
    // 看 %TEMP%\inkrock-shape.log 即可定位是哪条路径漏清 stageon/裁剪
    use std::io::Write;
    if let Ok(dir) = std::env::var("TEMP") {
        let p = std::path::Path::new(&dir).join("inkrock-shape.log");
        if let Ok(m) = std::fs::metadata(&p) {
            if m.len() > 256 * 1024 { let _ = std::fs::remove_file(&p); }
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let _ = writeln!(f, "{ms} {tag}");
        }
    }
}

#[tauri::command]
pub fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}

/// 用当前窗口尺寸 + 锚点重摆窗口位置（不动尺寸）
fn apply_anchor_pos() {
    let Some(hwnd) = hwnd() else { return };
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let (ax, ay) = *ANCHOR.lock().unwrap();
        let scale = dpi_scale(hwnd);
        let x = ax - (r.right - r.left) / 2;
        let y = (ay as f64 - CAP_TOP_CSS * scale).round() as i32;
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// 画布尺寸命令：窗口尺寸已改为【启动时一次固定】（容纳最大视图 + 阴影余量），
/// 展开收起不再 resize——每次 resize 都会让 WebView 重新合成至少 1 帧，
/// 这是"展开收回闪烁"的根源。窗口固定后展开/收起纯 CSS transform，
/// 零重排零闪烁；透明区域靠穿透机制不挡鼠标。本命令保留为 no-op，
/// 供前端旧调用兼容。
#[tauri::command]
pub fn set_canvas(_w: f64, _h: f64) {}

/// 拖拽移动：前端传 CSS 像素增量，这里换算物理、夹屏幕、立即摆位、持久化
#[tauri::command]
pub fn move_window(dx: f64, dy: f64) {
    let Some(hwnd) = hwnd() else { return };
    let scale = dpi_scale(hwnd);
    {
        let mut a = ANCHOR.lock().unwrap();
        a.0 += (dx * scale).round() as i32;
        a.1 += (dy * scale).round() as i32;
        clamp_anchor(&mut a);
        crate::config::set_pos(a.0, a.1);
    }
    apply_anchor_pos();
}

/// 一键恢复默认居中
#[tauri::command]
pub fn reset_anchor() {
    {
        let mut a = ANCHOR.lock().unwrap();
        let (sw, _) = screen_size();
        *a = (sw / 2, 6 + (CAP_TOP_CSS * 1.75) as i32);
        crate::config::clear_pos();
    }
    apply_anchor_pos();
}

/// 同步全量重绘（InvalidateRect + RedrawWindow RDW_INVALIDATE|RDW_UPDATENOW|
/// RDW_ALLCHILDREN）。用途：把 DWM 在激活/抢前台瞬间补画的"标题栏残影"刷掉
/// （12-22 实测：点日历输入框 → set_input_mode(true) 激活窗口后，DWM 会在
/// 我们的 rgn 内补画一层浅蓝标题栏（180,218,255），面板体盖住了它，只有
/// 圆角外侧 spandrel 露出来 = 顶角白色/浅蓝镶边；高帧采样 150ms 内可见，
/// 本函数一调即恢复透出桌面壁纸，且全程 0 白闪帧）。
/// 激活后追刷残影：由 set_input_mode 的追刷线程 PostMessage 到窗口线程、
/// 在窗口线程原地 RedrawWindow（跨线程直接 RedrawWindow 走 SendMessage，
/// 会被前台聚焦时的消息队列排队 ~20ms，肉眼可见 1~2 帧残影）。
const WM_APP_FLUSH: u32 = WM_APP + 0x51;

unsafe fn flush_repaint_now(hwnd: HWND) {
    let _ = InvalidateRect(hwnd, None, true);
    let _ = RedrawWindow(
        hwnd,
        None,
        None,
        RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN,
    );
}

/// 键盘输入模式：输入框 focus 时摘 NOACTIVATE 并前置窗口（键盘输入才会进来
/// ——待办/日历/城市输入的根因），blur 后恢复不抢焦点。
/// 只用 SetForegroundWindow（异步投递消息，不会挂起）；不调 SetFocus——
/// 跨线程 SetFocus 需要 AttachThreadInput，会与 WebView2 线程互等造成死锁
/// （实测：待办输入时整个程序卡死就是它）。
/// 【2026-12-22 残影根治·常驻圆角】rgn 展开态恒为圆角（见 guard_rad），激活时
/// DWM 补画的标题栏残影被 rgn 物理裁掉，无需再追刷重绘；blur 也不再切回矩形
/// ——"blur 后窗口仍在前台（GetForegroundWindow==hwnd）+ 矩形 rgn"正是点空白/
/// 切视图还能看到残影的窗口期。
#[tauri::command]
pub fn set_input_mode(on: bool) {
    let Some(hwnd) = hwnd() else { return };
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let target = if on {
            style & !(WS_EX_NOACTIVATE.0 as isize)
        } else {
            style | WS_EX_NOACTIVATE.0 as isize
        };
        if target != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, target);
        }
        if on {
            let _ = SetForegroundWindow(hwnd);
        }
    }
    // 激活/失活与 EXSTYLE 变更都会重算 DWM 框架 → 重压边框
    suppress_dwm_border(hwnd);
    // 失活（blur/收回）后 DWM 留下的 1px 高光边框残留 → RDW_FRAME 清掉
    if !on {
        schedule_frame_refresh();
    }
}

/// 跳转期间隐藏/恢复灵动岛（白色长方形根治·物理方案）：
/// 点击消息卡跳转 QQ/微信时，目标程序抢前台触发 DWM 重建整个合成树，
/// 置顶的岛被连带刷新——透明表面裸露白色一瞬（QQ 到达后盖住即消失，
/// 用户实证）。隐藏期间岛的合成面【物理上不存在】，白闪无从发生；
/// 目标窗口弹出动画完成后（900ms）恢复显示，岛以完整渲染帧直接出现。
/// 恢复时 Chromium 重新上帧（完整内容），不经过裸露中间态。
#[tauri::command]
pub fn set_island_visibility(hidden: bool) {
    let Some(h) = hwnd() else { return };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, SW_SHOW};
        let cmd = if hidden { SW_HIDE } else { SW_SHOW };
        let _ = ShowWindow(h, cmd);
        let state = if hidden { "hidden" } else { "shown" };
        eprintln!("[inkrock][jump] island {}", state);
    }
}

/// 安装"点击不激活"护栏（WM_MOUSEACTIVATE → MA_NOACTIVATE）：
/// 鼠标点击本窗口时 Windows 会尝试激活它（手势驱动的激活）——Chromium
/// 处理点击手势的同时顶层成前台 → DWM 激活态转换重建透明合成层 →
/// 窗口表面（含 rgn 外白色 WebView 底）裸露一瞬 = "点击消息卡片闪现
/// 白色长方形"（点击出现、QQ 到达后消失，用户实证）。MA_NOACTIVATE
/// 让点击不激活窗口：点击照常传给 Chromium（卡片跳转不受影响），
/// 显式激活路径（set_input_mode 输入框激活）不受影响——只挡手势激活。
/// 这是置顶覆盖窗口的 Win32 标准做法。
pub fn install_no_activate_guard() {
    let Some(h) = hwnd() else { return };
    unsafe {
        let _ = SetWindowSubclass(h, Some(island_subclass_proc), 1, 0);
        eprintln!("[inkrock][guard] WM_MOUSEACTIVATE->MA_NOACTIVATE installed");
    }
}

unsafe extern "system" fn island_subclass_proc(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _rd: usize,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    // 【run151 回归修复】窗口内容 100% 由 WebView 绘制：直接剥夺系统
    // 的背景擦除权（WM_ERASEBKGND）与非客户区绘制权（WM_NCPAINT）。
    // 这样无论 DWM/合成层在激活、rgn 变更、样式变更时重建多少次，
    // 系统都不可能在这块窗口上画出任何底色（白底矩形由此路径彻底断绝）。
    if msg == WM_ERASEBKGND {
        return LRESULT(1); // 声称已擦除，实际不画任何像素
    }
    if msg == WM_NCPAINT {
        return LRESULT(0);
    }
    if msg == WM_APP_FLUSH {
        unsafe { flush_repaint_now(h) };
        return LRESULT(0);
    }
    // 重绘非客户区框架：清除失活后残留的 1px 激活态高光边框（白边）
    if msg == WM_APP_FRAME {
        refresh_frame_now(h);
        return LRESULT(0);
    }
    // 【胶囊白弧线】激活/失活、样式变更、主题/合成变更都会让 DWM 重置边框属性
    // 并按新轮廓补画 1px 浅色边框 → 处理完这些消息后立即重压 border=none。
    const WM_ACTIVATE: u32 = 0x0006;
    const WM_NCACTIVATE: u32 = 0x0086;
    const WM_STYLECHANGED: u32 = 0x007D;
    const WM_THEMECHANGED: u32 = 0x031A;
    const WM_DWMCOMPOSITIONCHANGED: u32 = 0x031E;
    if matches!(
        msg,
        WM_ACTIVATE | WM_NCACTIVATE | WM_STYLECHANGED | WM_THEMECHANGED | WM_DWMCOMPOSITIONCHANGED
    ) {
        // 先压属性再让默认过程处理：激活时 DefWindowProc/系统会按"非客户区可渲染"
        // 补画激活态标题栏带（浅蓝 180,218,255，见 suppress_dwm_border 注释），
        // NCRENDERING_POLICY=DISABLED 先行才压得住；DefSubclassProc 之后再补压一次，
        // 覆盖本消息内可能被系统打回的属性值。
        suppress_dwm_border(h);
        let r = unsafe { DefSubclassProc(h, msg, w, l) };
        suppress_dwm_border(h);
        // 激活/失活都会让 DWM 重画 1px 框架高光边；失活后残留需 RDW_FRAME 重绘清掉
        schedule_frame_refresh();
        return r;
    }
    // 【已回退 run154】WM_NCCALCSIZE 拦截会让 WebView2 宿主拿到错误客户区，
    // 渲染窗 Chrome_WidgetWin_0 被压成 0x0 → 胶囊整个不见（16:07 编译后实测）。
    // 白条问题另案处理，此处先恢复渲染。
    DefSubclassProc(h, msg, w, l)
}

/// 剥除主窗口标题栏样式（白闪窗体的根源治理）：
/// Tauri decorations(false) 只是让 DWM「平时不画」标题栏，但窗口样式
/// 仍带 WS_CAPTION|WS_SYSMENU|MIN/MAXBOX——DWM 重建合成层的一瞬
/// （抢前台/改 EXSTYLE 触发）会把完整标准框架裸露出来：白色 client 区 +
/// 标题文字 "InkRock Island" + 右上角最小化/最大化/关闭三按钮（真机
/// 窗口树检测实证 style=0x14cb0000 含 CAPTION）。剥掉这些样式位后
/// DWM 不再视其为带框窗口，重建时无标题栏可画，白色窗体（含三按钮
/// 和 "Ink..." 标题字）从根上消失。WS_THICKFRAME 一并剥（窗口尺寸
/// 恒定，无需系统 resize 边框）。
/// C 方案：把 DWM 画出的标准框架染成岛体同色（#060607）。
/// 白条实拍带 "…ock" 标题残字 + 太阳图标——这是 DWM 在抢前台重建
/// 合成层时画出的标准 caption/border，不是 WebView 擦底（B 方案缩
/// rgn / 调时机均无效即反证）。本函数用 DWMWA_CAPTION_COLOR /
/// BORDER_COLOR / TEXT_COLOR 把框架、边框、标题字全染成岛色，
/// 即便 DWM 把框架画出来，肉眼看到的也是与岛体融为一体的深色块。
/// 属性不支持的系统（Win11 21H2 以下）静默忽略，保留原行为。
/// 去除 DWM 窗口边框 + 圆角（白边根治·全局）：
/// Win11 的 DWM 会给顶层窗口沿窗口形状画 1px 边框（默认配色/激活态下接近白色）。
/// 点日历输入框时 set_input_mode(true) 把窗口提为前台（SetForegroundWindow），
/// 激活态边框随 rgn 圆角出现；收回面板后窗口仍在前台 → 胶囊圆角外圈残留一圈白边
/// （截图实证：15:33 胶囊左上弧白线）。DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE
/// 让 DWM 不画边框；DWMWA_WINDOW_CORNER_PREFERENCE = Don'tRound 避免 DWM 圆角
/// 与 SetWindowRgn 打架；同时声明深色模式避免系统按浅色主题选边框配色。
/// 旧系统不支持该属性时静默忽略（Win11 22H2+ 起支持）。
/// 【2026-12-22 胶囊白弧线·根治补充】DWMWA_BORDER_COLOR=NONE 会被 DWM 重置：
/// 实测 set_backdrop 里的 SetWindowCompositionAttribute（ACCENT_POLICY state=0）、
/// 窗口激活/失活（点日历输入框 set_input_mode → SetForegroundWindow → 点外失焦）、
/// 样式/主题变更都会把边框属性打回默认。此时若 rgn 是小尺寸 pill（v187 起胶囊
/// 静态 rgn 就是 pill），DWM 沿 rgn 轮廓补画的 1px 浅色边框（≈221,238,253）就会
/// 变成胶囊左上沿一道白弧线（老曹截图实证）；而面板态 rgn 圆角外有 CSS 黑体盖住、
/// 矩形态 corners 是透明角，所以只在小尺寸 pill 上显形 =「QQ 等没有，日历收回有」。
/// 处理：把下发逻辑抽成 suppress_dwm_border()，在属性可能被重置的所有事件点重发
/// （set_backdrop 之后 / set_input_mode 之后 / 静态 rgn 上报 / 激活·样式·主题消息）。
pub fn suppress_dwm_border(h: HWND) {
    use std::sync::atomic::AtomicBool;
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
            DWMWA_NCRENDERING_POLICY, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMNCRENDERINGPOLICY, DWMWCP_DONOTROUND,
            DWMNCRP_DISABLED,
        };
        let none: u32 = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_BORDER_COLOR,
            std::ptr::addr_of!(none).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        let corner = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::addr_of!(corner).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::addr_of!(dark).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        // 【2026-12-25 输入框激活顶角闪浅蓝白边】窗口被激活（点日历输入框 →
        // set_input_mode(true) 摘 NOACTIVATE + SetForegroundWindow）时，DWM 会在
        // 窗口表面之下补画一条激活态浅蓝标题栏带（实测像素 (180,218,255) /
        // 右角 (207,238,255)）。面板体盖住了它，但 rgn 为了给 CSS 圆角抗锯齿留
        // 余量外扩了 RGN_PAD(4 物理 px)，圆角外侧那圈透明环会把它露出来 = 顶角
        // 左右白/浅蓝弧线（老曹截图实证：弧宽 1~4 物理 px，只在顶部标题栏高度内）。
        // DWMWA_BORDER_COLOR=NONE 只管 1px 边框，管不住这块标题栏；把非客户区渲染
        // 整个关掉（DWMNCRP_DISABLED：DWM 只画客户区）才是对应开关。
        let nc_policy = DWMNCRENDERINGPOLICY(DWMNCRP_DISABLED.0);
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_NCRENDERING_POLICY,
            std::ptr::addr_of!(nc_policy).cast(),
            std::mem::size_of::<DWMNCRENDERINGPOLICY>() as u32,
        );
    }
    BUSY.store(false, Ordering::SeqCst);
}

pub fn kill_dwm_frame() {
    let Some(h) = hwnd() else { return };
    suppress_dwm_border(h);
    eprintln!("[inkrock][dwm] border=none corner=donotround");
}

pub fn strip_caption() {
    let Some(hwnd) = hwnd() else { return };
    unsafe {
        // 顶层主窗口类背景刷染黑：DWM 激活态转换（点击手势激活/抢前台）
        // 重建顶层合成层时，主窗口用自身窗口类的【白色】背景刷擦底一瞬
        // ——"胶囊后面闪现 inkrock island 白色主窗体"的直接根因。
        // 子窗口此前已染黑（darken_webview_children），顶层窗口类背景刷
        // 此前未处理，补上闭环。刷归窗口类所有（进程生命周期内有效）。
        // [逐层摘除验证 第2步] 复核完成（真凶是 #capShade 已删）→ 恢复深色刷：
        // 擦底/重合成瞬间不再闪白边（见 init_window 同款说明）
        use windows::Win32::Graphics::Gdi::CreateSolidBrush;
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::UI::WindowsAndMessaging::{GCLP_HBRBACKGROUND, SetClassLongPtrW};
        let brush = CreateSolidBrush(COLORREF(THEME_COLOR.load(Ordering::SeqCst))); // 跟随当前主题底色
        let _ = SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush.0 as isize);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let strip = WS_CAPTION.0 as isize | WS_SYSMENU.0 as isize | WS_THICKFRAME.0 as isize
            | WS_MINIMIZEBOX.0 as isize | WS_MAXIMIZEBOX.0 as isize;
        let target = style & !strip;
        if target != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, target);
            // FRAMECHANGED 让 DWM 重新计算非客户区（样式变更生效）
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            eprintln!("[inkrock][flash] caption stripped (style {:#x} -> {:#x})", style, target);
        } else {
            eprintln!("[inkrock][flash] caption already stripped");
        }
    }
}

/// WebView2 子窗口背景刷治理：抢前台/改窗口样式会触发 DWM 重建合成层，
/// 子窗口（Chrome_WidgetWin 等）重建的一瞬用自己窗口类的【白色】背景刷
/// 擦底——即"白色矩形闪现（像整个窗体白了一下）"的根因。
/// 用 SetClassLongPtr(GCLP_HBRBACKGROUND) 把这些子窗口类的擦除刷换成
/// 主题黑（#060607），重建时露出的是黑色而非白色，肉眼不可见。
/// WebView2 子窗口在启动后异步创建，重试扫描直到找到为止。
struct DarkenCtx {
    brush: HBRUSH,
    hit: usize,
}
unsafe impl Send for DarkenCtx {}
unsafe extern "system" fn enum_child_darken(hwnd: HWND, lp: LPARAM) -> BOOL {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, SetClassLongPtrW, GCLP_HBRBACKGROUND};
    // 【回滚记录】子窗口 NOACTIVATE 实验证明无法阻止 hover 激活顶层
    // （岛前台依旧），已撤除——子窗口仅改类背景刷，不动 exstyle。
    let ctx = &mut *(lp.0 as *mut DarkenCtx);
    let mut cls = [0u16; 64];
    let n = GetClassNameW(hwnd, &mut cls);
    let name = String::from_utf16_lossy(&cls[..n as usize]);
    if name.starts_with("Chrome_WidgetWin") || name.contains("Chrome_RenderWidget") || name.contains("WebView") {
        let cur = unsafe { SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, ctx.brush.0 as isize) };
        let _ = cur;
        eprintln!("[inkrock][flash] darken class '{name}'");
        ctx.hit += 1;
    }
    BOOL(1) // 继续枚举
}
pub fn darken_webview_children(root: HWND) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Gdi::CreateSolidBrush;
    let root_raw = root.0 as isize; // HWND 是裸指针：转 isize 携带进线程（线程内重建）
    std::thread::spawn(move || {
        let root = HWND(root_raw as *mut _);
        for attempt in 0..40 {
            // 颜色跟随当前主题（THEME_COLOR）：亮色主题下子窗口刷子必须同步为浅色，
            // 否则圆角抗锯齿边缘与黑底混合出黑色阶梯描边
            let col = THEME_COLOR.load(Ordering::SeqCst);
            let brush = unsafe { CreateSolidBrush(COLORREF(col)) };
            let mut ctx = DarkenCtx { brush, hit: 0 };
            unsafe {
                let ctx_ptr: *mut DarkenCtx = &mut ctx;
                let _ = EnumChildWindows(root, Some(enum_child_darken), LPARAM(ctx_ptr as isize));
            }
            if ctx.hit >= 2 {
                // 已处理≥2 个子孙窗口：刷已挂到各窗口类上（进程生命周期内生效）
                eprintln!("[inkrock][flash] webview children darkened (attempt {}, {} windows)", attempt + 1, ctx.hit);
                return;
            }
            // WebView2 尚未建出子窗口——重试
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        eprintln!("[inkrock][flash] give up darkening (no webview children found)");
    });
}

/// 音量控制：系统媒体键（VK_VOLUME_UP/DOWN/MUTE）经 SendInput 注入，
/// 全局作用于默认播放设备（与键盘音量键同效，系统自带 OSD 反馈）。
/// SMTC 不含音量语义，故走键盘模拟而非媒体会话接口。
#[tauri::command]
pub fn volume_key(action: String) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
    };
    let vk = match action.as_str() {
        "volup" => VK_VOLUME_UP,
        "voldown" => VK_VOLUME_DOWN,
        "mute" => VK_VOLUME_MUTE,
        _ => return,
    };
    let press = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: Default::default(),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let release = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(&[press, release], std::mem::size_of::<INPUT>() as i32);
    }
}

/// 悬停胶囊滚轮调音量：Core Audio 主音量，delta=+1/-1 为 5% 步进，
/// delta=0 只读当前百分比。返回 None 表示系统无默认音频输出设备。
#[tauri::command]
pub fn audio_level(delta: i32) -> Option<u32> {
    use windows::Win32::Media::Audio::{
        eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, CLSCTX_ALL};
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let inited = hr.is_ok();
        let enumr: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = enumr.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;
        let cur = vol.GetMasterVolumeLevelScalar().ok()?;
        let mut next = cur;
        if delta != 0 {
            next = (cur + delta as f32 * 0.05).clamp(0.0, 1.0);
            if vol.SetMasterVolumeLevelScalar(next, std::ptr::null()).is_err() {
                if inited { CoUninitialize(); }
                return None;
            }
            next = vol.GetMasterVolumeLevelScalar().unwrap_or(next);
        }
        if inited { CoUninitialize(); }
        Some((next * 100.0).round() as u32)
    }
}

/// 悬停胶囊滚轮调亮度：主显示器 DDC/CI 亮度，delta=+1/-1 步进 5%，
/// delta=0 只读当前百分比。台式机/不支持 DDC 的显示器返回 None，前端优雅降级。
#[tauri::command]
pub fn brightness_step(delta: i32) -> Option<u32> {
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetPhysicalMonitorsFromHMONITOR,
        SetMonitorBrightness, PHYSICAL_MONITOR,
    };
    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
    unsafe {
        let hmon = MonitorFromWindow(hwnd()?, MONITOR_DEFAULTTOPRIMARY);
        let mut arr = [PHYSICAL_MONITOR::default(); 1];
        let _ = GetPhysicalMonitorsFromHMONITOR(hmon, &mut arr);
        let hpm = arr[0].hPhysicalMonitor; // packed struct：先拷值再取引用，避免未对齐 UB
        if hpm.is_invalid() { return None; }
        let mut min = 0u32;
        let mut cur = 0u32;
        let mut max = 0u32;
        if GetMonitorBrightness(hpm, &mut min, &mut cur, &mut max) == 0 {
            let _ = DestroyPhysicalMonitors(&mut arr);
            return None;
        }
        let step = ((max.saturating_sub(min)) / 20).max(1);
        let next = (cur as i64 + delta as i64 * step as i64).clamp(min as i64, max as i64) as u32;
        let ok = if delta == 0 { true } else { SetMonitorBrightness(hpm, next) != 0 };
        let pct = if max > min { (next - min) * 100 / (max - min) } else { 100 };
        let _ = DestroyPhysicalMonitors(&mut arr);
        if ok { Some(pct) } else { None }
    }
}

/// EnumWindows 回调上下文（focus_app 用）
struct FindCtx {
    pid: u32,
    found: isize,   // 可见主窗口（最优）
    fallback: isize, // 第一个同进程窗口（最小化兜底）
}

unsafe extern "system" fn find_pid_window_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut FindCtx);
    let mut wp = 0u32;
    windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut wp));
    if wp != ctx.pid || wp == 0 {
        return BOOL(1);
    }
    let visible = IsWindowVisible(hwnd).as_bool();
    let mut r = RECT::default();
    let sizable =
        GetWindowRect(hwnd, &mut r).is_ok() && (r.right - r.left) > 60 && (r.bottom - r.top) > 40;
    if visible && sizable {
        ctx.found = hwnd.0 as isize;
        return BOOL(0); // 可见主窗口，枚举停止
    }
    if ctx.fallback == 0 {
        ctx.fallback = hwnd.0 as isize; // 兜底记录
    }
    BOOL(1)
}

/// 通知点击时 pid 缺失的兜底唤起（notification card 无 pid 时前端调用）
#[tauri::command]
pub fn focus_by_name(name: String) -> bool {
    focus_process_by_name(&[&name])
}

/// 激活指定进程的主窗口（通知卡片点击跳转源程序）
#[tauri::command]
pub fn focus_app(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let mut ctx = FindCtx { pid, found: 0, fallback: 0 };
    unsafe {
        let lparam = LPARAM(&mut ctx as *mut FindCtx as isize);
        let _ = EnumWindows(Some(find_pid_window_cb), lparam);
    }
    let target = if ctx.found != 0 { ctx.found } else { ctx.fallback };
    if target == 0 {
        return false;
    }
    activate_window(HWND(target as *mut _))
}

/// 前置 + 还原窗口（共用）
pub fn activate_window(hwnd: HWND) -> bool {
    // 【白条根治 cloak 方案】抢前台前把本岛从 DWM 合成树摘掉，前台切换
    // + 目标程序激活动画期间 DWM 看不到本岛，无从画它的标准框架（白条）。
    // 与 opacity=0 的区别：那只是像素透明、窗口仍在树内，DWM 照样画框架。
    // 延时解除用独立线程，不阻塞调用方；CLOAK_RELEASE_MS 后岛原样回来。
    // [白条已由 force_repaint 处理] 去掉 cloak：抢前台前 cloak 120ms 会把
    // 窗口从 DWM 合成树摘掉，屏幕上岛会消失闪一下——点击闪烁的直接来源。
    // cloak_island(true);
    // std::thread::spawn(|| {
    //     std::thread::sleep(std::time::Duration::from_millis(CLOAK_RELEASE_MS));
    //     cloak_island(false);
    // });
    // 【run151 回归修复】此处曾在每次切前台前调用 darken_dwm_frame()
    // 重染 DWM 框架属性。DwmSetWindowAttribute 本身会让 DWM 立即重绘
    // 该窗口框架——等于每次点卡跳转都由我们自己再触发一次合成层重建，
    // 白矩形闪现它有直接责任。框架色在启动时已染过一次，运行期不再碰。
    unsafe {
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId, ShowWindow, SW_RESTORE, SW_SHOW,
        };
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = ShowWindow(hwnd, SW_SHOW);
        // 前台锁：本岛 WS_EX_NOACTIVATE 永不成为前台，直接
        // SetForegroundWindow 会被系统拒绝；把当前线程挂到前台线程的
        // 输入队列再置前，绕过前台锁定（经典 AttachThreadInput 手法）
        let fg_tid = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let our_tid = GetCurrentThreadId();
        let attached = fg_tid != 0 && fg_tid != our_tid
            && AttachThreadInput(our_tid, fg_tid, true).as_bool();
        let ok = SetForegroundWindow(hwnd).as_bool();
        if attached {
            let _ = AttachThreadInput(our_tid, fg_tid, false);
        }
        ok
    }
}

/// 按进程映像名关键词找主窗口并激活（音频"进入播放器"用）
/// 返回 true=已激活；false=没找到匹配窗口
pub fn focus_process_by_name(keywords: &[&str]) -> bool {
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    struct ScanCtx<'a> {
        kw: &'a [&'a str],
        found: isize,
    }
    unsafe extern "system" fn scan_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut ScanCtx);
        if ctx.found != 0 {
            return BOOL(0);
        }
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        // 最小化窗口（iconic）伪尺寸极小（QQ 收到任务栏后 158×26），会被
        // 下方宽度过滤筛掉——「点 QQ 没反应」的根因；activate_window 的
        // SW_RESTORE 本就能还原最小化窗口，所以 iconic 直接放行进名匹配
        let iconic = IsIconic(hwnd).as_bool();
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() || ((r.right - r.left) < 200 && !iconic) {
            return BOOL(1);
        }
        let mut pid = 0u32;
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = windows::Win32::Foundation::CloseHandle(h);
            if ok {
                let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
                if path.contains("qq.exe") {
                    // 诊断：QQ 窗口枚举链路（「点 QQ 没反应」排查）
                    eprintln!(
                        "[inkrock][scan] qq hwnd={:?} iconic={} w={} path={path}",
                        hwnd.0,
                        iconic,
                        r.right - r.left
                    );
                }
                if ctx.kw.iter().any(|k| path.contains(&k.to_lowercase())) {
                    // 关键词同步小写：path 已 to_lowercase，原样 "QQ.exe" 永远
                    // 匹配不上（L2 按名兜底整体失效的根因）
                    eprintln!("[inkrock][scan] match hwnd={:?} path={}", hwnd.0, path);
                    ctx.found = hwnd.0 as isize;
                    return BOOL(0);
                }
            } else {
                eprintln!("[inkrock][scan] qname fail pid={pid}");
            }
        } else {
            eprintln!("[inkrock][scan] openprocess fail pid={pid}");
        }
        BOOL(1)
    }
    let mut scan = ScanCtx { kw: keywords, found: 0 };
    unsafe {
        let lparam = LPARAM(&mut scan as *mut ScanCtx as isize);
        let _ = EnumWindows(Some(scan_cb), lparam);
    }
    if scan.found == 0 {
        return false;
    }
    activate_window(HWND(scan.found as *mut _))
}
