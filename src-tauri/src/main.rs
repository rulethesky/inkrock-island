// 墨岩灵动岛 · Tauri 2 入口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_spec;
mod autostart;
mod bt;

#[tauri::command]
fn autostart_get() -> bool {
    autostart::is_enabled()
}

#[tauri::command]
fn autostart_set(app: tauri::AppHandle, on: bool) -> Result<bool, String> {
    let r = autostart::set_enabled(on);
    eprintln!("[inkrock][autostart-set] on={on} -> {r:?}");
    // 同步托盘菜单勾选态（设置页与托盘开关共用同一份注册表真值）
    if let Ok(actual) = &r {
        if let Some(items) = app.try_state::<TrayAuto>() {
            let _ = items.0.set_checked(*actual);
        }
    }
    r
}
mod clip;
mod config;
mod downloads;
mod geo;
mod gesture;
mod health;
mod holidays;
mod lunar;
mod notif;
mod power;
mod privacy;
mod ptp;
mod smtc;
mod sound;
mod sysinfo;
mod usb;
mod weather;
mod win;
mod wxr;

use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem},
    tray::TrayIconBuilder,
    Emitter, Manager, WebviewUrl, WebviewWindowBuilder,
};

/// 托盘勾选项（跨线程共享：菜单项内部是 Arc，Send+Sync）
struct TrayAuto(CheckMenuItem<tauri::Wry>);

/// 设置视图「关于·通道状态」：四路通道健康度透明化（不再让用户猜
/// 为什么某个功能不工作——环境限制如实展示）
#[derive(serde::Serialize)]
struct ChannelStatus {
    notif: bool,   // 通知平台监听授权
    wx: bool,      // 微信 shell hook
    bt_aep: bool,  // 蓝牙 AEP 枚举（false=受限回退 classic+LE）
    hotkey: bool,  // 全局热键闸门
    autostart: bool,
    version: &'static str,
}

#[tauri::command]
fn channel_status() -> ChannelStatus {
    ChannelStatus {
        notif: notif::access_ok(),
        wx: wxr::hook_ok(),
        bt_aep: bt::aep_ok(),
        hotkey: win::hotkey_enabled(),
        autostart: autostart::is_enabled(),
        version: "0.2.0",
    }
}

/// 设备卡点击 → 跳系统蓝牙设置页（ms-settings 协议）
#[tauri::command]
fn open_bt_settings() -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:bluetooth")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 长按胶囊快捷开关 → 跳系统 Wi-Fi 设置页（ms-settings 协议）
#[tauri::command]
fn open_wifi_settings() -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:network-wifi")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 测试钩子：自动截图/验证时直接切视图（expand+showView），不依赖鼠标注入
#[tauri::command]
fn test_show_view(app: tauri::AppHandle, idx: u32, expand: bool) -> Result<(), String> {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("island") {
        if expand {
            let _ = w.show();
        }
        app.emit("test://show-view", (idx, expand)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            weather::get_weather,
            power::get_battery,
            smtc::smtc_state,
            smtc::smtc_control,
            smtc::smtc_seek,
            smtc::focus_player,
            smtc::audio_lyric,
            win::set_hot_rect,
            win::set_hit_pad,
            win::anim_hot_rect,
            win::quit_app,
            win::set_canvas,
            win::move_window,
            win::reset_anchor,
            win::set_input_mode,
            win::focus_app,
            win::force_repaint,
            win::force_recompose,
            win::dbg_ping,
            test_show_view,
            config::get_config,
            config::set_location,
            config::set_wx_hotkey,
            geo::search_city,
            geo::auto_locate,
            holidays::get_holidays,
            lunar::get_lunar_month,
            lunar::lunar_date,
            notif::send_test_toast,
            notif::app_icon,
            bt::bluetooth_devices,
            wxr::wx_focus,
            wxr::qq_focus,
            win::focus_by_name,
            sysinfo::sys_stat,
            sysinfo::sys_processes,
            sysinfo::sys_host_info,
            sysinfo::disk_temp_stat,
            downloads::download_status,
            sysinfo::kill_process,
            sysinfo::open_file_location,
            win::volume_key,
            win::audio_level,
            win::brightness_step,
            win::grow_rgn,
            channel_status,
            open_bt_settings,
            open_wifi_settings,
            autostart_get,
            autostart_set,
            win::set_hotkey_enabled,
            win::set_navkey_enabled,
            win::set_backdrop,
            win::nav_flush,
            usb::usb_drives,
            usb::usb_eject,
            usb::open_drive,
            privacy::media_status,
            win::set_island_visibility,
            health::health_cfg,
            health::health_stat,
            gesture::gesture_cfg,
            gesture::gesture_status,
            gesture::gesture_set_sys_off,
            gesture::open_touchpad_settings,
            sound::play_sound,
        ])
        .setup(|app| {
            // ---- 主窗口：固定大画布（容纳最大视图 + 阴影余量）----
            // 不再动态 resize：每次 resize 都使 WebView 重合成 ≥1 帧，
            // 是展开/收起闪烁的根源。透明区域靠点击穿透不挡鼠标。
            let win = WebviewWindowBuilder::new(
                app,
                "island",
                WebviewUrl::App(std::path::PathBuf::from("index.html")),
            )
            .title("InkRock Island")
            .inner_size(540.0, 760.0) // CSS：面板 420 宽 + 余量；面板 640 高 + 上下余量
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            // 常驻透明置顶窗口必须禁用 Chromium 全部"遮挡/后台"判定，否则：
            // - 窗口带 WS_EX_TRANSPARENT（点击穿透）+ 无边框透明 → Windows 原生
            //   遮挡计算（CalculateNativeWinOcclusion）会误判"窗口不可见"，
            //   GPU 合成器直接停交帧——DOM 还活着（UIA 可读、JS 在跑）但
            //   屏幕零像素（实测"胶囊不见了"的根因）。
            // - RDP/云桌面环境该误判被进一步放大。
            // CalculateNativeWinOcclusion 是透明置顶窗口的标准关闭项。
            // 内存相关参数（不改任何功能）：
            // · --js-flags 限制 V8 老生代 64MB + 新生代半空间 4MB（默认半空间 16MB×2），
            //   防止常驻页面把垃圾堆到上百 MB 才做一次大 GC
            // · 关掉 WebView2 用不到的后台网络/组件更新/同步/扩展/域信誉等常驻服务
            .additional_browser_args(
                "--disable-features=SpareRendererForSitePerProcess,msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion,Translate,BackForwardCache,MediaRouter,OptimizationHints,InterestFeedContentSuggestions,AutofillServerCommunication \
                 --disable-background-timer-throttling \
                 --disable-backgrounding-occluded-windows \
                 --disable-renderer-backgrounding \
                 --disable-background-networking \
                 --disable-component-update \
                 --disable-sync \
                 --disable-default-apps \
                 --disable-extensions \
                 --disable-domain-reliability \
                 --disable-client-side-phishing-detection \
                 --metrics-recording-only \
                 --no-first-run \
                 --no-default-browser-check \
                 --disk-cache-size=1048576 \
                 --js-flags=\"--max-old-space-size=64 --max-semi-space-size=4\"",
            )
            .build()?;

            // ---- 初始定位交由 init_anchor（含恢复用户拖拽保存的位置）----

            // Win32 初始化：NOACTIVATE + 默认点击穿透（跨 crate 版本，传裸指针）
            if let Ok(hwnd) = win.hwnd() {
                win::init_window(hwnd.0);
                win::install_no_activate_guard(); // 点击不激活（WM_MOUSEACTIVATE→MA_NOACTIVATE）
            }
            // 锚点：config 保存的拖拽位置，否则默认居中
            win::init_anchor();
            eprintln!(
                "[inkrock] monitor sf={:?} win scale={:?} size={:?}",
                win.primary_monitor().ok().flatten().map(|m| m.scale_factor()),
                win.scale_factor(),
                win.inner_size()
            );

            // 指针监视线程：轮询 GetCursorPos，指针进入热区时摘除点击穿透；
            // 同时监测 Alt+鼠标接近 → 通知前端闪开
            win::spawn_watcher(app.handle().clone());

            // 全局热键：Ctrl+Alt+I 呼出/收起（RegisterHotKey 线程队列）
            win::spawn_hotkey(app.handle().clone());

            // WebView2 子窗口背景刷染黑（防 DWM 重建时闪白矩形）：
            // 抢前台/改样式触发的合成层重建会露出子窗口类的白色擦除刷
            if let Some(hwnd) = win::hwnd() {
                win::strip_caption(); // 剥标题栏样式（白闪窗体+三按钮+标题字的根源）
                win::kill_dwm_frame(); // 去 DWM 边框/圆角：输入框聚焦激活后圆角白边的根治
                // [逐层摘除验证 第1步] 暂时去掉 DWM 框架染色，看白条是否回归
                // win::darken_dwm_frame(); // C 方案：DWM 标准框架染岛色（白条根治）
                // 子窗口类深色擦底刷恢复（17:14 白边闪根治：1px 抗锯齿外扩环
                // 在重合成瞬间被默认白刷填白 → 改深刷与岛体同色）
                win::darken_webview_children(hwnd);
            }

            // 剪贴板监听线程（800ms 轮询，变化即广播事件）
            clip::spawn(app.handle().clone());

            // 系统通知：listener 主通路（双变更信号 + 15s 兑底）
            notif::spawn(app.handle().clone());

            // 微信未读：shell hook 事件通道（闪烁→未读，激活→已读）
            wxr::spawn(app.handle().clone());

            // 蓝牙状态机：AEP 2.5s / SetupAPI 60s / GATT 60s 三档刷新
            bt::spawn_bt_worker(app.handle().clone());
            bt::spawn_dbt_watcher();

            // 健康提醒：键鼠活跃时长检测（喝水 / 站立）
            health::spawn(app.handle().clone());

            // 触控板三指手势：Precision Touchpad Raw Input
            gesture::spawn(app.handle().clone());

            // 麦克风 / 摄像头占用监测（橙色指示）
            privacy::spawn(app.handle().clone());

            // 音频视图声浪：WASAPI 回环采集 + FFT 分频带推送
            audio_spec::spawn(app.handle().clone());

            // ---- 托盘 ----
            let quit_i = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let toggle_i = MenuItem::with_id(app, "toggle", "显示 / 隐藏", true, None::<&str>)?;
            let auto_i = CheckMenuItem::with_id(
                app,
                "autostart",
                "开机自启",
                true,
                autostart::is_enabled(),
                None::<&str>,
            )?;
            let menu = Menu::with_items(app, &[&toggle_i, &auto_i, &quit_i])?;
            app.manage(TrayAuto(auto_i));
            TrayIconBuilder::with_id("tray")
                .icon(app.default_window_icon().expect("icon.ico missing").clone())
                .menu(&menu)
                .tooltip("墨岩灵动岛")
                .build(app)?;

            Ok(())
        })
        .on_menu_event(|app, ev| match ev.id().0.as_str() {
            "quit" => app.exit(0),
            "toggle" => {
                if let Some(w) = app.get_webview_window("island") {
                    if w.is_visible().unwrap_or(true) {
                        let _ = w.hide();
                    } else {
                        let _ = w.show();
                    }
                }
            }
            // 开机自启勾选：写/删 HKCU Run 键，同步勾选状态
            "autostart" => {
                let target = !autostart::is_enabled();
                match autostart::set_enabled(target) {
                    Ok(actual) => {
                        if let Some(items) = app.try_state::<TrayAuto>() {
                            let _ = items.0.set_checked(actual);
                        }
                        eprintln!(
                            "[inkrock][autostart] {}",
                            if actual { "enabled" } else { "disabled" }
                        );
                    }
                    Err(e) => eprintln!("[inkrock][autostart] set fail: {e}"),
                }
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .expect("error while running inkrock island");
}
