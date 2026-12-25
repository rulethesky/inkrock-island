/* ============================================================
   墨岩灵动岛 · 状态机 + 数据接入 + 视图渲染
   ============================================================ */
"use strict";

/* ---------- Tauri 桥接（浏览器直开时走 mock，便于调试皮肤） ---------- */
const hasTauri = !!window.__TAURI__;
const invoke = hasTauri
  ? window.__TAURI__.core.invoke
  : (cmd, args) => Promise.resolve(mockHandler(cmd, args));
const listenRaw = hasTauri
  ? window.__TAURI__.event.listen
  : (ev, cb) => { mockEvents[ev] = cb; return Promise.resolve(() => {}); };

const mockEvents = {};
function mockHandler(cmd, args) {
  if (cmd === "get_weather") return {
    mock: true, temp: 23, humidity: 62, wind: 8, code: 0, t_max: 26, t_min: 18,
    uv: 3, sunrise: "2026-12-10T06:41", sunset: "2026-12-10T17:41",
    hours: ["14", "15", "16", "17", "18", "19"].map((h, i) => ({ time: `2026-12-10T${h}:00`, temp: 23 - i * 1.2, code: i < 2 ? 0 : 3 })),
    days: [0, 1, 2, 3].map((i) => {
      const d = new Date(Date.now() + i * 86400e3);
      const pad = (n) => String(n).padStart(2, "0");
      return { date: `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`, t_max: 26 - i * 1.1, t_min: 18 - i * 0.4, code: [0, 3, 61, 73][i], pop: [0, 10, 70, 45][i], app_max: 26 - i * 1.1 + 2, app_min: 18 - i * 0.4 - 1.5 };
    }),
  };
  if (cmd === "get_battery") return { ac: false, percent: 87, charging: false, lifetime_min: 272 };
  if (cmd === "smtc_state") return { active: false, title: "", artist: "", playing: false, position_ms: 0, duration_ms: 0 };
  if (cmd === "get_config") return { mode: "manual", city: "深圳市", lat: 22.5431, lon: 114.0579, inited: true };
  if (cmd === "set_location") return null;
  if (cmd === "search_city") return [
    { name: "北京市", region: "北京市", country: "中国", lat: 39.9, lon: 116.4 },
    { name: "杭州", region: "浙江省", country: "中国", lat: 30.27, lon: 120.15 },
  ];
  if (cmd === "auto_locate") return { source: "gps", city: "深圳市", lat: 22.5431, lon: 114.0579 };
  if (cmd === "get_holidays") return { "01-01": { holiday: true, name: "元旦" }, "10-01": { holiday: true, name: "国庆节" } };
  if (cmd === "send_test_toast") return null;
  if (cmd === "bluetooth_devices") return [{ name: "示例耳机", kind: "蓝牙" }];
  if (cmd === "usb_drives") return [{ letter: "E:", label: "示例U盘", fs: "FAT32", total: 32 * 1024 ** 3, free: 14 * 1024 ** 3 }];
  if (cmd === "usb_eject" || cmd === "open_drive") return null;
  if (cmd === "media_status") return { mic: false, cam: false, mic_app: "", cam_app: "", mic_icon: "", cam_icon: "" };
  if (cmd === "set_canvas") return null;
  if (cmd === "sys_processes") {
    // 浏览器皮肤调试用 mock（真岛走 Tauri IPC）：3 进程 + 1x1 PNG 占位图标
    const png1 = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    return {
      procs: [
        { pid: 1001, name: "Weixin.exe", cpu: 0.4, mem_mb: 512, mem_percent: 3.2 },
        { pid: 1002, name: "QQ.exe", cpu: 1.2, mem_mb: 768, mem_percent: 4.8 },
        { pid: 1003, name: "explorer.exe", cpu: 0.1, mem_mb: 128, mem_percent: 0.8 },
      ],
      icons: { "weixin.exe": png1, "qq.exe": png1 },
    };
  }
  return null;
}

/* ---------- 全局状态 ---------- */
const $ = (id) => document.getElementById(id);
const island = $("island");
const capsule = $("capsule");
const panel = $("panel");

const VIEWS = [
  { id: "v-weather", key: "weather", name: "天气" },
  { id: "v-calendar", key: "calendar", name: "日历" },
  { id: "v-notify", key: "notify", name: "通知" },
  { id: "v-audio", key: "audio", name: "音频" },
  { id: "v-battery", key: "battery", name: "设备" },
  { id: "v-sys", key: "sys", name: "监控" },
  { id: "v-clip", key: "clip", name: "剪贴板" },
  { id: "v-timer", key: "timer", name: "番茄钟" },
  { id: "v-note", key: "note", name: "便签" },
];
/* 设置已独立为覆盖层（setOverlay：面板头齿轮 / 右键菜单呼入），不再占轮播视图位 */
/* 视图导航小图标（线性 24 网格 / stroke=currentColor，随主题自动换色） */
const VIEW_ICONS = {
  weather: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4.1"/><path d="M12 2.6v2.2M12 19.2v2.2M2.6 12h2.2M19.2 12h2.2M5.4 5.4l1.6 1.6M17 17l1.6 1.6M18.6 5.4L17 7M7 17l-1.6 1.6"/></svg>',
  calendar: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3.4" y="5" width="17.2" height="15.6" rx="3.2"/><path d="M3.4 9.8h17.2M8 3v3.6M16 3v3.6"/><path d="M8 13.8h1.6M14.4 13.8H16M8 17.2h1.6"/></svg>',
  notify: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M18 16v-5a6 6 0 1 0-12 0v5l-1.7 2.9h15.4z"/><path d="M10 21.3a2 2 0 0 0 4 0"/></svg>',
  audio: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 17.5V6.2l9-1.8v11.1"/><circle cx="6.8" cy="17.5" r="2.3"/><circle cx="15.8" cy="15.5" r="2.3"/></svg>',
  battery: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2.6" y="7.4" width="16.4" height="9.2" rx="2.8"/><path d="M21.4 10.4v3.2"/><rect x="5.2" y="10" width="6.8" height="4" rx="1.1" fill="currentColor" stroke="none"/></svg>',
  sys: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4.4" width="18" height="12.8" rx="3"/><path d="M7 11.2h2.1l1.6-3.1 2.2 5.8 1.5-2.7H17"/><path d="M12 17.2v3.2M8.6 20.4h6.8"/></svg>',
  clip: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 4.6H8a3 3 0 0 0-3 3v10.2a3 3 0 0 0 3 3h8a3 3 0 0 0 3-3V7.6a3 3 0 0 0-3-3h-1"/><rect x="9" y="2.6" width="6" height="4" rx="1.6"/><path d="M8.6 11.6h6.8M8.6 15.4h4.4"/></svg>',
  timer: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="13.2" r="7.6"/><path d="M12 9.2v4.2l2.8 1.8M9.4 2.8h5.2M12 2.8v2.8"/></svg>',
  note: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.4h8.4L19 8v11.4a1.2 1.2 0 0 1-1.2 1.2H6.2A1.2 1.2 0 0 1 5 19.4V4.6A1.2 1.2 0 0 1 6.2 3.4z"/><path d="M14 3.4V8h5M8.4 12h7M8.4 15.6h4.8"/></svg>',
};
let viewIdx = 0;
let expanded = false;
let idleTimer = null;
let wheelLock = 0;

/* ============================================================
   设置开关（localStorage 持久化；前端闸门即时生效）
   外观三类纯前端；功能四类在本页各事件入口统一拦截；
   热键/自启走 Rust 闸门（Rust 侧状态与这里双向同步）。
   ============================================================ */
const SET_KEY = "inkrock.settings";
const SET_DEFAULT = { notifyPopup: true, hoverExpand: true, altDodge: true, btRemind: true, btLowBat: true, notifListen: true, wxMonitor: true, clipHistory: true, hotkey: true, autostart: false, soundOn: true,
  capNotifySec: 4, capTime: false, capDate: false, capWeather: false, capEyes: false, theme: "dark", customColor: "#1f2430", gestureSpeed: 0.55,
  healthWater: true, healthStand: true, healthWaterMin: 45, healthStandMin: 60, gestureDrag: true, gestureCopy: true,
  capPomodoro: false, pomodoroMin: 25, pomodoroShort: 5, pomodoroLong: 15, pomodoroAuto: true, wheelTune: true, wheelDefault: "volume", capNote: false,
  diskTempAlert: true, diskAlertPct: 90, tempAlertC: 80, downloadFloat: true, longPressMenu: true, coverGlow: true,
  weatherAlert: true, holidayEgg: true,
  views: { weather: true, calendar: true, notify: true, audio: true, battery: true, sys: true, clip: true, timer: true, note: true } };
let settings = { ...SET_DEFAULT };
try { settings = { ...SET_DEFAULT, ...(JSON.parse(localStorage.getItem(SET_KEY)) || {}) }; } catch { }
delete settings.capIdle; // v203：待机内容改独立开关（capTime/capDate/capWeather/capEyes），旧单选字段废弃
function setSave() { localStorage.setItem(SET_KEY, JSON.stringify(settings)); }
/* ============================================================
   外观主题：暗色 / 亮色 / 亚克力 / 液态玻璃 / 自定义
   ============================================================ */
/* 自定义主题配色：取用户选的底色 → 自动推导全部令牌。
   核心原则：① 前景（文字色）不按亮度拍脑袋，而是比较白/黑哪边对比度更高；
   ② 次级文字透明度用二分求解「叠在底色上达到目标对比度所需的最小 alpha」，
   底色偏中间调时整体轻推亮度远离中灰 → 任何底色下正文对比度 ≥ 5:1、次级文字 ≥ 4.2:1。 */
function hexRgb(hex) {
  let h = String(hex || "").trim().replace(/^#/, "");
  if (h.length === 3) h = h.split("").map((c) => c + c).join("");
  if (!/^[0-9a-fA-F]{6}$/.test(h)) h = "1f2430";
  return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
}
function srgbLin(v) { v /= 255; return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }
function relLum(c) { return 0.2126 * srgbLin(c[0]) + 0.7152 * srgbLin(c[1]) + 0.0722 * srgbLin(c[2]); }
function contrastRatio(a, b) { const la = relLum(a), lb = relLum(b); return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05); }
function mixRgb(a, b, t) { t = Math.max(0, Math.min(1, t)); return [0, 1, 2].map((i) => a[i] + (b[i] - a[i]) * t); }
function rgbaCss(c, a = 1) { return `rgba(${Math.round(c[0])}, ${Math.round(c[1])}, ${Math.round(c[2])}, ${a})`; }
function rgbCss(c) { return `rgb(${Math.round(c[0])}, ${Math.round(c[1])}, ${Math.round(c[2])})`; }
function rgbToHsl(c) {
  const r = c[0] / 255, g = c[1] / 255, b = c[2] / 255;
  const mx = Math.max(r, g, b), mn = Math.min(r, g, b), l = (mx + mn) / 2;
  let h = 0, s = 0;
  if (mx !== mn) {
    const d = mx - mn;
    s = l > 0.5 ? d / (2 - mx - mn) : d / (mx + mn);
    h = mx === r ? ((g - b) / d + (g < b ? 6 : 0)) : mx === g ? (b - r) / d + 2 : (r - g) / d + 4;
    h *= 60;
  }
  return [h, s, l];
}
function hslToRgb(h, s, l) {
  h = ((h % 360) + 360) % 360; s = Math.max(0, Math.min(1, s)); l = Math.max(0, Math.min(1, l));
  const k = (n) => (n + h / 30) % 12;
  const a = s * Math.min(l, 1 - l);
  const f = (n) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
  return [f(0) * 255, f(8) * 255, f(4) * 255];
}
/* 在 base 上找满足对比度 target 的最小前景混合比例（浏览器按 sRGB 线性混合 alpha） */
function alphaForContrast(base, fg, target, lo = 0.3, hi = 0.98) {
  let l = lo, r = hi;
  for (let i = 0; i < 16; i++) {
    const m = (l + r) / 2;
    const comp = [0, 1, 2].map((k) => Math.round(base[k] + (fg[k] - base[k]) * m));
    if (contrastRatio(comp, base) >= target) r = m; else l = m;
  }
  return r;
}
function customPaletteVars(hex) {
  const base = hexRgb(hex);
  const white = [255, 255, 255], black = [10, 11, 14];
  // ① 前景自动选对比度更高的一侧（不是简单按亮度 0.5 切）
  const darkMode = contrastRatio(base, white) >= contrastRatio(base, black);
  const fg = darkMode ? white : black;
  const opp = darkMode ? black : white;
  const fgCss = fg.join(", ");
  // ② 中间调底色（两侧对比都偏低）整体轻推亮度远离中灰，保证正文至少 ~5:1
  let bg = base;
  if (contrastRatio(bg, fg) < 5.0) {
    const [h, s, l] = rgbToHsl(bg);
    bg = hslToRgb(h, s, darkMode ? Math.max(0.06, l - 0.14) : Math.min(0.96, l + 0.14));
  }
  // ③ 次级文字：二分求达到目标对比度的最小叠加透明度（下限/上限保证仍有层次）
  const ink2A = Math.min(0.94, Math.max(0.56, alphaForContrast(bg, fg, 4.2)));
  const ink3A = Math.min(0.78, Math.max(0.34, alphaForContrast(bg, fg, 2.6)));
  // ④ 强调色：取底色色相（中性灰底用品牌蓝），对比度不足 3:1 就朝前景方向提亮/压暗
  const [bh, bs] = rgbToHsl(bg);
  const neutral = bs < 0.12;
  const ah = neutral ? 215 : (bh + 14) % 360;
  const as = neutral ? 0.82 : Math.min(1, Math.max(0.58, bs * 1.15 + 0.18));
  let al = darkMode ? 0.68 : 0.42;
  let accent = hslToRgb(ah, as, al);
  for (let i = 0; i < 24 && contrastRatio(accent, bg) < 3.0; i++) {
    al = Math.max(0.15, Math.min(0.92, al + (darkMode ? 0.02 : -0.02)));
    accent = hslToRgb(ah, as, al);
  }
  const toward = (t) => mixRgb(bg, fg, t);
  const away = (t) => mixRgb(bg, opp, t);
  const sa = darkMode ? 0.07 : 0.06; // 叠层基础透明度（朝前景方向叠，保证可辨）
  const vars = {
    "--island-bg": rgbCss(bg),
    "--stage-bg": rgbCss(away(darkMode ? 0.28 : 0.05)),
    "--island-bg-hover": rgbCss(toward(0.10)),
    "--surface-2": `rgba(${fgCss}, ${sa})`,
    "--card-hover": `rgba(${fgCss}, ${(sa + 0.035).toFixed(3)})`,
    "--card-unread": `rgba(${fgCss}, ${(sa + 0.055).toFixed(3)})`,
    "--row-hover": `rgba(${fgCss}, ${(sa + 0.015).toFixed(3)})`,
    "--chip-bg": `rgba(${fgCss}, ${sa})`,
    "--chip-hover": `rgba(${fgCss}, ${(sa + 0.04).toFixed(3)})`,
    "--menu-bg": rgbaCss(toward(0.04), 0.98),
    "--menu-inp-bg": `rgba(${fgCss}, ${(sa + 0.02).toFixed(3)})`,
    "--menu-btn-bg": `rgba(${fgCss}, ${(sa + 0.05).toFixed(3)})`,
    "--menu-btn-hover": `rgba(${fgCss}, ${(sa + 0.11).toFixed(3)})`,
    "--cover-1": rgbCss(toward(0.16)), "--cover-2": rgbCss(away(0.22)), "--cover-3": rgbCss(away(0.38)),
    "--cover-live-1": rgbCss(toward(0.28)), "--cover-live-2": rgbCss(toward(0.12)), "--cover-live-3": rgbCss(away(0.26)),
    "--big-orb": darkMode ? "#f4f6fa" : "#1a1c20", "--big-orb-hover": darkMode ? "#ffffff" : "#000000",
    "--fg-rgb": fgCss,
    "--ink-strong": darkMode ? "#ffffff" : "#000000",
    "--on-ink": darkMode ? "#08090b" : "#f5f6f8",
    "--border-inner": `inset 0 0 0 1px rgba(${fgCss}, .09)`,
    "--divider": `rgba(${fgCss}, ${Math.min(0.16, ink3A * 0.6).toFixed(3)})`,
    "--ink-1": darkMode ? "#f7f8fb" : "#15171b",
    "--ink-2": `rgba(${fgCss}, ${ink2A.toFixed(3)})`,
    "--ink-3": `rgba(${fgCss}, ${ink3A.toFixed(3)})`,
    "--accent": rgbCss(accent),
    "--warn": darkMode ? "#ff9f0a" : "#b85f00",
    "--red": darkMode ? "#ff453a" : "#d92d20", "--red-soft": darkMode ? "#ff8d86" : "#b42318",
    "--green": darkMode ? "#34c759" : "#1a8a3c", "--green-soft": darkMode ? "#4fd475" : "#157a33",
    "--blue-soft": darkMode ? "#8ab4f8" : "#2456c4", "--sky": darkMode ? "#6cc8ff" : "#0b6fb0",
  };
  return { vars, darkMode, base: bg };
}
function applyCustomTheme(hex) {
  let el = document.getElementById("customThemeVars");
  if (!el) { el = document.createElement("style"); el.id = "customThemeVars"; document.head.appendChild(el); }
  const { vars } = customPaletteVars(hex);
  el.textContent = `html[data-theme="custom"] { ${Object.entries(vars).map(([k, v]) => `${k}: ${v};`).join(" ")} }`;
  const row = $("setCustomRow"), sw = $("setSwatches"), inp = $("setCustomColor");
  if (row) row.hidden = false;
  if (sw) sw.hidden = false;
  if (inp && inp.value.toLowerCase() !== String(hex).toLowerCase()) inp.value = hex;
  if (sw) [...sw.children].forEach((n) => n.classList.toggle("on", n.dataset.c.toLowerCase() === String(hex).toLowerCase()));
  // 返回 CSS 实际采用的 --island-bg（中间调底色会被推亮/压暗以满足对比度），
  // 供 set_backdrop 同步 GDI 擦除刷——避免首帧露出与 CSS 不同的原始色（黑↔主题色跳变）
  const m = String(vars["--island-bg"]).match(/\d+/g) || [];
  return m.length >= 3 ? "#" + m.slice(0, 3).map((v) => (+v).toString(16).padStart(2, "0")).join("") : hex;
}
function applyTheme() {
  const t = ["light", "acrylic", "liquid", "custom"].includes(settings.theme) ? settings.theme : "dark";
  document.documentElement.dataset.theme = t;
  if (t === "custom") {
    const hex = settings.customColor || "#1f2430";
    const actual = applyCustomTheme(hex);
    invoke("set_backdrop", { theme: t, color: actual }).catch(() => {});
  } else {
    const row = $("setCustomRow"), sw = $("setSwatches");
    if (row) row.hidden = true;
    if (sw) sw.hidden = true;
    invoke("set_backdrop", { theme: t }).catch(() => {});
  }
}
applyTheme();

function setOn(k) {
  // 视图开关走嵌套路径 views.*（设置视图自身永远可见，开关列表里不出现）
  if (k.startsWith("views.")) {
    const vk = k.slice(6);
    return (settings.views || {})[vk] !== false;
  }
  return settings[k] !== false; // 缺省 true 容错
}
function setNum(k, def) { const v = +settings[k]; return Number.isFinite(v) && v > 0 ? v : def; }
function setApply(k) {
  // 需要同步到 Rust 侧的开关
  if (k === "hotkey") invoke("set_hotkey_enabled", { on: setOn("hotkey") }).catch(() => {});
  if (k === "altDodge") {
    invoke("set_navkey_enabled", { on: setOn("altDodge") }).catch(() => {});
    // 关闭「热键切小白条」时若正处于横条态（或从横条展开的面板），直接回胶囊：
    // 否则 Ctrl+Alt+N 已失效、横条收不回胶囊（NOACTIVATE 窗口也收不到 Esc）→ 卡死在横条态
    if (!setOn(k)) leaveNavIfAny("setting-off");
  }
  if (k === "autostart") invoke("autostart_set", { on: setOn("autostart") }).then((ok) => {
    if (ok !== setOn("autostart")) { settings.autostart = !!ok; setSave(); renderSettings(); } // Rust 写入失败回滚 UI
  }).catch(() => { settings.autostart = !setOn("autostart"); setSave(); renderSettings(); });
  // 健康提醒：开关 / 间隔变化 → 同步到 Rust 计时线程（关闭的计时器由 Rust 归零）
  if (k === "healthWater" || k === "healthStand" || k === "healthWaterMin" || k === "healthStandMin") {
    if (k === "healthWater" && !setOn(k) && healthPending && healthPending.kind === "water") healthPending = null;
    if (k === "healthStand" && !setOn(k) && healthPending && healthPending.kind === "stand") healthPending = null;
    pushHealthCfg();
  }
  // 触控板三指手势：开关 / 速度同步到 Raw Input 线程（关闭时看门狗会释放按住的左键）
  if (k === "gestureDrag" || k === "gestureCopy" || k === "gestureSpeed") pushGestureCfg();
  if (k === "theme") applyTheme();
  if (k === "capTime" || k === "capDate" || k === "capWeather" || k === "capEyes" || k === "capPomodoro" || k === "capNote") { renderCapClock(); scheduleClock(); }
  if (k === "pomodoroMin" || k === "pomodoroShort" || k === "pomodoroLong") {
    // 只重置对应模式的计时（改短休不该打断正在跑的专注）
    const m = k === "pomodoroMin" ? "focus" : k === "pomodoroShort" ? "short" : "long";
    if (pomo.mode === m) pomoSetMode(m, true); else pomoRender();
  }
  if (k === "downloadFloat" && !setOn(k)) { island.classList.remove("dl-active"); $("capDl").hidden = true; $("sysDl").hidden = true; syncCapsuleLayoutIfIdle(); }
  if (k === "longPressMenu" && !setOn(k)) longMenuClose();
  if (k === "coverGlow") { if (setOn(k)) coverGlowUpdate(audioCoverData); else coverGlowClear(); }
  // 关闭 IM 未读监听：清掉存量 IM 未读态与红点（否则 wxWx/wxQq 残留会把红点一直挂着）
  if (k === "wxMonitor" && !setOn(k)) clearImUnread();
}
function renderSettings() {
  document.querySelectorAll(".set-sw").forEach((sw) => {
    sw.classList.toggle("on", setOn(sw.dataset.set));
  });
  document.querySelectorAll(".set-sel").forEach((sel) => {
    if (sel.dataset.setstr) {
      const v = String(settings[sel.dataset.setstr] || (sel.options[0] && sel.options[0].value) || "");
      if (sel.value !== v) sel.value = v;
      return;
    }
    const v = String(setNum(sel.dataset.setnum, +(sel.options[0] && sel.options[0].value) || 30));
    if (sel.value !== v) sel.value = v;
  });
  document.querySelectorAll(".set-inp").forEach((inp) => {
    const v = String(setNum(inp.dataset.setnum, +(inp.min || 1)));
    if (document.activeElement !== inp && inp.value !== v) inp.value = v;
  });
  const ch = $("clipCountHint");
  if (ch) ch.textContent = `${clipItems.length} 条记录`;
  syncPickLabels();
}
/* 统一开关切换（设置层 set-sw 与视图专属菜单共用） */
function toggleSet(k) {
  if (k.startsWith("views.")) {
    const vk = k.slice(6);
    // 至少保留一个可见视图：关闭最后一个时直接保持开启（否则轮播/默认视图会落空）
    if (setOn(k) && visibleIdxs().length <= 1) {
      invoke("dbg_ping", { tag: "views keep-last " + vk });
      return;
    }
    if (!settings.views) settings.views = {};
    settings.views[vk] = !setOn(k);
    setSave();
    rebuildViewNav();
    if (!viewOn(viewIdx)) showView(visibleIdxs()[0] ?? 0); // 极端时序：当前视图被关 → 跳首个可见
  } else {
    settings[k] = !setOn(k);
    setSave();
    setApply(k);
    renderSettings();
  }
  invoke("dbg_ping", { tag: `set ${k}=${setOn(k)}` });
}
/* 设置页下拉（数值类设置：健康提醒间隔）：改动即时生效并同步 Rust */
function bindSelects() {
  document.querySelectorAll(".set-sel").forEach((sel) => {
    sel.addEventListener("change", () => {
      const sk = sel.dataset.setstr;
      if (sk) {
        settings[sk] = sel.value;
        setSave(); setApply(sk); renderSettings();
        invoke("dbg_ping", { tag: `set ${sk}=${sel.value}` });
        return;
      }
      const k = sel.dataset.setnum;
      const v = +sel.value;
      if (!Number.isFinite(v) || v <= 0) return;
      settings[k] = v;
      setSave();
      setApply(k);
      invoke("dbg_ping", { tag: `set ${k}=${v}` });
    });
  });
}

/* ---------- 自绘下拉：原生 select 只作数据容器，可见控件与 .ctx-menu 同风格 ---------- */
const SET_TICK = '<svg class="set-tick" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.6 4.6L19 7.4"/></svg>';
const SET_CARET = '<svg class="set-caret" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 9.2l5.5 5.4 5.5-5.4"/></svg>';
let setMenuEl = null, setPickCur = null;
function syncPickLabels() {
  document.querySelectorAll(".set-pick").forEach((btn) => {
    const sel = btn._sel;
    if (!sel) return;
    const opt = sel.options[sel.selectedIndex];
    const lbl = btn.querySelector(".set-pick-label");
    if (lbl) lbl.textContent = opt ? opt.textContent : "";
  });
  if (setMenuEl && setPickCur && setPickCur._sel) buildSetMenu(setPickCur._sel);
}
function closeSetMenu() {
  if (setMenuEl) setMenuEl.hidden = true;
  if (setPickCur) { setPickCur.classList.remove("open"); setPickCur = null; }
}
function buildSetMenu(sel) {
  if (!setMenuEl) return;
  setMenuEl.innerHTML = [...sel.options].map((o, i) =>
    `<button type="button" class="set-opt ${i === sel.selectedIndex ? "on" : ""}" data-i="${i}">${SET_TICK}<span>${o.textContent}</span></button>`).join("");
}
function openSetMenu(sel, btn) {
  closeSetMenu();
  setPickCur = btn;
  btn.classList.add("open");
  buildSetMenu(sel);
  setMenuEl.hidden = false;
  const r = btn.getBoundingClientRect();
  const mw = setMenuEl.offsetWidth, mh = setMenuEl.offsetHeight;
  let left = Math.max(6, Math.min(r.right - mw, window.innerWidth - mw - 6));
  let top = r.bottom + 5;
  if (top + mh > window.innerHeight - 6) top = Math.max(6, r.top - mh - 5);
  setMenuEl.style.left = left + "px";
  setMenuEl.style.top = top + "px";
}
function initCustomSelects() {
  if (!setMenuEl) {
    setMenuEl = document.createElement("div");
    setMenuEl.className = "set-menu";
    setMenuEl.hidden = true;
    document.body.appendChild(setMenuEl);
    setMenuEl.addEventListener("click", (e) => {
      const b = e.target.closest(".set-opt");
      if (!b || !setPickCur || !setPickCur._sel) return;
      const sel = setPickCur._sel;
      const i = +b.dataset.i;
      const changed = sel.selectedIndex !== i;
      sel.selectedIndex = i;
      closeSetMenu();
      syncPickLabels();
      if (changed) sel.dispatchEvent(new Event("change", { bubbles: true }));
    });
    document.addEventListener("click", (e) => {
      if (!setPickCur) return;
      if (e.target.closest && (e.target.closest(".set-pick") || e.target.closest(".set-menu"))) return;
      closeSetMenu();
    });
    document.addEventListener("scroll", () => closeSetMenu(), true);
    window.addEventListener("resize", () => closeSetMenu());
    window.addEventListener("blur", () => closeSetMenu());
  }
  document.querySelectorAll(".set-sel").forEach((sel) => {
    if (sel._picked) return;
    sel._picked = true;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "set-pick";
    btn.innerHTML = `<span class="set-pick-label"></span>${SET_CARET}`;
    btn._sel = sel;
    sel.insertAdjacentElement("afterend", btn);
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      if (setPickCur === btn) { closeSetMenu(); return; }
      openSetMenu(sel, btn);
    });
    sel.addEventListener("change", syncPickLabels);
  });
  syncPickLabels();
}

/* ============================================================
   设置独立覆盖层：入口 = 面板头齿轮 / 胶囊右键 / 面板头右键；
   Esc 或 ‹ 返回。打开时滚轮不轮播，Esc 先关层再收面板；
   树形分组：通用/各视图/关于，功能开关与数据动作全部收拢于此。
   ============================================================ */
let setOpen = false;
/* 设置页打开期间的轻量刷新（健康提醒倒计时 / 触控板状态 / 报告帧数） */
let settingsTick = null;
function openSettings() {
  if (setOpen) return;
  setOpen = true;
  const tip0 = $("tipBox"); if (tip0) tip0.hidden = true; // 齿轮/图标悬停气泡不压设置层
  island.classList.add("setpage"); // 设置期面板上限临时调高（css #island.setpage #panel）
  $("setOverlay").classList.add("open");
  renderSettings();
  // 自启可能刚从托盘菜单切换过：打开设置时以注册表真实值为准刷新开关
  invoke("autostart_get").then((ok) => {
    if (!!ok !== !!settings.autostart) { settings.autostart = !!ok; setSave(); renderSettings(); }
  }).catch(() => {});
  // 实时数据立即拉一次 + 2s 轻量刷新（离开设置页即停）
  refreshSettingsLive();
  if (settingsTick) clearInterval(settingsTick);
  settingsTick = setInterval(() => { if (setOpen) refreshSettingsLive(); }, 2000);
  // 面板高度变化后同步窗口形状（rgn 先行——通知变宽被裁的同款教训）
  setTimeout(reportHot, 60);
  invoke("dbg_ping", { tag: "settings-open" });
}
function refreshSettingsLive() {
  invoke("health_stat").then(renderHealthStat).catch(() => {});
  invoke("gesture_status").then(renderGestureStatus).catch(() => {});
}
function closeSettings() {
  if (setOpen) {
    setOpen = false;
    if (settingsTick) { clearInterval(settingsTick); settingsTick = null; }
    stopHotkeyRec();
  }
  island.classList.remove("setpage");
  closeSetMenu();
  $("setOverlay").classList.remove("open");
  const tip1 = $("tipBox"); if (tip1) tip1.hidden = true;
  setTimeout(reportHot, 60);
  invoke("dbg_ping", { tag: "settings-close" });
}
$("setBtn").addEventListener("click", (e) => { e.stopPropagation(); openSettings(); });
$("setBack").addEventListener("click", closeSettings);

/* 设置页数字输入（番茄钟自定义时长）：输入回车/失焦时夹紧区间 → 写 settings → setApply；
   −/+ 步进按钮复用同一套逻辑。非法/空值回落到当前设置值 */
function applyNumSetting(inp) {
  const k = inp.dataset.setnum;
  if (!k) return;
  const lo = +inp.min || 1, hi = +inp.max || 999;
  // 空串/非数字 → 回落到当前设置值（+"" 会变成 0 被夹到下限，必须单独判）
  let v = inp.value.trim() === "" ? NaN : Math.round(+inp.value);
  if (!Number.isFinite(v)) v = +setNum(k, lo);
  v = Math.max(lo, Math.min(hi, v));
  inp.value = v;
  settings[k] = v;
  setSave();
  setApply(k);
  renderSettings();
  invoke("dbg_ping", { tag: `set ${k}=${v}` });
}
function bindNumInputs() {
  document.querySelectorAll(".set-inp").forEach((inp) => {
    if (inp._bound) return;
    inp._bound = true;
    inp.addEventListener("change", () => applyNumSetting(inp));
    inp.addEventListener("keydown", (e) => { if (e.key === "Enter") inp.blur(); });
  });
  document.querySelectorAll(".set-stepper .set-step").forEach((btn) => {
    if (btn._bound) return;
    btn._bound = true;
    btn.addEventListener("click", () => {
      const inp = btn.parentElement.querySelector(".set-inp");
      if (!inp) return;
      const cur = +setNum(inp.dataset.setnum, +(inp.min || 1));
      inp.value = cur + (+btn.dataset.step || 0);
      applyNumSetting(inp);
    });
  });
}
function initSettings() {
  // 开关点击（设置层统一走 toggleSet）
  document.querySelectorAll(".set-sw").forEach((sw) =>
    sw.addEventListener("click", () => toggleSet(sw.dataset.set)));
  // 清除数据（两段式确认：点击变红 2.5s 内再点才执行）；只绑定带 data-clear 的按钮
  // （健康提醒「预览提醒」复用 set-clear 外观但无 data-clear，不能进入两段式确认）
  document.querySelectorAll(".set-clear[data-clear]").forEach((btn) =>
    btn.addEventListener("click", () => {
      if (!btn.classList.contains("armed")) {
        btn.classList.add("armed");
        const t = btn.textContent; btn.textContent = "确认" + t;
        setTimeout(() => { btn.classList.remove("armed"); btn.textContent = t; }, 2500);
        return;
      }
      btn.classList.remove("armed");
      const what = btn.dataset.clear;
      if (what === "pos") { invoke("reset_anchor").catch(() => {}); btn.textContent = "已居中"; }
      if (what === "nt") { ntClear(); btn.textContent = "已清空"; }
      if (what === "clip") { clipItems = []; renderClip(); btn.textContent = "已清除"; }
      if (what === "sched") { localStorage.removeItem(SCH_KEY); renderCal(); renderSched(); btn.textContent = "已清空"; }
      setTimeout(() => { btn.textContent = { pos: "恢复居中", nt: "清空", clip: "清除", sched: "清空" }[what] || ""; renderSettings(); }, 1600);
    }));
  // 自启状态以注册表为准（Rust 读真实值校正 UI；热键闸门同步过去）
  invoke("channel_status").then((s) => {
    settings.autostart = !!s.autostart;
    setSave();
    $("setVersion").textContent = "v" + (s.version || "0.1.0");
    // 四路通道健康度（环境限制透明化）
    $("setChannels").innerHTML = [
      { ok: s.notif, name: "系统通知监听", note: s.notif ? "已授权" : "未获系统授权" },
      { ok: s.wx, name: "微信 / QQ 未读监听", note: s.wx ? "Shell Hook 就绪" : "钩子不可用" },
      { ok: true, name: "蓝牙设备枚举", warn: !s.bt_aep, note: s.bt_aep ? "AEP 正常" : "AEP 受限 · 已回退无线扫描（云桌面常态）" },
      { ok: s.hotkey, name: "全局热键 Ctrl+Alt+I", note: s.hotkey ? "已启用" : "已关闭" },
    ].map((c) => `<div class="set-ch-row"><i class="${c.ok ? (c.warn ? "warn" : "") : "bad"}"></i><span>${c.name}</span><em>${c.note}</em></div>`).join("");
    renderSettings();
  }).catch(() => {});
  bindSelects();
  initCustomSelects();
  bindNumInputs();
  // 健康提醒：预览按钮（设置页展开中 → 先收起面板，再由排队器播放胶囊提醒动画）
  $("healthPreview").addEventListener("click", () => {
    healthPending = { kind: "water", preview: true };
    scheduleHealthRetry();
    if (expanded) collapse("health-preview");
  });
  // 触控板三指手势：状态推送 + 首拉（是否检测到 Windows 精密触控板）
  listenRaw("gesture://status", (ev) => renderGestureStatus(ev.payload));
  invoke("gesture_status").then(renderGestureStatus).catch(() => {});
  // 一键把 Windows 自带三指手势设为「无」
  $("sysGestureOff").addEventListener("click", () => {
    invoke("gesture_set_sys_off").then(() => invoke("gesture_status")).then(renderGestureStatus)
      .catch((e) => invoke("dbg_ping", { tag: "sysGestureOff err " + e }));
  });
  $("openTouchpadSet").addEventListener("click", () => invoke("open_touchpad_settings").catch(() => {}));
  // 微信唤起快捷键：读取当前配置并绑定录制按钮
  invoke("get_config").then((c) => { if (c) { cfg = c; setWxHotkeyLabel(c.wx_hotkey); } }).catch(() => {});
  $("wxHotkeyBtn").addEventListener("click", () => {
    if (hotkeyRec) { stopHotkeyRec(); setWxHotkeyLabel(wxHotkeyCur); return; }
    startHotkeyRec();
  });
  // 需要同步到 Rust 的开关先下发一次（默认值/持久化值一致）
  pushHealthCfg();
  pushGestureCfg();
  invoke("set_hotkey_enabled", { on: setOn("hotkey") }).catch(() => {});
  invoke("set_navkey_enabled", { on: setOn("altDodge") }).catch(() => {});
  invoke("health_stat").then(renderHealthStat).catch(() => {});
  renderSettings();
}

/* ---------- 微信唤起快捷键：录制式设置（点击按钮→按下组合键→保存到 config.json） ---------- */
let hotkeyRec = false;
let wxHotkeyCur = "ctrl+alt+w";
function fmtHotkey(s) {
  return String(s || "ctrl+alt+w").split("+").map((p) => {
    p = p.trim();
    if (p.length <= 1) return p.toUpperCase();
    return p.charAt(0).toUpperCase() + p.slice(1);
  }).join("+");
}
function setWxHotkeyLabel(s) {
  const b = $("wxHotkeyBtn");
  if (!b) return;
  if (s) { wxHotkeyCur = s; if (!hotkeyRec) b.textContent = fmtHotkey(s); }
  else b.textContent = fmtHotkey(wxHotkeyCur);
}
function startHotkeyRec() {
  if (hotkeyRec) return;
  hotkeyRec = true;
  const b = $("wxHotkeyBtn");
  b.classList.add("recording");
  b.textContent = "请按下快捷键…";
  b.title = "按 Esc 取消；需包含 Ctrl / Alt / Shift / Win 之一 + 主键";
  // 窗口常态 NOACTIVATE 收不到键盘：录制期间临时激活
  invoke("set_input_mode", { on: true }).catch(() => {});
  try { b.focus(); } catch { }
}
function stopHotkeyRec() {
  if (!hotkeyRec) return;
  hotkeyRec = false;
  const b = $("wxHotkeyBtn");
  if (b) {
    b.classList.remove("recording");
    b.title = "";
    if (document.activeElement === b) { try { b.blur(); } catch { } }
  }
  invoke("set_input_mode", { on: false }).catch(() => {});
}
/* 录制态捕获键盘（capture 阶段：赶在设置页 Esc 关闭 / 其他快捷键之前） */
window.addEventListener("keydown", (e) => {
  if (!hotkeyRec) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  if (e.key === "Escape") {
    stopHotkeyRec();
    setWxHotkeyLabel(wxHotkeyCur);
    return;
  }
  const mods = [];
  if (e.ctrlKey) mods.push("ctrl");
  if (e.altKey) mods.push("alt");
  if (e.shiftKey) mods.push("shift");
  if (e.metaKey) mods.push("win");
  let main = "";
  const k = e.key || "";
  if (/^[a-zA-Z]$/.test(k)) main = k.toLowerCase();
  else if (/^[0-9]$/.test(k)) main = k;
  else if (/^F([1-9]|1[0-2])$/.test(k)) main = k.toLowerCase();
  else if (k === " ") main = "space";
  if (!main) return; // 纯修饰键 / 不支持的键：保持录制等待
  if (!mods.length) {
    const b = $("wxHotkeyBtn");
    if (b) b.textContent = "需含 Ctrl/Alt/Shift/Win";
    return;
  }
  const hk = [...mods, main].join("+");
  stopHotkeyRec();
  invoke("set_wx_hotkey", { hotkey: hk })
    .then((norm) => {
      wxHotkeyCur = norm || hk;
      setWxHotkeyLabel(wxHotkeyCur);
      if (cfg) cfg.wx_hotkey = wxHotkeyCur;
      invoke("dbg_ping", { tag: "wx_hotkey=" + wxHotkeyCur });
    })
    .catch((err) => {
      setWxHotkeyLabel(wxHotkeyCur);
      invoke("dbg_ping", { tag: "wx_hotkey err " + err });
    });
}, true);

/* 热区上报（视口内 CSS 坐标；物理换算由 Rust 侧完成）
   缝隙防护：横条/胶囊命中域 y 从 0 起，而面板布局盒 y=2 起——两个域之间
   存在 y∈[0,2) 的“缝隙”。光标贴屏顶（悬停横条的自然姿势）落在缝里时
   Rust watcher 判定来回翻转：命中横条域 → kick 展开 → 面板域不含缝
   → force-collapse → 又命中横条域……即“悬停横条一直展开收回”的
   死循环根因（run126 日志铁证：kick-hover expand ↔ rust-collapse 循环）。
   观者侧护栏在 Rust hot_contains（贴顶条带），上报侧这里统一把面板盒
   y 下界钳到 0，双保险消除缝隙。 */
/* 命中判定外扩（CSS px l/t/r/b）：只影响 Rust 光标命中（hot_contains），不进
   窗口 rgn。横条命中域需要左右各 30 / 下 8 的容差，但 rgn 必须贴视觉横条
   ——旧版把外扩直接塞给 set_hot_rect，rgn 比视觉横条大一圈，那一圈无内容
   区域失焦时被白色底层填白（与胶囊 AA 外扩白边同源）。 */
let _hitPadKey = "0,0,0,0";
function setHitPad(l, t, r, b) {
  const key = `${l},${t},${r},${b}`;
  if (key === _hitPadKey) return;
  _hitPadKey = key;
  invoke("set_hit_pad", { l, t, r, b }).catch(() => {});
}
function reportHot() {
  if (Date.now() < hotLockUntil) return; // morph 动画期不上报中间值热区
  // 小横条态必须走横条盒：胶囊此时 opacity:0 且带 scale(.75,.25)，
  // getBoundingClientRect 会得到 57x9 的缩放盒，把 rgn 抬到 y=6..15，
  // 横条（y=0..5）反被裁掉、窗口露出底色块
  if (island.classList.contains("nav") && !expanded) { navBarRgnReport(); return; }
  setHitPad(0, 0, 0, 0);
  const el = expanded ? panel : capsule;
  const r = el.getBoundingClientRect();
  invoke("dbg_ping", { tag: `hot r=${Math.round(r.left)},${Math.round(r.top)} ${Math.round(r.width)}x${Math.round(r.height)}` });
  const hx = Math.round(r.left * 10) / 10;
  const hy = Math.round(r.top * 10) / 10;
  const hw = Math.round(r.width * 10) / 10;
  const hh = Math.round(r.height * 10) / 10;
  staticClipSync({ x: hx, y: hy, w: hw, h: hh, r: expanded ? 26 : hh / 2 });
  invoke("set_hot_rect", { x: hx, y: hy, w: hw, h: hh });
}
function reportHotCapsuleLayout() {
  // 横条态下胶囊隐藏，绝不能把窗口 rgn 撑回 85x30 胶囊盒（否则多出的区域
  // 露出 GDI/舞台底色，即「未从灵动岛打开程序 → 小横条变宽色块」的真根因）
  if (island.classList.contains("nav") && !expanded) { navBarRgnReport(); return; }
  // 收起时胶囊有 translateX(-50%) scale(.86→1) 的 spring 过渡（480ms），
  // getBoundingClientRect 拿到的是中间缩放的盒 → rgn 会比终态小几像素，
  // 把胶囊边缘裁掉。用 offset 布局盒算终态矩形（宽高不受 transform 影响），
  // 居中定位与胶囊 left:50% + translateX(-50%) 一致。
  setHitPad(0, 0, 0, 0);
  // 非弹层/收回态：宽度必须回到 auto。弹层动画会临时锁定 width，任何路径
  // 漏清都会把后出现的音浪/指示挤出胶囊 → 这里兜底复位，让胶囊按内容重排
  if (!island.classList.contains("notifying") && !island.classList.contains("capshrink")) $("capsule").style.width = "";
  const w = capsule.offsetWidth || 160;
  const h = capsule.offsetHeight || 30;
  const x = Math.round(((window.innerWidth - w) / 2) * 10) / 10;
  const y = capsule.offsetTop;
  invoke("dbg_ping", { tag: `hotCapL ${Math.round(x)},${Math.round(y)} ${w}x${h}` });
  staticClipSync({ x, y, w, h, r: h / 2 });
  return invoke("set_hot_rect", { x, y, w, h });
}
/* 胶囊自动宽度变化（音浪出现/消失、未读/隐私指示显隐）后同步 rgn/热区。
   弹层/收回/展开/形变期间由各自动画接管，落定时它们会自行重报 */
function syncCapsuleLayoutIfIdle() {
  if (expanded || morphBusy || Date.now() < hotLockUntil) return;
  if (island.classList.contains("nav")) return; // 横条态不接受胶囊布局重报
  if (island.classList.contains("notifying") || island.classList.contains("capshrink")) return;
  requestAnimationFrame(() => {
    if (expanded || morphBusy || Date.now() < hotLockUntil) return;
    if (island.classList.contains("nav")) return;
    if (island.classList.contains("notifying") || island.classList.contains("capshrink")) return;
    reportHotCapsuleLayout();
  });
}
// 展开瞬间的热区预扩由 reportHot / panelRectCss 统一处理（旧 reportHotLayout 已并入）

/* ---------- 画布：窗口尺寸已固定（main.rs 启动时一次设定），
   不再动态 resize（每次 resize = WebView 重合成 ≥1 帧 = 闪烁根源）。
   面板/胶囊居中于固定窗口，靠点击穿透保证透明区域不挡鼠标。 */
function syncPanelSize() {
  // 仅同步热区（尺寸变化时视口内布局不变，热区仍是面板矩形）
  reportHot();
}

/* ---------- 状态机 ---------- */
function setState(hover) {
  island.classList.toggle("hovered", !!hover && !expanded);
}

/* ---------- rgn 形状动画（iOS 灵动岛式）：轮廓 = 窗口 rgn，由 Rust 逐帧插值 ----------
   透明 WebView2 窗口的 morph 真相：窗口形状（rgn）才是"容器"。容器形变直接驱动
   窗口轮廓，面板/舞台在下面常驻深色不透明 → rgn 内永不出现透明像素，
   失焦、点卡跳转、点外面都能安心播完整收回动画，也不再闪白边/白窗体。 */
const EASE_IOS = [0.32, 0.72, 0, 1];         // 平滑标准曲线（Apple/iOS 常用）
const EASE_EXPAND = [0.22, 1.06, 0.32, 1];  // 展开：轻微过冲回弹
const EASE_COLLAPSE = [0.36, 0, 0.2, 1];    // 收起：果断加速、柔和落定
const EASE_NOTIFY = [0.30, 0.90, 0.24, 1];  // 通知胶囊变宽/收回
const EXPAND_MS = 460;
const COLLAPSE_MS = 320;
let morphBusy = false; // 面板 morph 进行中（展开/收起）
const nextPaint = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

function panelRectCss() {
  const w = panel.offsetWidth || 460;
  const h = panel.offsetHeight || 520;
  return { x: Math.round(((window.innerWidth - w) / 2) * 10) / 10, y: 0, w, h };
}
function capsuleRectCss() {
  const w = capsule.offsetWidth || 160;
  const h = capsule.offsetHeight || 30;
  return { x: Math.round(((window.innerWidth - w) / 2) * 10) / 10, y: capsule.offsetTop, w, h };
}
function navBarRectCss() {
  const nb = $("navBar");
  const w = nb.offsetWidth || 120, h = nb.offsetHeight || 5;
  return { x: Math.round(((window.innerWidth - w) / 2) * 10) / 10, y: 0, w, h };
}
/* ---------- 圆角抗锯齿形变 ----------
   旧实现由 Rust 逐帧 SetWindowRgn(CreateRoundRectRgn) 直接裁形：1-bit 区域圆弧
   必然是像素阶梯（所有圆角/形变中的锯齿来源）。现改为：
   · 可见形状由 #island 的 CSS clip-path: inset(... round ...) 逐帧绘制 → WebView
     抗锯齿圆弧（平滑）；
   · Rust 侧 rgn 只扩成「起始 ∪ 目标」的矩形包络，不参与圆角裁切；
   · 动画结束静态上报后清除 clip-path，形状交还 CSS border-radius；静态 rgn 已比
     视觉轮廓外扩 RGN_PAD（4 物理 px），1-bit 圆弧落在透明区外侧，同样不裁 AA。 */
let clipNow = null;      // 当前可见轮廓 {x,y,w,h,r}（CSS px）
let clipActive = false;  // #island 是否已施加 clip-path
let clipAnimating = false;
let clipRaf = 0;
function bezierJs(x, x1, y1, x2, y2) {
  const bx = (t) => 3 * (1 - t) * (1 - t) * t * x1 + 3 * (1 - t) * t * t * x2 + t * t * t;
  const by = (t) => 3 * (1 - t) * (1 - t) * t * y1 + 3 * (1 - t) * t * t * y2 + t * t * t;
  const dbx = (t) => 3 * (1 - t) * (1 - t) * x1 + 6 * (1 - t) * t * (x2 - x1) + 3 * t * t * (1 - x2);
  let t = Math.min(1, Math.max(0, x));
  for (let i = 0; i < 8; i++) {
    const d = dbx(t);
    if (Math.abs(d) < 1e-6) break;
    t = Math.min(1, Math.max(0, t - (bx(t) - x) / d));
  }
  return by(t);
}
function applyClip(s) {
  const W = window.innerWidth, H = window.innerHeight;
  const l = Math.max(0, s.x), t = Math.max(0, s.y);
  const r = Math.max(0, W - (s.x + s.w)), b = Math.max(0, H - (s.y + s.h));
  island.style.clipPath = `inset(${t.toFixed(2)}px ${r.toFixed(2)}px ${b.toFixed(2)}px ${l.toFixed(2)}px round ${Math.max(0, s.r).toFixed(2)}px)`;
  clipNow = { x: s.x, y: s.y, w: s.w, h: s.h, r: s.r };
  clipActive = true;
}
function clearClip() {
  if (clipRaf) { cancelAnimationFrame(clipRaf); clipRaf = 0; }
  if (clipActive) { island.style.clipPath = ""; clipActive = false; }
}
function shapeFromDom() {
  if (!expanded && island.classList.contains("nav")) {
    const nb = $("navBar");
    const w = nb.offsetWidth || 120, h = nb.offsetHeight || 5;
    return { x: Math.max(0, (window.innerWidth - w) / 2), y: 0, w, h, r: 2.5 };
  }
  if (expanded) { const p = panelRectCss(); return { ...p, r: 26 }; }
  const c = capsuleRectCss();
  return { ...c, r: c.h / 2 };
}
function ensureClip() {
  if (!clipActive) applyClip(clipNow || shapeFromDom());
}
/* 舞台铺底前必须先锁定 clip-path：否则 stage 全窗深色会在 rgn 包络矩形里露满一帧 */
function stageOn(...cls) {
  ensureClip();
  island.classList.add("stageon", ...cls);
}
/* 静态轮廓落地：解除 clip-path、形状交还 CSS 圆角（形变进行中不干扰） */
function staticClipSync(s) {
  if (clipAnimating) return;
  clearClip();
  clipNow = s;
}
function animRgn(rect, rad, ms, curve) {
  const [c1x, c1y, c2x, c2y] = curve || EASE_IOS;
  const from = clipActive && clipNow ? { ...clipNow } : (clipNow ? { ...clipNow } : shapeFromDom());
  const to = { x: rect.x, y: rect.y, w: rect.w, h: rect.h, r: rad };
  if (clipRaf) { cancelAnimationFrame(clipRaf); clipRaf = 0; }
  clipAnimating = true;
  const t0 = performance.now();
  const dur = Math.max(1, ms);
  const step = (now) => {
    const k = Math.min(1, (now - t0) / dur);
    const e = bezierJs(k, c1x, c1y, c2x, c2y);
    const L = (a, b) => a + (b - a) * e;
    applyClip({ x: L(from.x, to.x), y: L(from.y, to.y), w: L(from.w, to.w), h: L(from.h, to.h), r: L(from.r, to.r) });
    if (k < 1) {
      clipRaf = requestAnimationFrame(step);
    } else {
      clipRaf = 0;
      clipAnimating = false;
      clipNow = to;
    }
  };
  invoke("anim_hot_rect", { x: rect.x, y: rect.y, w: rect.w, h: rect.h, rad, ms, c1x, c1y, c2x, c2y }).catch(() => {});
  step(t0);
  return Promise.resolve();
}

async function expand() {
  // 重入防御：已展开 / morph 进行中（含刚收起的回弹窗）不再重放展开
  if (expanded) { invoke("dbg_ping", { tag: "expand-skip already" }); return; }
  if (morphBusy || Date.now() < morphUntil) { invoke("dbg_ping", { tag: "expand-skip morph" }); return; }
  invoke("dbg_ping", { tag: "expand-run" });
  island.classList.remove("stageon", "closing", "capshow", "morphp", "capshrink");
  capNotifyGen++; // 作废任何未完成的通知收回动画（宽度/红点由展开流程接管）
  // 横线态进入展开：同步移除 nav 类（homeMode 记忆保留：收回时回小横条）
  const fromNav = island.classList.contains("nav");
  if (fromNav) {
    island.classList.remove("nav");
    island.classList.add("closing"); // 过渡准备期胶囊保持隐藏（避免横条淡出时胶囊闪现）
    invoke("dbg_ping", { tag: "nav-leave expand" });
  }
  expanded = true;
  morphBusy = true;
  hotLockUntil = Date.now() + EXPAND_MS + 160;
  morphUntil = Date.now() + EXPAND_MS + 180;
  island.classList.remove("hovered");
  // 通知态进入展开：说明用户已读，立即退出通知展示
  if (capNotifyTimer) { clearTimeout(capNotifyTimer); capNotifyTimer = null; }
  capNotifyGen++;
  island.classList.remove("notifying");
  $("capsule").style.width = "";
  renderNotifs();
  // 面板内容在不可见态先渲染完（把渲染尖峰吸收在动画之前）
  showView(viewIdx);
  // 1) 铺满深色舞台并真正画出这一帧：此后 rgn 轮廓怎么长/过冲，
  //    露出的都是不透明深色（不再有"rgn 大于已绘制内容"的透明空档 → 无白边）
  stageOn();
  await nextPaint();
  if (!expanded) { // 准备期被收回（如失焦）
    island.classList.remove("stageon", "closing");
    morphBusy = false;
    return;
  }
  // 2) 内容入场 + 胶囊淡出，同时 rgn 轮廓按 iOS 弹性曲线从胶囊长成面板
  const pr = panelRectCss();
  island.classList.add("expanded");
  island.classList.remove("closing");
  animRgn(pr, 26, EXPAND_MS, EASE_EXPAND);
  setTimeout(() => {
    if (!expanded) return; // 已被 collapse 接管收尾
    island.classList.remove("stageon");
    morphBusy = false;
    hotLockUntil = 0;
    reportHot();
  }, EXPAND_MS + 40);
  armIdle();
}

function collapse(why = "?") {
  invoke("dbg_ping", { tag: "collapse " + why });
  if (!expanded && !morphBusy) return;
  // 输入框聚焦期间窗口是激活态（set_input_mode(true) 摘掉了 NOACTIVATE）：
  // 任何路径的收回（Esc/热键/点外/悬停收回）都先 blur 输入框，确保
  // set_input_mode(false) 挂回 NOACTIVATE——否则窗口收成胶囊后仍停在前台
  const act = document.activeElement;
  if (act && /INPUT|TEXTAREA/.test(act.tagName)) act.blur();
  expanded = false;
  morphBusy = true;
  morphUntil = Date.now() + COLLAPSE_MS + 160;
  closeSettings();
  disarmIdle();
  closeCtxMenu();
  island.classList.remove("hovered");
  const toNav = homeMode === "nav";
  const target = toNav ? navBarRectCss() : capsuleRectCss();
  const rad = toNav ? 2.5 : target.h / 2;
  hotLockUntil = Date.now() + COLLAPSE_MS + 160;
  // 舞台铺满（rgn 内恒为不透明深色）+ morphp 让面板壳保持不透明；内容立即
  // 淡出，由 rgn 轮廓收成胶囊 / 横条 —— 失焦、点卡跳转也能播完整收回动画
  stageOn("morphp", "closing");
  island.classList.remove("expanded");
  if (!toNav) {
    setTimeout(() => { if (!expanded) island.classList.add("capshow"); }, Math.round(COLLAPSE_MS * 0.42));
  }
  animRgn(target, rad, COLLAPSE_MS, toNav ? EASE_IOS : EASE_COLLAPSE);
  setTimeout(() => {
    if (expanded) { // 期间重入展开：交出收尾类由展开流程接管
      island.classList.remove("stageon", "morphp", "closing", "capshow");
      return;
    }
    if (toNav) {
      landNavInstant();
      invoke("nav_flush", { on: true });
      invoke("dbg_ping", { tag: "collapse-to-bar" });
    }
    island.classList.remove("stageon", "morphp", "closing", "capshow");
    if (toNav) {
      navUnreadSync();
      navBarRgnReport(); // 终态命中盒（比视觉横条宽，带透明余量）
    } else {
      reportHotCapsuleLayout();
    }
    morphBusy = false;
    hotLockUntil = 0;
  }, COLLAPSE_MS + 34);
}

function armIdle() {
  disarmIdle();
  idleTimer = setTimeout(() => {
    // 输入框有焦点时绝不收起（正在打字中）——但仅限窗口仍有焦点时：
    // 窗口已失焦（点去别的程序/桌面）时 Chromium 不会给输入框派发 blur，
    // activeElement 残留输入框只是假象，不能让它把自动收回永久挂住
    if (document.activeElement && /INPUT|TEXTAREA/.test(document.activeElement.tagName)) {
      if (document.hasFocus()) {
        invoke("dbg_ping", { tag: "idle-hold-focus" });
        armIdle();
        return;
      }
      document.activeElement.blur(); // 触发 set_input_mode(false) 挂回 NOACTIVATE
    }
    // 指针停在面板内（静止无 mousemove）时不误收——原实现只看输入焦点，
    // 鼠标静置 8s 必收，即“看着看着视图缩回胶囊”的真因。
    // 真正离开的场景由 Rust force-collapse（屏幕坐标判热区 700ms）兑底，
    // JS idle 只要不误收即可。
    const pr = panelBox();
    if (pr && lastMouse.x >= pr.left - 6 && lastMouse.x <= pr.right + 6 &&
               lastMouse.y >= pr.top - 6 && lastMouse.y <= pr.bottom + 6) {
      invoke("dbg_ping", { tag: "idle-hold-over-panel" });
      armIdle();
      return;
    }
    if (expanded) collapse(`idle moveΔ=${Date.now() - lastMove}`);
  }, 8000);
}
function disarmIdle() { if (idleTimer) { clearTimeout(idleTimer); idleTimer = null; } }

/* 状态机（展开后闲置 8 秒自动回缩；指针静止在面板上时不误收） */
let lastMove = 0;
let lastMouse = { x: -999, y: -999 }; // 最近一次指针位置（idle 判定“是否在面板内”用）
let morphUntil = 0;   // 展开/收起 morph 完成时刻（重入防御窗口）
let homeMode = "";     // 收起形态记忆：""=胶囊、"nav"=小白条——视图收回时据此回到对应状态
let lastWheel = 0; // 最近一次滚轮：切到矮视图时窗口收缩会把指针"甩"出窗口，
                   // mouseleave 随即触发——滚动浏览中不应误收
let hoverTimer = null;  // 悬停展开延时
let barHoverTimer = null; // 小横条悬停展开延时（260ms，与胶囊同节奏；kick 互斥用）
let hotLockUntil = 0;  // morph 动画期热区上报锁：锁内 set_hot_rect 不上报，
                       // 防止动画中间值的视觉盒把 rgn 改小（收/展动画被裁断的根因）
let dragState = null;   // 拖拽中：{sx, sy, moved}
let lastDragEnd = 0;   // 拖拽结束后短暂忽略悬停展开

function panelBox() {
  const p = document.getElementById("panel");
  if (!p) return null;
  const r = p.getBoundingClientRect();
  return { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
}

island.addEventListener("mousemove", (e) => {
  lastMove = Date.now();
  lastMouse = { x: e.clientX, y: e.clientY };
  if (expanded) armIdle();
});
window.addEventListener("mousemove", (e) => { lastMouse = { x: e.clientX, y: e.clientY }; });
capsule.addEventListener("mouseenter", () => {
  setState(true);
  const skip = expanded ? "exp" : dragState ? "drag" :
    island.classList.contains("nav") ? "nav" :
    (Date.now() - lastDragEnd < 700) ? "dragend" :
    !setOn("hoverExpand") ? "noset" : "";
  if (skip) { invoke("dbg_ping", { tag: "cap-enter skip=" + skip }); return; }
  invoke("dbg_ping", { tag: "cap-enter arm" });
  // 不再对窗口做 1px 尺寸抖动预热（force_recompose 会重建 DWM 合成面，
  // 是"点击胶囊偶发白边"的诱因之一）；展开改由舞台层 + 双 rAF 同步首帧
  hoverTimer = setTimeout(() => {
    hoverTimer = null;
    if (lpDown && Date.now() - lpDown.t < 600) return; // 按住等待长按快捷菜单，不展开面板
    // 通知态悬停：直达对应视图（动画切换）——不再自动标读：
    // 未读亮态保持到你点击卡片跳转或回微信/QQ（明暗一键分明）。
    // 日程提醒态悬停 → 日历视图（不是通知）
    if (island.classList.contains("notifying")) {
      const toSched = island.classList.contains("sched-alert");
      if (toSched) { schedOff(); showView(1); }
      else {
        island.classList.remove("notifying");
        if (capNotifyTimer) { clearTimeout(capNotifyTimer); capNotifyTimer = null; }
  capNotifyGen++;
        showView(2);
      }
      expand();
      return;
    }
    // 展开路由（iOS 灵动岛同款优先级）：
    // 有未读（含微信）→ 通知；正在播放 → 音频；默认 → 日历
    const unread = notifUnread > 0 || wxWx || wxQq;
    showView(unread ? 2 : audioOn ? 3 : 1);
    expand();
  }, 260);
});
// 日程提醒态点击胶囊 → 直达日历视图（提醒可交互，不只是看）
capsule.addEventListener("click", () => {
  if (lpFired) { lpFired = false; return; } // 长按菜单刚触发，吞掉这次 click 防止展开面板
  if (!island.classList.contains("sched-alert") || expanded) return;
  schedOff();
  showView(1);
  expand();
});
// hover 兑底：Chromium 偶发丢 mouseenter 时，Rust 侧 watcher 检测到光标
// 驻留热区 850ms 仍未展开 → 强制走一次展开（含小横条态：悬停横线=要求展开）
listenRaw("kick://hover", () => {
  if (expanded || dragState || hoverTimer || barHoverTimer) return;
  if (!setOn("hoverExpand")) return; // 闸门：悬停展开已关（热键呼出不受影响）
  invoke("dbg_ping", { tag: "kick-hover expand" });
  expand();
});
// 收回兑底（根治“移开鼠标后面板迟迟不收”）：rgn 裁剪下窗口在热区外对系统
// “不存在”，鼠标移出后 Chromium 收不到任何事件（mouseleave 永不触发），
// 曾只剩 8s idle。Rust watcher 检测光标离热区 450ms 后强推这里收回。
// 【唯一收回判定源】：JS mouseleave 路径已删（与本判定打架致展开收回循环）
listenRaw("force-collapse", () => {
  if (!expanded) return;
  const ae = document.activeElement;
  if (ae && /INPUT|TEXTAREA/.test(ae.tagName)) {
    // 只在窗口真有焦点（在打字）时才豁免自动收回；窗口已失焦说明输入框
    // 只是残留焦点（Chromium 窗口失焦不 blur 元素），主动清掉继续收回
    if (document.hasFocus()) return;
    ae.blur();
  }
  invoke("dbg_ping", { tag: "rust-collapse" });
  collapse("rust-leave");
});
// 胶囊两态切换：Ctrl+Alt+N 胶囊 ↔ 小白条（Esc 小白条回胶囊）
listenRaw("hotkey://nav", () => {
  if (!setOn("altDodge")) return; // 闸门（沿用旧开关数据位）
  invoke("dbg_ping", { tag: "hotkey nav" });
  if (island.classList.contains("nav")) navOff("hotkey");
  else navOn();
});
// 全局热键 Ctrl+Alt+I：呼出/收起（托盘隐藏时 Rust 侧已先恢复窗口）；
// 展开路由与悬停一致：未读→通知，播放中→音频，默认→日历
listenRaw("hotkey://toggle", () => {
  invoke("dbg_ping", { tag: "hotkey toggle, expanded=" + expanded });
  if (expanded) { collapse("hotkey"); return; }
  const unread = notifUnread > 0 || wxWx || wxQq;
  showView(unread ? 2 : audioOn ? 3 : 1);
  expand();
});
capsule.addEventListener("mouseleave", () => {
  setState(false);
  invoke("dbg_ping", { tag: "cap-leave" + (hoverTimer ? " cancel" : "") });
  if (hoverTimer) { clearTimeout(hoverTimer); hoverTimer = null; }
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (island.classList.contains("nav")) { navOff("esc"); return; } // 小白条态 Esc 回胶囊
  if (setOpen) { closeSettings(); return; } // 设置层先关，再 Esc 才收面板
  if (expanded) collapse("esc");
});
// 小白条点击 → 回胶囊并展开面板（未读优先入通知视图）
$("navBar").addEventListener("click", () => {
  const unread = notifUnread > 0 || wxWx || wxQq;
  showView(unread ? 2 : audioOn ? 3 : 1);
  setTimeout(() => expand(), 60);
});
// 小白条悬停 260ms → 展开视图（与胶囊悬停同款节奏与路由；进面板后
// 按对应态收回：homeMode 记忆保证收回回小横条再非胶囊）
$("navBar").addEventListener("mouseenter", () => {
  if (expanded || dragState || hoverTimer || barHoverTimer) return;
  // 闸门：悬停展开已关（悬停胶囊/悬停横条都不自动展开；热键呼出不受影响）
  if (!setOn("hoverExpand")) { invoke("dbg_ping", { tag: "bar-enter skip=noset" }); return; }
  barHoverTimer = setTimeout(() => {
    barHoverTimer = null;
    invoke("dbg_ping", { tag: "bar-hover expand" });
    const unread = notifUnread > 0 || wxWx || wxQq;
    showView(unread ? 2 : audioOn ? 3 : 1);
    expand(); // expand 内部自动退出横线态（移除类，保留 homeMode 记忆）
  }, 260);
});
$("navBar").addEventListener("mouseleave", () => {
  if (barHoverTimer) { clearTimeout(barHoverTimer); barHoverTimer = null; }
});
// 收回判定【单源 = Rust 光标判定】：rgn 裁剪 + DWM 合成层重挂 + 焦点切换
// 会让 Chromium 在指针并未离开时偶发 document mouseleave（用户日志实证：
// bar-hover expand → nav-leave expand → collapse leave moveΔ≈243 → 循环，
// 1.5s 周期的"展开收回律动"）。JS 侧 mouseleave 与 Rust 屏幕-coordinate
// 判定打架——删 JS 收回路径，全部交给 Rust force-collapse（指针真离
// 热区持续 450ms 才收，不受 Chromium hover 状态影响）；输入焦点例外
// Rust 侧已知（activeElement 检查由 force-collapse 处理器承担）。
// （旧实现：document mouseleave → 240ms → collapse，见 run125 日志循环）

/* ---------- 拖拽移动：按住收起态胶囊，或展开态的左侧拖拽把手（握把+标题）拖动窗口 ---------- */
function startDrag(e) {
  if (e.button !== 0) return;
  if (e.target.closest("button")) return; // 交互控件不触发拖拽
  if (hoverTimer) { clearTimeout(hoverTimer); hoverTimer = null; } // 按下即抢断悬停展开
  dragState = { sx: e.screenX, sy: e.screenY, moved: false, keepPanel: false };
  if (expanded) { dragState.moved = true; dragState.keepPanel = true; } // 展开态拖拽：保持展开
}
capsule.addEventListener("mousedown", startDrag);
// 展开态：仅左侧把手可拖（中间视图图标/右侧设置不参与拖拽）
$("panelDrag").addEventListener("mousedown", startDrag);
window.addEventListener("mousemove", (e) => {
  if (!dragState) return;
  const dx = e.screenX - dragState.sx, dy = e.screenY - dragState.sy;
  if (!dragState.moved) {
    if (Math.abs(dx) < 4 && Math.abs(dy) < 4) return;
    dragState.moved = true;
    capsule.classList.add("dragging");
    if (expanded && !dragState.keepPanel) collapse("drag-capsule"); // 拖胶囊时先收起面板
  }
  dragState.sx = e.screenX; dragState.sy = e.screenY;
  // CSS 增量交给 Rust 换算物理像素并 clamp 在屏幕内
  invoke("move_window", { dx, dy }).catch(() => {});
});
window.addEventListener("mouseup", () => {
  if (dragState && dragState.moved) {
    lastDragEnd = Date.now();
    capsule.classList.remove("dragging");
  }
  dragState = null;
});
/* 胶囊右键 → 墨岩风菜单（恢复居中等；原先无 UI 直接动作） */
const CTX_RECENT = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v3M12 18v3M3 12h3M18 12h3"/><circle cx="12" cy="12" r="6.2"/></svg>';
const CTX_GEAR = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3.2"/><path d="M12 2.8v2.4M12 18.8v2.4M2.8 12h2.4M18.8 12h2.4M5.5 5.5l1.7 1.7M16.8 16.8l1.7 1.7M18.5 5.5l-1.7 1.7M7.2 16.8l-1.7 1.7"/></svg>';
function ctxRecenter(e) {
  e.preventDefault();
  openCtxMenu(e.clientX, e.clientY, [
    { label: "恢复居中", ico: CTX_RECENT, tip: "拖歪后回中", fn: () => {
        invoke("reset_anchor")
          .then(() => invoke("dbg_ping", { tag: "reset-anchor ok" }))
          .catch((err) => invoke("dbg_ping", { tag: "reset-anchor ERR " + err }));
      } },
    { label: "设置", ico: CTX_GEAR, fn: () => openSettings() },
  ]);
}
capsule.addEventListener("contextmenu", ctxRecenter);
// 胶囊 hover 不再弹拖拽提示（鼠悬即出观感差）；右键菜单保留可发现性

/* ---- 自绘 tooltip：全站替代系统原生 title 气泡（白底黑字直角与墨岩
   风格割裂）。事件委托 + 单例浮层，跟随目标元素下方（贴底翻转） */
(() => {
  const tip = document.createElement("div");
  tip.id = "tipBox";
  tip.hidden = true;
  document.body.appendChild(tip);
  document.addEventListener("mouseover", (e) => {
    const el = e.target.closest("[data-tip]");
    if (!el || !el.dataset.tip) { tip.hidden = true; return; }
    tip.textContent = el.dataset.tip;
    tip.hidden = false;
    const r = el.getBoundingClientRect();
    tip.style.left = Math.max(4, Math.min(r.left + r.width / 2 - tip.offsetWidth / 2,
      window.innerWidth - tip.offsetWidth - 4)) + "px";
    // data-tip-pos="top"：强制显示在元素上方（音频控制键/进度条：下方紧邻音量排，
    // 默认向下弹出会压住下一行控件）；空间不足时才翻回下方
    const wantTop = el.dataset.tipPos === "top";
    const above = r.top - tip.offsetHeight - 7;
    const below = r.bottom + 6;
    let top;
    if (wantTop) top = above >= 4 ? above : Math.min(window.innerHeight - tip.offsetHeight - 4, below);
    else top = below + tip.offsetHeight < window.innerHeight ? below : Math.max(4, r.top - tip.offsetHeight - 6);
    tip.style.top = top + "px";
  });
  document.addEventListener("mouseout", (e) => {
    if (e.target.closest && e.target.closest("[data-tip]")) tip.hidden = true;
  });
  // 静态残留兜底：把改版前页面上遗留的 title 全部转 data-tip
  document.querySelectorAll("[title]").forEach((el) => {
    if (!el.dataset.tip) el.dataset.tip = el.title;
    el.removeAttribute("title");
  });
})();
/* 面板右键同款菜单（不需要先收起再右键胶囊）；视图图标/设置按钮不劫持 */
document.querySelector(".panel-head").addEventListener("contextmenu", (e) => {
  if (e.target.closest("#viewNav, .ph-set")) return;
  ctxRecenter(e);
});
// 面板头同上：不弹 hover 提示

/* （Alt 躲闪已下线：改为 Ctrl+Alt+N 热键切导航条态；设置开关沿用 altDodge
   数据位，UI 文案已更新为「热键切导航条」） */

/* ============================================================
   胶囊两状态机：胶囊（默认悬浮）/ 小白条（屏幕顶端中央极简横线）
   切换：Ctrl+Alt+N 往返；小白条点击回胶囊并展开。
   小白条语义：占地最小化的常驻形态——不遮挡内容，但保留消息
   提示（来消息横线泛红呼吸）与全部通知能力（点击唤起）。
   ============================================================ */
// 小白条态：锚点回屏幕顶端中央，胶囊/面板隐藏，横线常驻
function navOn() {
  homeMode = "nav"; // 先记忆收起形态：展开态收回时直接由 rgn morph 收成横条
  if (expanded) { collapse("nav"); return; }
  if (morphBusy || Date.now() < morphUntil) return;
  if (island.classList.contains("nav")) return;
  morphBusy = true;
  morphUntil = Date.now() + 340;
  hotLockUntil = Date.now() + 340;
  // 舞台垫底 + rgn 轮廓从胶囊长/缩成横条（与展开/收回同一套形变语言）
  stageOn("nav");
  // 窗口贴合屏幕物理顶端：锚点姿态 y=6 物理，横线态要 y=0（真贴边）
  invoke("nav_flush", { on: true });
  invoke("dbg_ping", { tag: "nav-on" });
  const nb = navBarRectCss();
  animRgn(nb, 2.5, 300, EASE_IOS);
  navUnreadSync();
  setTimeout(() => {
    if (!island.classList.contains("nav") || expanded) return; // 期间被展开接管
    island.classList.remove("stageon");
    morphBusy = false;
    hotLockUntil = 0;
    navBarRgnReport(); // 终态命中盒（比视觉横条宽，带透明余量）
  }, 330);
}
/* 退出小白条态：回胶囊（rgn 从横线轮廓长成胶囊，舞台垫底零透明像素） */
function navOff(why) {
  homeMode = "";
  if (!island.classList.contains("nav") || expanded || morphBusy) return;
  morphBusy = true;
  morphUntil = Date.now() + 360;
  hotLockUntil = Date.now() + 360;
  stageOn();
  island.classList.remove("nav");
  invoke("nav_flush", { on: false }); // 回胶囊：窗口回锚点摆位（y=6 物理悬浮语义）
  invoke("dbg_ping", { tag: "nav-off " + why });
  const cr = capsuleRectCss();
  animRgn(cr, cr.h / 2, 320, EASE_IOS);
  setTimeout(() => {
    if (expanded) { if (!island.classList.contains("stageon")) island.classList.remove("stageon"); return; }
    island.classList.remove("stageon");
    morphBusy = false;
    hotLockUntil = 0;
    reportHotCapsuleLayout();
  }, 350);
}
/* 关闭「热键切小白条」时退出横条态：清 homeMode 记忆（展开中的面板收回直接回胶囊），
   若正停在横条且未在形变中则立即 navOff；形变中则稍后补一次（避免卡死在横条） */
function leaveNavIfAny(why) {
  homeMode = "";
  if (island.classList.contains("nav") && !expanded) {
    if (!morphBusy) navOff(why);
    else setTimeout(() => { if (!expanded && island.classList.contains("nav")) navOff(why); }, 420);
  }
}
/* 横线态命中域：宽度外扩 30+30（横线细好命中），高度上贴屏顶无缝隙、
   下只延伸到 8px（视觉横线 5px + 3px 容差）——旧实现 +3+14 = 22 CSS 高，
   其中 14px 预停区全落在横线【下方】：视觉 5 CSS 线下方有 33 物理 px
   隐形拦截带挡桌面操作（"横线下方几 px 不能操作"的真凶，pad_bottom 微调
   治标未治本）。贴顶悬停的入岛命中由 Rust hot_contains 护栏条带兜底。
   守卫：仅横线态可上报——navOn 展开面板后此排队的窄域会把面板 rgn
   裁回窄条 → 指针出域 → 收回 → 又悬停展开 → 死循环 */
function navBarRgnReport() {
  if (!island.classList.contains("nav") || expanded) return;
  // 布局盒（offset*）：横条淡入有 scaleX(.35→1) 过渡，getBoundingClientRect
  // 会取到中间缩放的窄盒 → rgn 比视觉横条窄、两侧被裁
  const nb = $("navBar");
  const w = nb.offsetWidth || 120;
  const h = nb.offsetHeight || 5;
  const x = Math.max(0, (window.innerWidth - w) / 2);
  // 诊断：坐标系直读（坐标系谜团排查——CSS 域、视口尺寸、DPR 一次报清）
  invoke("dbg_ping", { tag: `navrgn css=(${Math.round(x)},0,${w},${h}) vw=${window.innerWidth} dpr=${window.devicePixelRatio}` });
  if (w > 10) {
    // rgn = 视觉横条精确盒（失焦不露白）；命中容差只留贴边极小余量
    // （左右 6 / 下 2）：小白条本意就是不遮挡操作内容，旧 30/30/8 的悬停
    // 触发带会在横条两侧和下方形成一大片隐形拦截区，误触展开
    setHitPad(6, 0, 6, 2);
    staticClipSync({ x, y: 0, w, h, r: 2.5 });
    invoke("set_hot_rect", { x, y: 0, w, h });
  }
}
/* 小白条未读提示：有未读/IM 未读 → 横线泛红呼吸（不弹胶囊，形态保持极简） */
function navUnreadSync() {
  const nb = $("navBar");
  if (nb) nb.classList.toggle("unread", !!(notifUnread > 0 || wxWx || wxQq));
}
/* 切回横条的落地挡板：与 rgn 到位同一帧、无过渡地把横条画成终态（navinstant），
   两帧后解除（此后 nav 态样式目标不变，不会触发过渡）。用于面板收回横条、
   通知/日程提醒收回横条——避免横条从 opacity 0 / scaleX(.35) 淡入的 300ms 里
   rgn 盒内没有不透明像素而透出壁纸（闪一下 / 胶囊看着消失）。 */
function landNavInstant() {
  island.classList.add("nav", "navinstant");
  requestAnimationFrame(() => requestAnimationFrame(() => island.classList.remove("navinstant")));
}
/* 形态自愈看门狗：通知弹层/收回途中若被「直接打开程序」引发的未读已读、新通知、
   失焦等事件打断，stageon 铺底或 clip-path 可能残留。空闲态发现残留即清舞台与
   裁剪并重报终态热区（v213 起 #stage 与 #capsule/#navBar 同色，残留不再表现为色差）。 */
function shapeGuard() {
  if (expanded || morphBusy || clipAnimating || Date.now() < hotLockUntil) return;
  const bad = island.classList.contains("stageon") || island.classList.contains("capshrink")
    || (clipActive && !island.classList.contains("nav") && !island.classList.contains("notifying"));
  if (!bad) return;
  island.classList.remove("stageon", "capshrink", "morphp", "closing");
  $("capsule").style.width = "";
  clearClip();
  if (island.classList.contains("nav")) navBarRgnReport();
  else reportHotCapsuleLayout();
  invoke("dbg_ping", { tag: "shape-guard heal" });
}
setInterval(shapeGuard, 1200);

/* 滚轮 / 触控板轮播视图 */
/* ---------- 悬停胶囊滚轮调音量/亮度（iOS 式悬浮反馈条）---------- */
const TUNE_VOL_ICO = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6.5 9H3.5v6h3L11 19z"/><path d="M15.5 8.8a4.5 4.5 0 0 1 0 6.4M18.3 6.2a8.2 8.2 0 0 1 0 11.6"/></svg>';
const TUNE_BRI_ICO = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2.8v2.2M12 19v2.2M2.8 12H5M19 12h2.2M5.5 5.5l1.6 1.6M16.9 16.9l1.6 1.6M18.5 5.5l-1.6 1.6M7.1 16.9l-1.6 1.6"/></svg>';
let tuneTimer = 0;
function tuneHudShow(kind, pct) {
  const hud = $("tuneHud");
  if (!hud) return;
  $("tuneIco").innerHTML = kind === "brightness" ? TUNE_BRI_ICO : TUNE_VOL_ICO;
  $("tuneFill").style.width = (pct == null ? 0 : Math.max(0, Math.min(100, pct))) + "%";
  $("tuneNum").textContent = pct == null ? "不支持" : Math.round(pct) + "%";
  hud.hidden = false;
  requestAnimationFrame(() => hud.classList.add("show"));
  const w = hud.offsetWidth || 148, h = hud.offsetHeight || 32;
  invoke("grow_rgn", { x: Math.round(((window.innerWidth - w) / 2) * 10) / 10, y: hud.offsetTop, w, h }).catch(() => {});
  if (tuneTimer) clearTimeout(tuneTimer);
  tuneTimer = setTimeout(tuneHudHide, 1100);
}
function tuneHudHide() {
  tuneTimer = 0;
  const hud = $("tuneHud");
  if (hud) { hud.classList.remove("show"); setTimeout(() => { if (!tuneTimer) hud.hidden = true; }, 200); }
  if (island.classList.contains("nav")) navBarRgnReport();
  else if (!expanded && !morphBusy) reportHotCapsuleLayout();
}
async function tuneStep(delta, shift) {
  const kind = (settings.wheelDefault === "brightness") !== !!shift ? "brightness" : "volume";
  const cmd = kind === "brightness" ? "brightness_step" : "audio_level";
  try {
    const pct = await invoke(cmd, { delta });
    tuneHudShow(kind, typeof pct === "number" ? pct : null);
  } catch { tuneHudShow(kind, null); }
}
/* ---------- 长按胶囊快捷开关（iOS 控制:center 风格 2×2 面板）---------- */
const LM_ICONS = {
  dnd: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5z"/></svg>',
  mute: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6.5 9H3.5v6h3L11 19z"/><path d="M16 9l5 6M21 9l-5 6"/></svg>',
  wifi: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 8.5a14 14 0 0 1 19 0M5.8 12a9.2 9.2 0 0 1 12.4 0M9.2 15.5a4.4 4.4 0 0 1 5.6 0"/><circle cx="12" cy="19" r="1" fill="currentColor" stroke="none"/></svg>',
  bt: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M7 7.5 17 16.5 12 20.5V3.5l5 4L7 16.5"/></svg>',
};
let lpDown = null, lpTimer = 0, lpFired = false, lmOpen = false, lmTimer = 0;
function longMenuOpen() {
  lpTimer = 0; lpDown = null; lpFired = true;
  if (hoverTimer) { clearTimeout(hoverTimer); hoverTimer = null; }
  const menu = $("longMenu");
  if (!menu) return;
  $("lmDndIco").innerHTML = LM_ICONS.dnd;
  $("lmMuteIco").innerHTML = LM_ICONS.mute;
  $("lmWifiIco").innerHTML = LM_ICONS.wifi;
  $("lmBtIco").innerHTML = LM_ICONS.bt;
  $("lmDndState").classList.toggle("on", !setOn("notifyPopup"));
  invoke("audio_level", { delta: 0 }).then((v) => {
    $("lmMuteState").classList.toggle("on", v === 0);
  }).catch(() => {});
  lmOpen = true;
  menu.hidden = false;
  requestAnimationFrame(() => menu.classList.add("show"));
  const w = menu.offsetWidth || 168, h = menu.offsetHeight || 134;
  invoke("grow_rgn", { x: Math.round(((window.innerWidth - w) / 2) * 10) / 10, y: menu.offsetTop, w, h }).catch(() => {});
  invoke("dbg_ping", { tag: "long-menu open" });
  if (lmTimer) clearTimeout(lmTimer);
  lmTimer = setTimeout(longMenuClose, 4500);
}
function longMenuClose() {
  if (!lmOpen) return;
  lmOpen = false; lpFired = false;
  if (lmTimer) { clearTimeout(lmTimer); lmTimer = 0; }
  const menu = $("longMenu");
  if (menu) { menu.classList.remove("show"); setTimeout(() => { if (!lmOpen) menu.hidden = true; }, 200); }
  if (island.classList.contains("nav")) navBarRgnReport();
  else if (!expanded && !morphBusy) reportHotCapsuleLayout();
}
capsule.addEventListener("mousedown", (e) => {
  if (e.button !== 0 || !setOn("longPressMenu") || expanded || morphBusy) return;
  lpDown = { x: e.clientX, y: e.clientY, t: Date.now() };
  lpTimer = setTimeout(() => { if (lpDown && !dragState) longMenuOpen(); }, 520);
});
window.addEventListener("mousemove", (e) => {
  if (!lpDown) return;
  if (Math.hypot(e.clientX - lpDown.x, e.clientY - lpDown.y) > 6) {
    lpDown = null;
    if (lpTimer) { clearTimeout(lpTimer); lpTimer = 0; }
  }
});
window.addEventListener("mouseup", () => {
  lpDown = null;
  if (lpTimer) { clearTimeout(lpTimer); lpTimer = 0; }
});
window.addEventListener("mousedown", (e) => {
  if (lmOpen && e.target && !(e.target.closest && e.target.closest("#longMenu"))) longMenuClose();
});
$("longMenu")?.addEventListener("click", async (e) => {
  const btn = e.target.closest(".lm-item");
  if (!btn) return;
  const act = btn.dataset.act;
  if (act === "dnd") toggleSet("notifyPopup");
  else if (act === "mute") invoke("volume_key", { action: "mute" }).catch(() => {});
  else if (act === "wifi") invoke("open_wifi_settings").catch(() => {});
  else if (act === "bt") invoke("open_bt_settings").catch(() => {});
  invoke("dbg_ping", { tag: "long-menu " + act });
  longMenuClose();
});

window.addEventListener("wheel", (e) => {
  // 收起态悬停胶囊滚轮：调音量/亮度（Shift 反向），不触发视图轮播
  if (!expanded && !setOpen && setOn("wheelTune") && !island.classList.contains("nav")
      && e.target && e.target.closest && e.target.closest("#capsule") && Math.abs(e.deltaY) > 0) {
    e.preventDefault();
    tuneStep(e.deltaY > 0 ? -1 : 1, e.shiftKey);
    return;
  }
  if (!expanded || setOpen) return; // 设置层内滚轮只滚动设置内容，不轮播
  // 日历视图的滚轮 = 翻月（#v-calendar 自身监听已处理并 preventDefault）→ 不再轮播视图
  if (e.defaultPrevented || (e.target.closest && e.target.closest("#v-calendar"))) return;
  // 列表内部滚动 = 浏览列表，不切换视图（滚轮冒泡会误触轮播）：
  // 进程/通知/蓝牙设备/剪贴板四个可滚列表全部豁免
  if (e.target.closest && e.target.closest(".sys-procs, .nt-list, .bt-devs, .cl-list")) return;
  // 视图本体超高滚动（max-height 560 生效时）：滚轮优先浏览内容，不切视图
  const av = e.target.closest && e.target.closest(".view.active");
  if (av && av.scrollHeight > av.clientHeight + 4) return;
  const now = Date.now();
  lastWheel = now; // 被锁定的滚动也是交互证据，先记录再判锁
  if (now - wheelLock < 350) return;
  wheelLock = now;
  lastMove = now;
  cycleView(e.deltaY > 0 ? 1 : -1);
}, { passive: true });

/* 视图开关：可见视图集合（设置视图永远可见）；滚轮/圆点只在可见集合内轮播 */
function viewOn(i) { return (settings.views || {})[VIEWS[i].key] !== false; }
function visibleIdxs() { return VIEWS.map((v, i) => i).filter((i) => viewOn(i)); }

function cycleView(dir) {
  const vis = visibleIdxs();
  if (!vis.length) return;
  const at = vis.indexOf(viewIdx);
  showView(vis[((at < 0 ? 0 : at) + dir + vis.length) % vis.length], dir);
}

/* 当前视图切换动画（同一时刻只保留一轮；快速连切时立即清掉上一轮） */
let viewMotion = null;
function clearViewMotion() {
  const m = viewMotion;
  if (!m) return;
  viewMotion = null;
  try { m.aOut.cancel(); m.aIn.cancel(); } catch { }
  m.out.classList.remove("view-leaving");
}
const reduceMotion = () => window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function showView(i, dir = 0) {
  if (!viewOn(i)) i = visibleIdxs()[0] ?? 0; // 目标被隐藏（默认视图被关等）→ 跳首个可见
  const prevIdx = viewIdx;
  const prevEl = VIEWS[prevIdx] ? $(VIEWS[prevIdx].id) : null;
  const el = $(VIEWS[i].id);
  const changed = prevIdx !== i && prevEl && prevEl !== el;
  if (dir === 0 && changed) dir = i > prevIdx ? 1 : -1; // 点图标：按索引方向滑
  viewIdx = i;
  // 视图切换过渡：仅展开态切到不同视图时播放；新视图进普通流（决定面板高度），
  // 旧视图 absolute 淡出、脱离文档流不参与高度 → rgn/热区一步到位不逐帧抖动。
  // 只用 opacity + translateX（合成器属性），无亚像素布局抖动/无高度形变。
  clearViewMotion();
  VIEWS.forEach((v, k) => {
    const node = $(v.id);
    if (k !== i) node.classList.remove("active");
    node.classList.remove("view-leaving");
  });
  el.classList.add("active");
  if (VIEWS[i] && VIEWS[i].key === "audio") { specKick(); lyricKick(); }
  if (changed && expanded && !reduceMotion()) {
    prevEl.classList.add("view-leaving");
    const aOut = prevEl.animate(
      [{ opacity: 1, transform: "translateX(0px)" }, { opacity: 0, transform: `translateX(${-dir * 14}px)` }],
      { duration: 150, easing: "cubic-bezier(.4, 0, .6, 1)", fill: "forwards" }
    );
    const aIn = el.animate(
      [{ opacity: 0, transform: `translateX(${dir * 22}px)` }, { opacity: 1, transform: "translateX(0px)" }],
      { duration: 240, delay: 20, easing: "cubic-bezier(.22, .8, .25, 1)", fill: "backwards" }
    );
    const m = { out: prevEl, aOut, aIn };
    viewMotion = m;
    // 结束即 cancel：fill:forwards/backwards 的已结束动画会继续压住 opacity/transform，
    // 旧视图下次再显示时会保持 opacity:0 隐身（必须清掉动画效果）
    aOut.onfinish = () => { if (viewMotion === m) { prevEl.classList.remove("view-leaving"); try { aOut.cancel(); } catch { } } };
    aIn.onfinish = () => { if (viewMotion === m) { viewMotion = null; try { aIn.cancel(); } catch { } } };
  }
  $("viewTitle").textContent = VIEWS[i].name;
  // 每次进入 / 展开日历视图都回到当前月（老曹 2026-12-23：之前停在翻过的月份）
  if (VIEWS[i].key === "calendar") calGotoToday();
  const tipBox = $("tipBox");
  if (tipBox) tipBox.hidden = true; // 切视图后不留上一视图元素的悬停提示
  // 看过即清胶囊红点：切到通知视图 = 已看过最新通知；卡片未读高亮仍需点击才熄
  if (expanded && VIEWS[i].key === "notify") { ntSeqSeen = ntSeq; $("capDot").hidden = true; syncCapSigs(); }
  syncViewNav();
  armIdle();
  if (!expanded) return;
  panel.scrollTop = 0; // 清掉上一视图可能残留的面板滚动量（否则新视图顶部被裁一截）
  // 切换视图即时到位：不再为高度差播 rgn 轮廓形变（旧版从旧高度逐帧长到新高度，
  // 视觉上就是"新内容从上往下慢慢铺出来"，叠加玻璃材质重绘时更卡）——热区/rgn 一步对齐
  if (!morphBusy) reportHot();
  // 进入监控视图立即拉一轮数据（轮询已改为仅该视图可见时运行）
  if (VIEWS[i] && VIEWS[i].key === "sys") { loadSysStat(); loadSysProcs(); loadHostInfo(); loadDiskTemp(); }
}

/* 视图图标导航：只渲染可见视图（视图开关联动；data-idx 记原索引）。
   滑块 .vn-thumb 由 syncViewNav 定位，切换时平滑滑动到激活图标背后 */
function syncViewNav(instant = false) {
  const host = $("viewNav");
  if (!host) return;
  const thumb = host.querySelector(".vn-thumb");
  if (!thumb) return;
  host.querySelectorAll(".vn-btn").forEach((b) => {
    const on = +b.dataset.idx === viewIdx;
    b.classList.toggle("on", on);
    b.setAttribute("aria-selected", on ? "true" : "false");
  });
  const cur = host.querySelector(".vn-btn.on");
  if (!cur) { thumb.style.opacity = "0"; return; }
  const place = () => {
    const hr = host.getBoundingClientRect(), cr = cur.getBoundingClientRect();
    if (!cr.width) return; // 面板尚未布局（极端首帧）→ 下一次 rAF 再校准
    thumb.style.opacity = "1";
    thumb.style.width = cr.width + "px";
    thumb.style.height = cr.height + "px";
    thumb.style.transform = `translateX(${cr.left - hr.left}px)`;
  };
  if (instant) {
    thumb.style.transition = "none";
    place();
    requestAnimationFrame(() => requestAnimationFrame(() => { thumb.style.transition = ""; }));
  } else {
    place();
    requestAnimationFrame(place); // 布局/字体就绪后再校准一次
  }
}
function rebuildViewNav() {
  const host = $("viewNav");
  if (!host) return;
  clearViewMotion();
  host.innerHTML = '<span class="vn-thumb" aria-hidden="true"></span>';
  VIEWS.forEach((v, k) => {
    if (!viewOn(k)) return;
    const b = document.createElement("button");
    b.type = "button";
    b.className = "vn-btn" + (k === viewIdx ? " on" : "");
    b.dataset.idx = String(k);
    b.dataset.tip = v.name;
    b.setAttribute("role", "tab");
    b.setAttribute("aria-label", v.name);
    b.setAttribute("aria-selected", k === viewIdx ? "true" : "false");
    b.innerHTML = VIEW_ICONS[v.key] || "";
    b.addEventListener("click", (e) => { e.stopPropagation(); showView(k); });
    host.appendChild(b);
  });
  syncViewNav(true);
}
rebuildViewNav();

/* ============================================================
   天气
   ============================================================ */
const WX_SUN = `<svg viewBox="0 0 24 24" fill="none" stroke="var(--accent)" stroke-width="1.7" stroke-linecap="round"><circle cx="9" cy="9" r="3.2"/><path d="M9 2.2v2M9 13.8v2M2.2 9h2M13.8 9h2M4.2 4.2l1.4 1.4M12.4 12.4l1.4 1.4M13.8 4.2l-1.4 1.4M4.2 13.8l1.4-1.4"/><path d="M10.5 20.5h6.5a3.2 3.2 0 0 0 .3-6.4 4.6 4.6 0 0 0-8.8 1.1 2.6 2.6 0 0 0 2 5.3z" stroke="var(--ink-1)"/></svg>`;
const WX_CLOUD = `<svg viewBox="0 0 24 24" fill="none" stroke="var(--ink-2)" stroke-width="1.8" stroke-linecap="round"><path d="M7 17h10a4 4 0 0 0 .6-8A5.5 5.5 0 0 0 7.5 8.5 4.3 4.3 0 0 0 7 17z"/></svg>`;
const WX_RAIN = `<svg viewBox="0 0 24 24" fill="none" stroke="var(--blue-soft)" stroke-width="1.8" stroke-linecap="round"><path d="M7 14h10a4 4 0 0 0 .6-8A5.5 5.5 0 0 0 7.5 5.5 4.3 4.3 0 0 0 7 14z"/><path d="M9 17l-1 3M13 17l-1 3M17 17l-1 3"/></svg>`;
const WX_SNOW = `<svg viewBox="0 0 24 24" fill="none" stroke="var(--sky)" stroke-width="1.6" stroke-linecap="round"><path d="M12 2.6v18.8M4 7.2l16 9.6M20 7.2L4 16.8"/><path d="M12 2.6l-2 2M12 2.6l2 2M12 21.4l-2-2M12 21.4l2-2"/></svg>`;

function wxIcon(code) {
  if (code === 0) return WX_SUN.replace(/9cy|9v/, "");
  if (code <= 2) return WX_SUN;
  if (code <= 48) return WX_CLOUD;
  if (code >= 71 && code <= 77) return WX_SNOW;   // 雪
  if (code >= 85 && code <= 86) return WX_SNOW;    // 阵雪
  if (code >= 95) return WX_RAIN;                  // 雷雨
  return WX_RAIN;                                  // 雨 / 阵雨（51-82）
}
function wxName(code) {
  if (code === 0) return "晴";
  if (code <= 2) return "多云";
  if (code === 3) return "阴";
  if (code <= 48) return "雾";
  if (code <= 67) return "雨";
  if (code <= 77) return "雪";
  if (code <= 82) return "阵雨";
  if (code >= 95) return "雷雨";
  return "—";
}

/* 恶劣天气预警 / 节假日彩蛋（按日去重，不亮红点、彩蛋不响铃） */
const EGG_KEY = "inkrock.eggs";
let eggSeen = {};
try { eggSeen = JSON.parse(localStorage.getItem(EGG_KEY) || "{}"); } catch { }
function eggMark(k) {
  const today = new Date().toDateString();
  if (eggSeen[k] === today) return false;
  eggSeen[k] = today;
  localStorage.setItem(EGG_KEY, JSON.stringify(eggSeen));
  return true;
}
function eggToast(title, msg, cls = "system", sound = false) {
  ntInsert({ app: title, title: msg, body: "", time: Date.now() }, false);
  if (sound) chime("remind");
  if (setOn("notifyPopup")) capsuleNotify(title, msg, { cls });
}
function weatherAlertCheck(w) {
  if (!setOn("weatherAlert") || w.mock) return;
  const c = +w.code, wind = +w.wind || 0;
  let msg = "";
  if (c >= 95) msg = "雷雨天气，注意避雨与用电安全";
  else if (c >= 65 || (c >= 80 && c <= 82)) msg = "强降雨，出门记得带伞";
  else if (c >= 75 || c === 85 || c === 86) msg = "大雪，注意路面湿滑";
  else if (wind >= 50) msg = `大风 ${Math.round(wind)} km/h，注意高空坠物`;
  else if (c === 48) msg = "冻雾，能见度低注意行车安全";
  if (!msg || !eggMark("wx:" + new Date().toDateString())) return;
  eggToast("天气预警", msg, "system", true);
  invoke("dbg_ping", { tag: "weather-alert " + c });
}
const EGG_DAYS = { "12-25": "圣诞快乐", "12-24": "平安夜快乐", "02-14": "情人节快乐", "06-01": "儿童节快乐", "11-11": "光棍节快乐" };
function holidayEggCheck() {
  if (!setOn("holidayEgg")) return;
  const now = new Date();
  const key = `${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  const hol = holidays && holidays[key];
  const name = (hol && hol.holiday && hol.name) ? hol.name : EGG_DAYS[key];
  if (!name) return;
  if (!eggMark("hol:" + now.getFullYear() + "-" + key)) return;
  const msg = /快乐|夜$/.test(name) ? name : `${name}快乐`;
  eggToast("墨岩灵动岛", msg, "todo", false);
  invoke("dbg_ping", { tag: "holiday-egg " + key });
}

async function loadWeather() {
  try {
    const w = await invoke("get_weather");
    $("wxTemp").textContent = Math.round(w.temp);
    $("wxCity").textContent = `${w.city || "深圳市"} · ${wxName(w.code)} · 风速 ${Math.round(w.wind)} km/h`;
    $("wxIcon").innerHTML = wxIcon(w.code);
    $("wxMock").hidden = !w.mock;
    wxNow = { temp: w.temp, code: w.code };
    renderCapClock(); // 胶囊默认内容「时间+天气」同步刷新
    weatherAlertCheck(w);

    const hh = new Date().getHours();
    const hrs = (w.hours || []).filter((h) => parseInt(h.time.slice(11, 13), 10) >= hh).slice(0, 6);
    $("wxHours").innerHTML = hrs.map((h, i) => `
      <div class="wx-h">
        <span class="t">${i === 0 ? "现在" : h.time.slice(11, 16)}</span>
        ${wxIcon(h.code)}
        <b>${Math.round(h.temp)}°</b>
      </div>`).join("");

    // 后三天预报（days[0]=今天）：分行式——图标+降水概率 / 低高温 / 体感
    const wk = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
    const ds = (w.days || []).slice(1, 4);
    const isWet = (c) => (c >= 51 && c <= 82) || c >= 85 || c >= 95;
    $("wxDays").innerHTML = ds.map((d) => {
      const dt = new Date(d.date + "T12:00");
      const label = dt.getDate() === new Date().getDate() + 1 ? "明天" : wk[dt.getDay()];
      // 降水概率：有数据且（雨雪类或 >0）才醒目展示，否则降水一栏灰色占位
      const pop = d.pop != null ? Math.round(d.pop) : null;
      const popHtml = pop != null && (isWet(d.code) || pop > 0)
        ? `<span class="pop on">${pop}%</span>`
        : `<span class="pop">—</span>`;
      // 体感：区间（数据缺失时显示 —）
      const appHtml = d.app_min != null && d.app_max != null
        ? `体感 ${Math.round(d.app_min)}°~${Math.round(d.app_max)}°`
        : `体感 —`;
      return `
      <div class="wx-d2">
        <span class="d">${label}</span>
        <div class="icowrap">${wxIcon(d.code)}${popHtml}</div>
        <span class="lo">低 ${Math.round(d.t_min)}°</span>
        <span class="hi">高 ${Math.round(d.t_max)}°</span>
        <span class="app">${appHtml}</span>
      </div>`;
    }).join("");

  const hm = (s) => (s || "").slice(11, 16);
  $("wxFoot").innerHTML = `
    <span>最高 ${Math.round(w.t_max)}° 最低 ${Math.round(w.t_min)}°</span>
    <span>湿度 ${Math.round(w.humidity)}%</span>
    <span>紫外线 ${w.uv >= 6 ? "强" : w.uv >= 3 ? "中等" : "弱"}</span>
    <span>日落 ${hm(w.sunset) || "17:41"}</span>`;
  // 胶囊已精简为时间+通知：天气仅保留在面板视图里
  } catch (e) { console.warn("weather", e); }
}

/* ============================================================
   电量
   ============================================================ */
async function loadBattery() {
  try {
    const b = await invoke("get_battery");
    $("btNum").textContent = b.percent;
    $("btFill").style.width = b.percent + "%";
    $("btSub").textContent = b.charging
      ? "充电中" + (b.lifetime_min ? ` · 约 ${b.lifetime_min} 分钟充满` : "")
      : b.ac ? "外接电源" : `剩余约 ${Math.floor(b.lifetime_min / 60)} 时 ${b.lifetime_min % 60} 分`;
    document.querySelector(".bt-top").classList.toggle("charging", b.charging || b.ac);
  } catch (e) { console.warn("battery", e); }
}

/* ============================================================
   蓝牙设备（真实连接列表 · 经典蓝牙 + BLE · GATT 电量）
   ============================================================ */
/* 墨岩线稿图标族：耳机 / 鼠标 / 键盘 / 通用蓝牙 */
const BT_ICONS = {
  headset: '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 13a8 8 0 0 1 16 0"/><rect x="3" y="13" width="5" height="8" rx="2.2"/><rect x="16" y="13" width="5" height="8" rx="2.2"/></svg>',
  mouse: '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="7" y="3" width="10" height="18" rx="5"/><path d="M12 7v3.5"/></svg>',
  keyboard: '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="7" width="18" height="10" rx="2"/><path d="M7 11h.01M11 11h.01M15 11h.01M7 14h10"/></svg>',
  other: '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M7 7l10 10-5 4V3l5 4L7 17"/></svg>',
};
/* 胶囊通知态蓝牙设备图标（白描，底色由分类类控制：耳机蓝/鼠标绿/键盘紫） */
const BT_NT_HEADSET = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M4.2 13.4a7.8 7.8 0 0 1 15.6 0"/><rect x="2.8" y="12.8" width="4.6" height="7.6" rx="2.3"/><rect x="16.6" y="12.8" width="4.6" height="7.6" rx="2.3"/></svg>';
const BT_NT_MOUSE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="6.6" y="3" width="10.8" height="18" rx="5.4"/><path d="M12 6.8v3.6"/></svg>';
const BT_NT_KEYBOARD = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="2.6" y="6.4" width="18.8" height="11.2" rx="2.6"/><path d="M6.2 10.2h.01M9.8 10.2h.01M13.4 10.2h.01M17 10.2h.01M8 14.2h8"/></svg>';
function devKind(name) {
  const n = name.toLowerCase();
  if (/airpods|enco|buds|ear|headset|headphone|wh\d|wf\d|freebud|索尼|linkbuds/i.test(n)) return "headset";
  if (/mouse|鼠标|mx\s|master|kinbas|g102|g304|g502|gpw|m2\d\d\b|viper| viper/i.test(n)) return "mouse";
  if (/keyboard|键盘|keychron|k380|k480|keys/i.test(n)) return "keyboard";
  return "other";
}
let knownBt = null; // 上一轮蓝牙设备名列表（连接/断开提醒差分）
/* 低电量提醒（老曹 2026-12-23）：已连接 && 有效电量 && 未充电 && ≤20% → 每台设备提醒一次；
   充上电 / 电量回升 / 断开即复位（下次再掉到 20% 以下会重新提醒） */
const BT_LOW = 20;
const btLowSeen = new Set(); // 本轮已提醒过的设备名
const btTime = () => new Date().toTimeString().slice(0, 5);
/* 电量环周长（r=13.3，stroke 3.4） */
const BT_RING_LEN = 2 * Math.PI * 13.3;
function ageText(secs) {
  if (secs == null) return "";
  if (secs < 60) return "刚刚读数";
  return `${Math.floor(secs / 60)} 分钟前读数`;
}
/* 设备卡渲染（事件驱动：bt://devices push 与首拉共用）。
   已连接置顶高亮，已配对未连接灰态沉底；点击整卡跳系统蓝牙设置。 */
function renderBt(devs) {
  const host = $("btDevs");
  const badge = $("btBadge");
  if (!devs || !devs.length) {
    host.innerHTML = `<div class="cl-empty">暂无蓝牙设备 · 连接后在选择里出现</div>`;
    badge.textContent = "0 台";
    badge.className = "bt-devs-badge none";
    return;
  }
  // 连接/断开提醒（差分；首次只建基线不提醒；用户可关）
  const names = devs.filter((d) => d.connected).map((d) => d.name);
  if (knownBt !== null && setOn("btRemind")) {
    for (const n of names) {
      if (!knownBt.includes(n)) ntAdd({ app: "蓝牙", title: "设备已连接", body: n, time: btTime(), pid: 0 });
    }
    for (const n of knownBt) {
      if (!names.includes(n)) ntAdd({ app: "蓝牙", title: "设备已断开", body: n, time: btTime(), pid: 0 });
    }
  }
  knownBt = names;
  // 低电量提醒（阈值同设备卡电量环：≤20% 标红；stale 时 Rust 已把 battery 置 None，不会误报）
  if (setOn("btLowBat")) {
    const lowNow = new Set();
    for (const d of devs) {
      if (!d.connected || d.charging || d.battery == null || d.battery > BT_LOW) continue;
      lowNow.add(d.name);
      if (!btLowSeen.has(d.name)) {
        btLowSeen.add(d.name);
        ntAdd({ app: "蓝牙", title: "电量低", body: `${d.name} ${d.battery}%`, time: btTime(), pid: 0 });
      }
    }
    for (const n of [...btLowSeen]) if (!lowNow.has(n)) btLowSeen.delete(n);
  } else {
    btLowSeen.clear();
  }
  // 排序：已连接在前（按电量年龄新→旧），未连接沉底
  const sorted = [...devs].sort((a, b) =>
    (b.connected - a.connected) || ((a.batt_age_secs ?? 9e9) - (b.batt_age_secs ?? 9e9)));
  badge.textContent = names.length ? names.length + " 台已连接" : "0 台";
  badge.className = "bt-devs-badge" + (names.length ? "" : " none");
  host.innerHTML = sorted.map(() => `
    <div class="bt-card">
      <span class="bt-chip"></span>
      <div class="bn"><div class="bname"></div><div class="bmeta"><i class="dot"></i><span class="st"></span></div></div>
      <div class="bauge"><svg viewBox="0 0 34 34"><circle class="rg-bg" cx="17" cy="17" r="13.3"></circle><circle class="rg-fg" cx="17" cy="17" r="13.3"></circle></svg><div class="rg-num"></div><span class="bchg"></span></div>
    </div>`).join("");
  document.querySelectorAll("#btDevs .bt-card").forEach((card, k) => {
    const d = sorted[k];
    const kind = ["headset", "mouse", "keyboard"].includes(d.kind) ? d.kind : devKind(d.name);
    card.querySelector(".bt-chip").classList.add(kind === "other" ? "other" : kind);
    card.querySelector(".bt-chip").innerHTML = BT_ICONS[kind];
    card.querySelector(".bname").textContent = d.name;
    card.classList.toggle("off", !d.connected);
    const st = card.querySelector(".st");
    if (d.connected) {
      const bits = ["已连接"];
      if (d.source) bits.push(d.source);
      if (d.stale) bits.push("读数过期"); else if (d.batt_age_secs != null) bits.push(ageText(d.batt_age_secs));
      st.textContent = bits.join(" · ");
    } else {
      st.textContent = d.paired ? "已配对 · 未连接" : "已断开";
    }
    // 电量环：弧长 = 电量；低电红 / 充电绿 / 过期虚化；读不到 = 中间杠
    const gauge = card.querySelector(".bauge");
    const fg = gauge.querySelector(".rg-fg");
    const num = gauge.querySelector(".rg-num");
    fg.style.strokeDasharray = BT_RING_LEN;
    if (d.battery != null) {
      fg.style.strokeDashoffset = BT_RING_LEN * (1 - d.battery / 100);
      num.textContent = d.battery;
      if (d.battery <= 20) gauge.classList.add("low");
      if (d.charging) { gauge.classList.add("charge"); card.querySelector(".bchg").textContent = "⚡"; }
      if (d.stale) gauge.classList.add("stale");
    } else if (d.connected) {
      gauge.classList.add("nodata");
      num.textContent = "—";
      fg.style.strokeDashoffset = BT_RING_LEN; // 空：诚实降级，绝不填假值
    } else {
      gauge.style.visibility = "hidden";
    }
    // 点击整卡 → 系统蓝牙设置页
    card.addEventListener("click", () => invoke("open_bt_settings").catch(() => {}));
  });
}
async function loadBluetooth() {
  try {
    renderBt(await invoke("bluetooth_devices"));
  } catch (e) {
    $("btDevs").innerHTML = `<div class="cl-empty">蓝牙信息不可用</div>`;
  }
}
// Rust 状态机推送（2.5s 连接态 / 60s 系统电量 / 60s GATT）
listenRaw("bt://devices", (ev) => renderBt(ev.payload || []));

/* ============================================================
   U 盘 / 可移动磁盘：检测（3s 轮询，无变化不重建 DOM）+ 右键弹出
   ============================================================ */
const USB_ICON = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l-2.6 3h5.2z" fill="currentColor" stroke="none"/><path d="M12 6v3.4"/><rect x="7.2" y="9.4" width="9.6" height="4.4" rx="1.4"/><path d="M12 13.8v2.9"/><circle cx="12" cy="17.2" r="1.7"/></svg>';
let usbKey = "";
let usbMsgTimer = null;
function fmtBytes(b) {
  if (b == null) return "—";
  if (b >= 1024 ** 3) return (b / 1024 ** 3).toFixed(1) + " GB";
  if (b >= 1024 ** 2) return Math.round(b / 1024 ** 2) + " MB";
  return Math.round(b / 1024) + " KB";
}
function usbNote(text) {
  const el = $("usbMsg");
  if (!el) return;
  el.textContent = text || "";
  el.hidden = !text;
  if (usbMsgTimer) { clearTimeout(usbMsgTimer); usbMsgTimer = null; }
  if (text) usbMsgTimer = setTimeout(() => { el.hidden = true; }, 4500);
}
function renderUsb(list) {
  const host = $("usbDevs"), badge = $("usbBadge");
  if (!host || !badge) return;
  const key = JSON.stringify(list);
  if (key === usbKey) return;
  usbKey = key;
  badge.textContent = list.length ? list.length + " 个" : "无";
  badge.className = "bt-devs-badge" + (list.length ? "" : " none");
  if (!list.length) {
    host.innerHTML = `<div class="cl-empty">未检测到 U 盘 / 可移动磁盘 · 插入后自动出现</div>`;
    return;
  }
  host.innerHTML = list.map(() => `
    <div class="bt-card usb-card">
      <span class="bt-chip usb">${USB_ICON}</span>
      <div class="bn"><div class="bname"></div><div class="bmeta"><i class="dot"></i><span class="st"></span></div></div>
      <div class="usb-usage"><b></b><small>已用</small></div>
    </div>`).join("");
  [...host.querySelectorAll(".usb-card")].forEach((card, k) => {
    const d = list[k];
    const total = d.total || 0, free = d.free || 0;
    const used = Math.max(0, total - free);
    const pct = total ? Math.round((used / total) * 100) : 0;
    card.querySelector(".bname").textContent = `${d.label || "可移动磁盘"}（${d.letter}）`;
    card.querySelector(".st").textContent = `剩余 ${fmtBytes(free)} / ${fmtBytes(total)}${d.fs ? " · " + d.fs : ""}`;
    const ub = card.querySelector(".usb-usage b");
    ub.textContent = total ? pct + "%" : "—";
    if (pct >= 90) ub.style.color = "var(--red)";
    // 左键打开盘符
    card.addEventListener("click", () => {
      invoke("open_drive", { letter: d.letter }).catch((err) => usbNote(String(err)));
    });
    // 右键：弹出 U 盘（两段式确认，防误触）
    card.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      e.stopPropagation();
      openCtxMenu(e.clientX, e.clientY, [
        { label: `打开 ${d.letter}`, tip: "Explorer", fn: () => invoke("open_drive", { letter: d.letter }).catch((err) => usbNote(String(err))) },
        { label: "弹出 U 盘", tip: d.letter, danger: true, arm: "再次点击确认弹出", fn: async () => {
            try {
              await invoke("usb_eject", { letter: d.letter });
              usbNote(`✓ ${d.letter} 已弹出，可以安全拔出`);
            } catch (err) {
              usbNote(`✗ ${d.letter} ${String(err)}`);
            }
            setTimeout(loadUsb, 400);
            setTimeout(loadUsb, 1300);
          } },
      ], `${d.label || "可移动磁盘"} · ${d.letter}`, card);
    });
  });
}
async function loadUsb() {
  try {
    const list = await invoke("usb_drives");
    renderUsb(Array.isArray(list) ? list : []);
  } catch { renderUsb([]); }
}

/* ============================================================
   系统监控 · CPU 圆环 / 内存块 / 进程列表 / 右键结束任务
   ============================================================ */
const SYS_RING_LEN = 2 * Math.PI * 52; // r=52 圆环周长
$("sysCpuArc").style.strokeDasharray = SYS_RING_LEN;

async function loadSysStat() {
  try {
    const s = await invoke("sys_stat");
    $("sysCpu").textContent = s.cpu.toFixed(0);
    // CPU 圆环：高占用切换橙/红
    const arc = $("sysCpuArc");
    arc.style.strokeDashoffset = SYS_RING_LEN * (1 - s.cpu / 100);
    arc.classList.toggle("hot", s.cpu >= 80);
    // 内存圆环（蓝色，高占用变红）
    $("sysMemPct").textContent = s.mem_percent.toFixed(0);
    const marc = $("sysMemArc");
    marc.style.strokeDasharray = SYS_RING_LEN;
    marc.style.strokeDashoffset = SYS_RING_LEN * (1 - s.mem_percent / 100);
    marc.classList.toggle("hot", s.mem_percent >= 85);
    $("sysMemDetail").textContent = `内存 ${s.mem_used_gb} / ${s.mem_total_gb} GB`;
    // 磁盘/温度：可见时 ~2s 节流刷新（Rust 侧温度已缓存 60s，原生 WMI 不再拉外部进程）
    if (Date.now() - lastDiskTempAt > 2000) loadDiskTemp();
  } catch (e) { /* 保持上次值 */ }
}

/* 磁盘占用 / CPU 温度监控 + 阈值告警（30 分钟同项去重） */
const DT_ALERT_TTL = 30 * 60 * 1000;
let dtAlertAt = {};
let lastDiskTempAt = 0;
async function loadDiskTemp(bg = false) {
  lastDiskTempAt = Date.now();
  try {
    const d = await invoke("disk_temp_stat");
    const box = $("sysDiskTemp");
    if (!box || !d) return;
    const pctLimit = +setNum("diskAlertPct", 90);
    const tempLimit = +setNum("tempAlertC", 80);
    const rows = (d.disks || []).map((x) => {
      const hot = x.percent >= pctLimit;
      return `<div class="sdt-row"><span class="sdt-name">${x.name}</span>`
        + `<span class="sdt-bar"><i class="${hot ? "hot" : ""}" style="width:${Math.min(100, x.percent)}%"></i></span>`
        + `<span class="sdt-val">${x.percent.toFixed(0)}% · ${x.used_gb}/${x.total_gb} GB</span></div>`;
    }).join("");
    const t = d.temp_c;
    const tempHot = typeof t === "number" && t >= tempLimit;
    // 后台告警检查不重建不可见 DOM；面板打开时由进入监控视图立即补渲染
    if (!bg) box.innerHTML = rows + `<div class="sdt-temp"><span>CPU 温度</span><b class="${tempHot ? "hot" : ""}">${t == null ? "传感器不可用" : t.toFixed(1) + "°C"}</b></div>`;
    if (!setOn("diskTempAlert")) return;
    const now = Date.now();
    for (const x of (d.disks || [])) {
      if (x.percent < pctLimit) continue;
      const key = "disk:" + x.name;
      if (now - (dtAlertAt[key] || 0) < DT_ALERT_TTL) continue;
      dtAlertAt[key] = now;
      const msg = `磁盘 ${x.name} 已用 ${x.percent.toFixed(0)}%，请注意清理`;
      ntInsert({ app: "系统监控", title: msg, body: "", time: now }, false);
      chime("remind");
      if (setOn("notifyPopup")) capsuleNotify("系统监控", msg, { cls: "system" });
      invoke("dbg_ping", { tag: "disk-alert " + x.name });
    }
    if (tempHot) {
      const key = "temp";
      if (now - (dtAlertAt[key] || 0) >= DT_ALERT_TTL) {
        dtAlertAt[key] = now;
        const msg = `CPU 温度 ${t.toFixed(1)}°C，注意散热`;
        ntInsert({ app: "系统监控", title: msg, body: "", time: now }, false);
        chime("remind");
        if (setOn("notifyPopup")) capsuleNotify("系统监控", msg, { cls: "system" });
        invoke("dbg_ping", { tag: "temp-alert" });
      }
    }
  } catch { /* 保持上次值 */ }
}

/* 浏览器下载进度悬浮：胶囊右端进度环 + 监控视图速率列表 */
const DL_CIRC = 2 * Math.PI * 7.6;
let dlActiveLast = false;
async function loadDownload() {
  const on = setOn("downloadFloat");
  let items = [];
  if (on) { try { items = await invoke("download_status") || []; } catch { } }
  const active = items.length > 0;
  const capDl = $("capDl"), arc = $("capDlArc"), box = $("sysDl");
  if (capDl) {
    capDl.hidden = !active;
    if (active) {
      const est = Math.min(0.95, Math.max(0.15, items[0].downloaded_mb / 100));
      arc.classList.toggle("indet", items[0].speed_kb <= 0);
      arc.style.strokeDashoffset = (DL_CIRC * (1 - est)).toFixed(2);
    }
  }
  island.classList.toggle("dl-active", active);
  if (box) {
    box.hidden = !active;
    if (active) {
      box.innerHTML = `<div class="sys-dl-head"><span>正在下载</span><span>${items.length} 项</span></div>`
        + items.map((x) => `<div class="sys-dl-row"><span class="sdl-name"></span><span class="sdl-meta">${x.downloaded_mb.toFixed(1)} MB${x.speed_kb > 0 ? " · " + Math.round(x.speed_kb) + " KB/s" : ""}</span></div>`).join("");
      box.querySelectorAll(".sdl-name").forEach((el, k) => { el.textContent = items[k].name; });
    }
  }
  if (active !== dlActiveLast) { dlActiveLast = active; syncCapsuleLayoutIfIdle(); }
}
setInterval(loadDownload, 5000);
loadDownload();

/* 电脑与系统简要信息（监控视图左栏） */
async function loadHostInfo() {
  try {
    const h = await invoke("sys_host_info");
    $("sysHostName").textContent = h.name;
    $("sysOs").textContent = h.os;
    $("sysCpuName").textContent = h.cpu_name;
    $("sysCpuName").dataset.tip = h.cpu_name;
    $("sysCores").textContent = `${h.cores} 核`;
    $("sysUptime").textContent = h.uptime_hm;
  } catch (e) { /* 保持 — */ }
}

/* 排序：列头可点（默认内存降序；再点同列切换升降；名称字典序） */
let sysSortKey = "mem_mb";
let sysSortDir = -1;
const SYS_SORT_LABEL = { name: "名称", cpu: "CPU", mem_mb: "内存", mem_percent: "占用率" };
function sysSortHeader() {
  document.querySelectorAll(".sys-cols .sc").forEach((c) => {
    const on = c.dataset.key === sysSortKey;
    c.classList.toggle("on", on);
    c.querySelector(".sc-arr").textContent = on ? (sysSortDir === 1 ? "↑" : "↓") : "";
  });
}
document.querySelectorAll(".sys-cols .sc").forEach((c) =>
  c.addEventListener("click", () => {
    const k = c.dataset.key;
    if (sysSortKey === k) sysSortDir = -sysSortDir;
    else { sysSortKey = k; sysSortDir = k === "name" ? 1 : -1; }
    loadSysProcs();
  }));

/* 进程名 → 图标 b64 内存缓存（Rust 增量下发：有新条目才返回 full map） */
const sysIcons = new Map();
async function loadSysProcs() {
  try {
    const raw = await invoke("sys_processes", { known: sysIcons.size });
    const list = [...(raw.procs || [])].sort((a, b) => {
      if (sysSortKey === "name") return a.name.localeCompare(b.name, "zh-Hans-CN") * sysSortDir;
      return ((a[sysSortKey] || 0) - (b[sysSortKey] || 0)) * sysSortDir;
    });
    Object.entries(raw.icons || {}).forEach(([k, v]) => sysIcons.set(k, v)); // 合并增量
    const host = $("sysProcs");
    if (!list.length) {
      host.innerHTML = `<div class="cl-empty">暂无进程数据</div>`;
      return;
    }
    // 保留滚动位置：全量重建 DOM 后恢复，列表刷新不打断浏览
    const scrollKeep = host.scrollTop;
    host.innerHTML = list.map((p) => {
      const ico = sysIcons.get(p.name.toLowerCase());
      return `
      <div class="sys-row" data-pid="${p.pid}" data-name="${p.name}">
        <span class="sys-pname"><i class="sys-pico">${ico ? `<img src="${ico}" alt=""/>` : "<i class='fallback'></i>"}</i><span class="text"></span></span>
        <span class="sys-pcpu">${p.cpu > 0 ? p.cpu.toFixed(1) + "%" : "·"}</span>
        <span class="sys-pmem">${p.mem_mb.toFixed(0)} M</span>
        <span class="sys-pmemp">${p.mem_percent.toFixed(1)}%</span>
      </div>`;
    }).join("");
    document.querySelectorAll(".sys-row .sys-pname .text").forEach((el, k) => (el.textContent = list[k].name));
    host.scrollTop = scrollKeep;
    // 行数提示 + 当前排序方向；列头箭头同步
    const tip = document.querySelector(".sys-proc-title span");
    if (tip) tip.textContent = `全部进程 ${list.length} 个 · 按${SYS_SORT_LABEL[sysSortKey]}${sysSortDir === 1 ? " ↑" : " ↓"}`;
    sysSortHeader();
  } catch (e) { console.warn("procs", e); }
}

/* ============================================================
   通用右键菜单（墨岩风）：全站统一替代 WebView2 系统默认菜单。
   openCtxMenu(x, y, items, title)：items 为 {label, ico?, tip?, danger?,
   arm?, fn?}，字符串 "-" 为分隔线；两段式确认用 arm（首次点击武装变红，
   2.5s 内再点执行；超时自动解除）。
   ============================================================ */
let ctxMenuEl = null;
function closeCtxMenu() {
  if (!ctxMenuEl) return;
  ctxMenuEl.remove();
  ctxMenuEl = null;
  document.removeEventListener("mousedown", ctxOutsideClose, true);
  document.removeEventListener("keydown", ctxEscClose, true);
}
function ctxOutsideClose(e) { if (ctxMenuEl && !ctxMenuEl.contains(e.target)) closeCtxMenu(); }
function ctxEscClose(e) { if (e.key === "Escape") closeCtxMenu(); }
function openCtxMenu(x, y, items, title, anchorEl) {
  closeCtxMenu();
  const m = document.createElement("div");
  m.className = "ctx-menu";
  if (title) {
    const t = document.createElement("div");
    t.className = "ctx-title";
    t.textContent = title;
    m.appendChild(t);
  }
  for (const it of items) {
    if (it === "-") { const s = document.createElement("div"); s.className = "ctx-sep"; m.appendChild(s); continue; }
    const b = document.createElement("button");
    b.className = "ctx-item" + (it.danger ? " danger" : "");
    if (it.ico) { const i = document.createElement("span"); i.className = "ctx-ico"; i.innerHTML = it.ico; b.appendChild(i); }
    const lab = document.createElement("span");
    lab.className = "ctx-label";
    lab.textContent = it.label;
    b.appendChild(lab);
    if (it.tip) { const tp = document.createElement("span"); tp.className = "ctx-tip"; tp.textContent = it.tip; b.appendChild(tp); }
    b.addEventListener("click", () => {
      if (it.arm && !b.classList.contains("armed")) {
        b.classList.add("armed");
        lab.textContent = it.arm;
        setTimeout(() => { if (ctxMenuEl) { b.classList.remove("armed"); lab.textContent = it.label; } }, 2500);
        return;
      }
      closeCtxMenu();
      it.fn && it.fn();
    });
    m.appendChild(b);
  }
  document.body.appendChild(m);
  // 定位：可见域 = 展开面板盒（窗口 rgn 只裁这个盒，越界部分系统视为不存在
  // ——菜单向下弹出伸出面板底时被裁掉，“提醒时机只能看到第一项”的根因）。
  // 策略：传 anchorEl 且下方放不下 → 向上弹出；最终整体钳制在可见域内。
  const box = expanded ? panel.getBoundingClientRect()
    : (island.classList.contains("nav") ? $("navBar").getBoundingClientRect() : null);
  if (anchorEl && box) {
    const ar = anchorEl.getBoundingClientRect();
    if (y + m.offsetHeight > box.bottom - 2) {
      y = ar.top - m.offsetHeight - 6; // 向上弹：菜单底贴控件顶
    }
  }
  if (box) {
    // 面板/横线态：整体钳入可见域（左右上下均不越界）
    x = Math.max(box.left + 2, Math.min(x, box.right - m.offsetWidth - 2));
    if (y + m.offsetHeight > box.bottom - 2) y = box.bottom - m.offsetHeight - 2;
    if (y < box.top + 2) y = box.top + 2;
  } else {
    // 胶囊态：旧视口钳制（菜单热区另探；右键菜单不常用时保持原样）
    x = Math.max(4, Math.min(x, window.innerWidth - m.offsetWidth - 4));
    y = Math.max(4, Math.min(y, window.innerHeight - m.offsetHeight - 4));
  }
  m.style.left = x + "px";
  m.style.top = y + "px";
  ctxMenuEl = m;
  document.addEventListener("mousedown", ctxOutsideClose, true);
  document.addEventListener("keydown", ctxEscClose, true);
}
window.addEventListener("blur", closeCtxMenu);

/* 监控行右键：打开文件位置 / 结束任务（两段式确认） */
$("sysProcs").addEventListener("contextmenu", (e) => {
  const row = e.target.closest(".sys-row");
  if (!row) return;
  e.preventDefault();
  const pid = +row.dataset.pid;
  const name = row.dataset.name || "";
  const fail = (err) => openCtxMenu(e.clientX, e.clientY, [{ label: String(err), fn: () => {} }], name);
  openCtxMenu(e.clientX, e.clientY, [
    { label: "打开文件位置", tip: "Explorer", fn: async () => {
        try { await invoke("open_file_location", { pid }); } catch (err) { fail(err); }
      } },
    { label: "结束任务", danger: true, arm: "再次点击确认结束", tip: "Kill", fn: async () => {
        try { await invoke("kill_process", { pid }); await loadSysProcs(); } catch (err) { fail(err); }
      } },
  ], `${name} · PID ${pid}`);
});

/* 输入框右键：编辑菜单（系统菜单被全局拦截后，编辑操作由本菜单提供） */
function ctxInsertAtCursor(el, text) {
  if (!text) return;
  const s = el.selectionStart ?? el.value.length, ep = el.selectionEnd ?? s;
  el.value = el.value.slice(0, s) + text + el.value.slice(ep);
  const pos = s + text.length;
  el.setSelectionRange(pos, pos);
  el.dispatchEvent(new Event("input", { bubbles: true }));
}
/* 全站拦截系统默认右键菜单（统一墨岩风）：无自定义动作的区域右键无菜单 */
document.addEventListener("contextmenu", (e) => {
  const t = e.target;
  const isEdit = t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable);
  if (isEdit) {
    e.preventDefault();
    openCtxMenu(e.clientX, e.clientY, [
      { label: "撤销", tip: "Ctrl+Z", fn: () => document.execCommand("undo") },
      "-",
      { label: "剪切", fn: () => document.execCommand("cut") },
      { label: "复制", fn: () => document.execCommand("copy") },
      { label: "粘贴", fn: async () => {
          try {
            const txt = await navigator.clipboard.readText();
            ctxInsertAtCursor(t, txt);
          } catch { document.execCommand("paste"); }
        } },
      { label: "全选", fn: () => { t.focus(); t.select && t.select(); } },
    ]);
    return;
  }
  e.preventDefault(); // 兑底：其他区域一律不弹系统菜单
});

/* 监控视图是否正在显示：面板收起 / 停在其它视图时不轮询监控数据。
   旧版常驻轮询（1s CPU+内存、3.5s 全量进程表重建 ~200 行 + base64 图标、1s 磁盘温度）
   在面板不可见时仍持续 IPC/DOM 重建，是渲染进程内存与 GC 的主要来源。
   磁盘/温度告警走 15s 轻量后台检查，不依赖面板展开。 */
function sysViewActive() {
  return expanded && !!VIEWS[viewIdx] && VIEWS[viewIdx].key === "sys";
}
function sysLoopInit() {
  // 启动即做首轮磁盘/温度告警检查并预热温度缓存（后台模式，不重建不可见 DOM）
  loadDiskTemp(true);
  setInterval(() => { if (sysViewActive()) loadSysStat(); }, 1000);
  setInterval(() => { if (sysViewActive()) loadSysProcs(); }, 3500);
  setInterval(() => { if (sysViewActive()) loadHostInfo(); }, 30000);
  setInterval(() => {
    if (sysViewActive()) { if (Date.now() - lastDiskTempAt > 2000) loadDiskTemp(); }
    else if (setOn("diskTempAlert")) loadDiskTemp(true);
  }, 15000);
}

/* ============================================================
   音频（SMTC）· SVG 精确居中按钮
   ============================================================ */
let audioOn = false;
let lastAudio = { active: false, duration_ms: 0 }; // 进度条快进需要 duration
let audioFail = 0; // SMTC 连续失败次数：达到 5 次后轮询降频到 8 秒（云桌面媒体服务挂起时避免日志噪声）
let audioAnchor = null; // 进度插值锚点：{ pos, dur, playing, t }（两次轮询间 JS 自行推进）
const fmt = (ms) => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}`;
const AU_PREV = '<svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><path d="M6 5h2.6v14H6zM19.5 5.2v13.6L9.5 12z"/></svg>';
const AU_NEXT = '<svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><path d="M15.4 5H18v14h-2.6zM4.5 5.2v13.6L14.5 12z"/></svg>';
const AU_PLAY = '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M8.2 5.2v13.6L19.2 12z"/></svg>';
const AU_PAUSE = '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M7 5h3.2v14H7zM13.8 5H17v14h-3.2z"/></svg>';
/* 音量三键（iOS 控制中心同款喇叭：实心主体 + 线描声波/斜杠） */
const AU_VOLDOWN = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5.2v13.6L7.2 15.8H4.4a1 1 0 0 1-1-1V9.2a1 1 0 0 1 1-1h2.8L11 5.2z" fill="currentColor" stroke="none"/><path d="M14.6 9.6a3.6 3.6 0 0 1 0 4.8"/></svg>';
const AU_VOLUP = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5.2v13.6L7.2 15.8H4.4a1 1 0 0 1-1-1V9.2a1 1 0 0 1 1-1h2.8L11 5.2z" fill="currentColor" stroke="none"/><path d="M14.6 9.6a3.6 3.6 0 0 1 0 4.8"/><path d="M17 7.4a7 7 0 0 1 0 9.2"/></svg>';
const AU_MUTE = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5.2v13.6L7.2 15.8H4.4a1 1 0 0 1-1-1V9.2a1 1 0 0 1 1-1h2.8L11 5.2z" fill="currentColor" stroke="none"/><path d="M15.2 9.7l5 4.6M20.2 9.7l-5 4.6"/></svg>';

/* 封面：优先真封面图（SMTC 缩略图，按曲目指纹缓存），无封面时显示曲名首字 */
const AU_COVER_IDLE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M9 17.5V6.2l9-1.8v11.1"/><circle cx="6.8" cy="17.5" r="2.4"/><circle cx="15.8" cy="15.5" r="2.4"/></svg>';
let audioCoverKey = "", audioCoverData = "";
// 播放程序图标缓存：Rust 侧仅在程序变化时下发 app_icon（knownApp），这里保存当前图标供界面复用
let audioAppKey = "", audioAppIcon = "";
let audioPosNow = 0;
/* 专辑封面主色提取：24×24 离屏量化取权重最高的主色桶，
   提饱和压亮度后写进 --glow-rgb / --glow-rgb2，作为展开面板顶部氛围光 */
let coverGlowKey = "";
function coverGlowUpdate(dataUri) {
  if (!setOn("coverGlow") || !dataUri || dataUri === coverGlowKey) return;
  coverGlowKey = dataUri;
  const img = new Image();
  img.onload = () => {
    if (coverGlowKey !== dataUri || !setOn("coverGlow")) return;
    try {
      const c = document.createElement("canvas");
      c.width = 24; c.height = 24;
      const ctx = c.getContext("2d", { willReadFrequently: true });
      ctx.drawImage(img, 0, 0, 24, 24);
      const d = ctx.getImageData(0, 0, 24, 24).data;
      const buckets = new Map();
      for (let i = 0; i < d.length; i += 4) {
        if (d[i + 3] < 180) continue;
        const r = d[i], g = d[i + 1], b = d[i + 2];
        const [, s, l] = rgbToHsl([r, g, b]);
        if (l < 0.08 || l > 0.94) continue;
        const k = `${r >> 4},${g >> 4},${b >> 4}`;
        const w = 1 + s * 3;
        const cur = buckets.get(k) || { r: 0, g: 0, b: 0, w: 0 };
        cur.r += r * w; cur.g += g * w; cur.b += b * w; cur.w += w;
        buckets.set(k, cur);
      }
      let best = null;
      for (const v of buckets.values()) if (!best || v.w > best.w) best = v;
      if (!best) return;
      const [h, s] = rgbToHsl([best.r / best.w, best.g / best.w, best.b / best.w]);
      const glow = hslToRgb(h, Math.min(0.85, Math.max(0.35, s)), 0.42);
      const glow2 = hslToRgb((h + 28) % 360, Math.min(0.80, Math.max(0.30, s)), 0.34);
      panel.style.setProperty("--glow-rgb", glow.map(Math.round).join(", "));
      panel.style.setProperty("--glow-rgb2", glow2.map(Math.round).join(", "));
      island.classList.add("cover-glow");
    } catch { /* data URI 异常时保持原氛围 */ }
  };
  img.src = dataUri;
}
function coverGlowClear() {
  coverGlowKey = "";
  island.classList.remove("cover-glow");
}
function setAudioCover(title) {
  const el = $("auCover");
  if (!title) {
    audioCoverKey = ""; audioCoverData = "";
    coverGlowClear();
    if (!el.classList.contains("live") && el.firstElementChild?.tagName === "svg") return;
    el.innerHTML = AU_COVER_IDLE;
    el.classList.remove("live");
    el.dataset.cover = "";
    return;
  }
  if (audioCoverData) {
    if (el.dataset.cover === audioCoverData) return;
    el.dataset.cover = audioCoverData;
    el.classList.add("live");
    el.innerHTML = `<img src="${audioCoverData}" alt=""/>`;
    coverGlowUpdate(audioCoverData);
    return;
  }
  coverGlowClear();
  el.dataset.cover = "";
  const ch = title.slice(0, 1);
  if (el.classList.contains("live") && el.textContent === ch) return;
  el.classList.add("live");
  // 首字包一层 .au-initial：hover 时只缩放内层首字，封面盒体不外扩
  const s = document.createElement("span");
  s.className = "au-initial";
  s.textContent = ch;
  el.replaceChildren(s);
}

/* 胶囊封面缩略图（与音浪并排）：真封面优先，无封面时回退曲名首字 */
let capCoverKey = "";
function setCapCover(title) {
  const el = $("capCover");
  if (!el) return;
  const key = (audioCoverData || "") + "|" + (title || "");
  if (key === capCoverKey) return;
  capCoverKey = key;
  if (audioCoverData) {
    el.innerHTML = `<img src="${audioCoverData}" alt=""/>`;
  } else if (title) {
    el.textContent = title.slice(0, 1);
  } else {
    el.textContent = "";
  }
}

/* 播放程序图标（点击跳回程序）；无图标时退化为可点击占位 */
function setAudioApp(a) {
  const btn = $("auApp"), img = $("auAppIc");
  if (!btn || !img) return;
  if (!a || !a.active || !a.app) {
    btn.hidden = true;
    btn.dataset.tip = "打开播放程序";
    return;
  }
  btn.hidden = false;
  btn.dataset.tip = `打开 ${a.app}`;
  if (a.app_icon) {
    btn.classList.remove("no-ic");
    img.hidden = false;
    if (img.getAttribute("src") !== a.app_icon) img.src = a.app_icon;
  } else {
    btn.classList.add("no-ic");
    img.hidden = true;
  }
}

/* ---------- 歌词：LRC 解析（兼容增强逐字标签）+ 整行滚动 + 逐字变色 ---------- */
let lyricLines = [], lyricEls = [], lyricChars = [], lyricKey = "", lyricReq = 0, lyricIdx = -2, lyricLit = -1;
const LY_LINE_H = 30; // 与 CSS .au-ly-line 行高一致：滚动位移按整行计算
function parseLrc(text) {
  const out = [];
  const wtag = /<(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?>/g;
  for (const ln of String(text || "").split(/\r?\n/)) {
    const re = /\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]/g;
    const tags = [];
    let m;
    while ((m = re.exec(ln))) tags.push(m);
    if (!tags.length) continue;
    const content = ln.replace(/\[[^\]]*\]/g, "").trim();
    if (!content) continue;
    // 增强 LRC（<mm:ss.xx> 逐字/逐词时间）：QQ 等平台部分歌词带，有则精确对齐
    const segs = [];
    let wm, last = 0, lastT = null;
    while ((wm = wtag.exec(content))) {
      if (lastT !== null) {
        const txt = content.slice(last, wm.index);
        if (txt) segs.push({ t: lastT, text: txt });
      }
      const frac = wm[3] ? parseInt(wm[3].padEnd(3, "0").slice(0, 3), 10) : 0;
      lastT = parseInt(wm[1], 10) * 60000 + parseInt(wm[2], 10) * 1000 + frac;
      last = wtag.lastIndex;
    }
    const plain = content.replace(wtag, "").trim();
    if (!plain) continue;
    for (const t of tags) {
      const frac = t[3] ? parseInt(t[3].padEnd(3, "0").slice(0, 3), 10) : 0;
      out.push({ ms: parseInt(t[1], 10) * 60000 + parseInt(t[2], 10) * 1000 + frac, text: plain, segs: segs.length ? segs.slice() : null });
    }
  }
  out.sort((a, b) => a.ms - b.ms);
  // 每行拆成单字 + 单字起始时间（有逐字标签用标签，否则在行时长内均分）
  for (let i = 0; i < out.length; i++) {
    const ln = out[i];
    const chars = [...ln.text];
    const next = out[i + 1] ? out[i + 1].ms : ln.ms + 5000;
    const dur = Math.max(600, Math.min(8000, next - ln.ms));
    let ts = [];
    if (ln.segs && ln.segs.length) {
      for (const sg of ln.segs) for (const ch of [...sg.text]) ts.push(sg.t);
      while (ts.length < chars.length) ts.push(ln.ms + dur);
      if (ts.length > chars.length) ts.length = chars.length;
    }
    if (!ts.length) {
      for (let k = 0; k < chars.length; k++) ts.push(ln.ms + dur * (k / Math.max(1, chars.length)));
    }
    ln.chars = chars; ln.times = ts; ln.end = ln.ms + dur;
  }
  return out;
}
function resetLyric() {
  lyricLines = []; lyricEls = []; lyricChars = []; lyricKey = ""; lyricIdx = -2; lyricLit = -1; lyricReq++;
  const box = $("auLyric");
  if (box) box.hidden = true;
  const list = $("auLyList");
  if (list) { list.innerHTML = ""; list.style.transform = "translateY(0px)"; }
}
function buildLyricDom() {
  const list = $("auLyList");
  if (!list) return;
  list.innerHTML = "";
  lyricEls = []; lyricChars = [];
  const frag = document.createDocumentFragment();
  lyricLines.forEach((ln) => {
    const row = document.createElement("div");
    row.className = "au-ly-line";
    // 长句自适应字号，避免居中裁切掉两侧字
    if (ln.chars.length > 24) row.style.fontSize = Math.max(9.5, 12 - (ln.chars.length - 24) * 0.14).toFixed(1) + "px";
    const spans = [];
    ln.chars.forEach((ch) => {
      const sp = document.createElement("span");
      sp.className = "ch";
      sp.textContent = ch;
      row.appendChild(sp);
      spans.push(sp);
    });
    frag.appendChild(row);
    lyricEls.push(row);
    lyricChars.push(spans);
  });
  list.appendChild(frag);
  lyricIdx = -2; lyricLit = -1;
}
function updateLyric(pos) {
  if (!lyricLines.length || !lyricEls.length) return;
  let idx = -1;
  for (let i = 0; i < lyricLines.length; i++) {
    if (lyricLines[i].ms <= pos + 120) idx = i; else break;
  }
  if (idx !== lyricIdx) {
    lyricIdx = idx; lyricLit = -1;
    lyricEls.forEach((row, i) => {
      row.classList.toggle("cur", i === idx);
      row.classList.toggle("past", i < idx);
    });
    const list = $("auLyList");
    if (list) list.style.transform = `translateY(${-idx * LY_LINE_H}px)`;
  }
  if (idx < 0) return;
  const ln = lyricLines[idx], spans = lyricChars[idx];
  if (!ln || !spans) return;
  let lit = 0;
  while (lit < ln.times.length && ln.times[lit] <= pos + 30) lit++;
  if (lit !== lyricLit) {
    for (let i = 0; i < spans.length; i++) spans[i].classList.toggle("on", i < lit);
    lyricLit = lit;
  }
}
/* 平滑时钟：播放中且音频视图可见时按 rAF 推进逐字高亮（250ms 轮询只校准锚点） */
let lyricRaf = 0;
function lyricPosNow() {
  if (!audioAnchor || !audioAnchor.dur) return audioPosNow;
  return audioAnchor.playing ? Math.min(audioAnchor.dur, audioAnchor.pos + (Date.now() - audioAnchor.t)) : audioAnchor.pos;
}
function lyricKick() {
  if (lyricRaf) return;
  const run = () => {
    lyricRaf = 0;
    if (!audioOn || !audioAnchor || !audioAnchor.playing) return;
    if (!island.classList.contains("expanded") || !$("v-audio").classList.contains("active")) return;
    if (lyricLines.length) updateLyric(lyricPosNow());
    lyricRaf = requestAnimationFrame(run);
  };
  lyricRaf = requestAnimationFrame(run);
}
function ensureLyric(a) {
  const key = `${a.title || ""}|${a.artist || ""}|${a.duration_ms || 0}`;
  if (key === lyricKey) return;
  lyricKey = key;
  const my = ++lyricReq;
  lyricLines = []; lyricEls = []; lyricChars = []; lyricIdx = -2; lyricLit = -1;
  $("auLyric").hidden = true;
  invoke("audio_lyric", { title: a.title || "", artist: a.artist || "", durationMs: a.duration_ms || 0 })
    .then((text) => {
      if (my !== lyricReq) return;
      const lines = parseLrc(text);
      if (!lines.length) return;
      lyricLines = lines;
      buildLyricDom();
      $("auLyric").hidden = false;
      updateLyric(audioPosNow);
      if (audioAnchor?.playing) lyricKick();
    })
    .catch(() => {});
}

/* ---------- 声浪（音频视图）：真实频谱来自 Rust WASAPI 回环（audio://spec，~22Hz），
   采集不可用（无输出设备/初始化失败，1.5s 无包）时回退本地伪谱，保证播放时始终有声浪 ---------- */
const SPEC_BANDS = 16;
const specTarget = new Float32Array(SPEC_BANDS);
const specCur = new Float32Array(SPEC_BANDS);
const specPeak = new Float32Array(SPEC_BANDS);
let specLiveAt = 0, specHasLive = false;
let specActive = false, specPlaying = false;
let specRaf = 0, specSize = "";

// 声浪渐变：中轴低频电光紫 → 中频天青蓝 → 两端高频薄荷青（对称，避开土黄单色）
const SPEC_STOPS = [
  [0, [139, 92, 246]],
  [0.5, [56, 189, 248]],
  [1, [45, 212, 191]],
];
function specColor(u, a) {
  const t = Math.max(0, Math.min(1, u));
  let i = 0;
  while (i < SPEC_STOPS.length - 2 && t > SPEC_STOPS[i + 1][0]) i++;
  const s0 = SPEC_STOPS[i], s1 = SPEC_STOPS[i + 1];
  const f = (t - s0[0]) / (s1[0] - s0[0] || 1);
  const r = Math.round(s0[1][0] + (s1[1][0] - s0[1][0]) * f);
  const g = Math.round(s0[1][1] + (s1[1][1] - s0[1][1]) * f);
  const b = Math.round(s0[1][2] + (s1[1][2] - s0[1][2]) * f);
  return `rgba(${r},${g},${b},${a})`;
}
function specBarPath(ctx, x, y, w, h, r) {
  const rr = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

listenRaw("audio://spec", (ev) => {
  const b = ev && ev.payload && ev.payload.b;
  if (!Array.isArray(b) || !b.length) return;
  // Rust 侧静音时停发频带（有声→静音下降沿补发一帧全 0），不再持续 emit 全 0；
  // 无实时非零能量 1.5s 后仍由下方逻辑回退伪谱。
  if (b.some((v) => +v > 0.006)) specLiveAt = performance.now();
  specHasLive = true;
  for (let k = 0; k < SPEC_BANDS; k++) {
    const v = +b[k] || 0;
    specTarget[k] = v > 0 ? Math.min(1, v) : 0;
  }
});

function audioSpecState(active, playing) {
  specActive = !!active;
  specPlaying = !!playing;
  const box = $("auSpec");
  if (box) box.classList.toggle("idle", !(specActive && specPlaying));
  if (specActive) specKick();
  else for (let k = 0; k < SPEC_BANDS; k++) specTarget[k] = 0;
}
/* 胶囊六柱：iOS 灵动岛式大动态幅度（v216 → v220 重做「跳动感」）
   v220（2026-12-25 老曹反馈「只是抖动没有跳动感、6 根柱粗细不一致」）：
   - 粗细：柱宽/间距改由 fitCapWave() 按「整数物理像素」下发（旧 width:2.2px 在
     175% 缩放下 = 3.85 物理 px，6 根柱各自舍入成 3/4 物理 px → 粗细不一）
   - 跳动：旧版直接拿 6 个频带值 × 形状权重，相邻频带高度相关 → 六柱同起同落
     = 整块抖动。v220.1 定为「频谱主导 + 轻微错相」：
       1) 每根柱的高度主要吃自己的实时频带（权重 0.35+0.65×band）；
       2) 低中频均值做 lift：安静回落、节拍/大音量抬满 2..13px；
       3) 合成脉冲只做 0.65~1.0 的节奏抑制（每柱独立主频+相位，错 ~1/3 周期，
          防止六柱完全同步）；
       4) 快升慢落（0.86 / 0.34）→ 弹起→落下的起落感 */
const CAP_WAVE_BANDS = [0, 2, 3, 4, 5, 6];
const CAP_WAVE_SHAPE = [0.68, 0.94, 1.08, 1.02, 0.88, 0.66];
const CAP_WAVE_PHASE = [0.0, 2.15, 4.25, 1.15, 3.35, 5.2];
const CAP_WAVE_RATE = [8.6, 9.7, 8.1, 10.4, 9.1, 8.9];
const capWaveCur = new Float32Array(6);
let capWavePeak = 0.35;
/* 柱宽/间距按设备像素对齐：round(目标 CSS px × dpr) / dpr 让每根柱的物理宽度
   都是同一个整数（1.75 dpr 下 2.4→4 物理 px、间距 1.6→3 物理 px） */
function fitCapWave() {
  const dpr = window.devicePixelRatio || 1;
  const w = Math.max(1, Math.round(2.4 * dpr)) / dpr;
  const g = Math.max(1, Math.round(1.6 * dpr)) / dpr;
  const root = document.documentElement.style;
  root.setProperty("--cap-wave-w", w + "px");
  root.setProperty("--cap-wave-gap", g + "px");
}
fitCapWave();
// 胶囊 6 柱节点缓存：旧版每帧 querySelectorAll（60fps 分配 NodeList），改为首次查询后复用
let capWaveEls = null;
function capWaveNodes() {
  if (!capWaveEls || capWaveEls.length !== 6) capWaveEls = Array.from(document.querySelectorAll("#capAudio .wave i"));
  return capWaveEls;
}
function renderCapWave(now) {
  const els = capWaveNodes();
  const playing = specActive && specPlaying;
  if (!playing) {
    for (let i = 0; i < els.length; i++) els[i].style.height = "";
    capWaveCur.fill(0);
    return;
  }
  // AGC：滚动态峰值快升慢降，把当前曲目的典型峰值归一到 ~0.92（小音量曲目也能跑满）
  let rawMax = 0;
  for (let i = 0; i < CAP_WAVE_BANDS.length; i++) {
    const v = specTarget[CAP_WAVE_BANDS[i]] || 0;
    if (v > rawMax) rawMax = v;
  }
  capWavePeak = rawMax > capWavePeak
    ? capWavePeak + (rawMax - capWavePeak) * 0.18
    : capWavePeak * 0.985;
  const gain = Math.min(2.6, Math.max(0.85, 0.92 / Math.max(0.18, capWavePeak)));
  // 整体能量（6 频带均值）→ 整组跳动幅度 lift（安静 0.42 → 有拍子/大音量 1.0）
  let e = 0;
  for (let i = 0; i < CAP_WAVE_BANDS.length; i++) e += Math.min(1, (specTarget[CAP_WAVE_BANDS[i]] || 0) * gain);
  const lift = 0.42 + 0.58 * Math.min(1, (e / CAP_WAVE_BANDS.length) * 1.35);
  const t = (now == null ? performance.now() : now) / 1000;
  for (let i = 0; i < els.length; i++) {
    const band = Math.min(1, (specTarget[CAP_WAVE_BANDS[i]] || 0) * gain);
    // 频谱主导（v220.1）：每根柱主要吃自己的频带（0.35~1.0 权重）；
    // 合成脉冲只做 0.65~1.0 的轻微节奏抑制（保留逐柱相位错开，避免六柱完全同步）
    const pulse = 0.65 + 0.35 * Math.pow(0.5 + 0.5 * Math.sin(t * CAP_WAVE_RATE[i] + CAP_WAVE_PHASE[i]), 1.5);
    const target = Math.min(1, pulse * (0.35 + 0.65 * band) * lift * CAP_WAVE_SHAPE[i]);
    const c = capWaveCur[i];
    const nv = c + (target - c) * (target > c ? 0.86 : 0.34);
    capWaveCur[i] = nv;
    els[i].style.height = (2 + Math.round(nv * 11)) + "px";
  }
}
function specKick() {
  if (specRaf) return;
  specRaf = requestAnimationFrame(specFrame);
}
function specFrame(now) {
  specRaf = 0;
  if (specActive && specPlaying) {
    const live = specHasLive && (performance.now() - specLiveAt) < 1500;
    if (!live) {
      // 伪谱兜底：多正弦叠加 + 中频拱形包络（仅真实采集缺席时启用）
      const t = now / 1000;
      for (let k = 0; k < SPEC_BANDS; k++) {
        const mid = 1 - Math.abs(((k + 0.5) / SPEC_BANDS) * 2 - 1);
        const env = 0.30 + 0.70 * mid;
        const a1 = Math.sin(t * (2.6 + (k % 5) * 0.41) + k * 1.27);
        const a2 = Math.sin(t * (5.3 + (k % 3) * 0.57) + k * 2.13);
        const a3 = Math.sin(t * 9.1 + k * 3.7);
        specTarget[k] = Math.max(0, Math.min(1, (0.5 + 0.27 * a1 + 0.16 * a2 + 0.07 * a3) * env));
      }
    }
  } else if (specTarget.some((v) => v > 0)) {
    for (let k = 0; k < SPEC_BANDS; k++) specTarget[k] = 0;
  }
  for (let k = 0; k < SPEC_BANDS; k++) {
    const t = specTarget[k], v = specCur[k];
    specCur[k] = v + (t - v) * (t > v ? 0.50 : 0.18);
    if (specCur[k] < 0.004) specCur[k] = 0;
    specPeak[k] = Math.max(specCur[k], specPeak[k] - 0.008);
  }
  renderCapWave(now);
  const cv = $("auSpecCv");
  if (cv && island.classList.contains("expanded") && $("v-audio").classList.contains("active")) drawSpec(cv);
  if ((specActive && specPlaying) || specCur.some((v) => v > 0.004)) specRaf = requestAnimationFrame(specFrame);
}
function drawSpec(cv) {
  const box = cv.parentElement;
  const w = box.clientWidth, h = box.clientHeight;
  if (w < 2 || h < 2) return;
  const dpr = window.devicePixelRatio || 1;
  const key = `${w}x${h}@${dpr}`;
  if (key !== specSize) {
    specSize = key;
    cv.width = Math.round(w * dpr);
    cv.height = Math.round(h * dpr);
  }
  const ctx = cv.getContext("2d");
  if (!ctx) return;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, w, h);
  const cy = h * 0.68, maxAmp = cy - 3;
  const N = Math.max(24, Math.min(48, Math.floor(w / 11)));
  const step = w / N, bw = Math.max(3, step * 0.62);
  for (let i = 0; i < N; i++) {
    const u = (i + 0.5) / N, edge = Math.abs(2 * u - 1);
    const b = edge * (SPEC_BANDS - 1), i0 = Math.floor(b), f = b - i0;
    const sm = f * f * (3 - 2 * f);
    const v = (specCur[i0] || 0) + ((specCur[Math.min(SPEC_BANDS - 1, i0 + 1)] || 0) - (specCur[i0] || 0)) * sm;
    const pv = (specPeak[i0] || 0) + ((specPeak[Math.min(SPEC_BANDS - 1, i0 + 1)] || 0) - (specPeak[i0] || 0)) * sm;
    const x = i * step + (step - bw) / 2;
    const bh = Math.max(2, (0.07 + 0.93 * Math.min(1, v * 1.35)) * maxAmp);
    // 主柱：底暗顶亮的对称渐变（紫→蓝→青）
    const g = ctx.createLinearGradient(0, cy, 0, cy - bh);
    g.addColorStop(0, specColor(edge, 0.36));
    g.addColorStop(0.55, specColor(edge, 0.82));
    g.addColorStop(1, specColor(edge, 1));
    ctx.fillStyle = g;
    specBarPath(ctx, x, cy - bh, bw, bh, bw / 2);
    ctx.fill();
    // 下方半透明倒影
    const rh = bh * 0.42;
    const rg = ctx.createLinearGradient(0, cy + 1, 0, cy + 1 + rh);
    rg.addColorStop(0, specColor(edge, 0.28));
    rg.addColorStop(1, specColor(edge, 0));
    ctx.fillStyle = rg;
    specBarPath(ctx, x, cy + 1, bw, rh, bw / 2);
    ctx.fill();
    // 峰值保持点：缓慢回落
    const ph = Math.max(2, (0.07 + 0.93 * Math.min(1, pv * 1.35)) * maxAmp);
    ctx.fillStyle = specColor(edge, 0.95);
    ctx.beginPath();
    ctx.arc(x + bw / 2, Math.max(3, cy - ph - 2.5), 1.6, 0, Math.PI * 2);
    ctx.fill();
  }
  ctx.strokeStyle = "rgba(255,255,255,0.08)";
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(2, cy + 0.5);
  ctx.lineTo(w - 2, cy + 0.5);
  ctx.stroke();
}

async function loadAudio() {
  const capAudioEl = $("capAudio");
  const wasOn = capAudioEl.classList.contains("on");
  try {
    const a = await invoke("smtc_state", { known: audioCoverKey, knownApp: audioAppKey || null });
    audioFail = 0;
    audioOn = a.active;
    lastAudio = { active: a.active, duration_ms: a.duration_ms || 0 };
    capAudioEl.classList.toggle("on", a.active);
    // 音浪播放态：有会话 .on（显示），播放中 .playing（四柱跳动）；暂停静置半透明
    capAudioEl.classList.toggle("playing", !!a.playing);
    audioSpecState(!!a.active, !!a.playing); // 音频视图声浪：会话/播放态驱动
    // 音浪出现/消失改变胶囊自动宽度 → 重报热区/窗口形状，避免 rgn 停在旧宽度把音浪裁掉/挤出胶囊
    if (wasOn !== !!a.active) syncCapsuleLayoutIfIdle();
    // 进度插值锚点：轮询间隔内 JS 自行推进（250ms tick），进度条丝滑前进
    audioAnchor = a.duration_ms > 0
      ? { pos: a.position_ms || 0, dur: a.duration_ms, playing: !!a.playing, t: Date.now() }
      : null;
    audioPosNow = a.position_ms || 0;
    // 封面：仅曲目指纹变化时接收新数据（Rust 侧同一 key 不回传大字符串）
    if (a.active && a.cover_key && a.cover_key !== audioCoverKey) {
      audioCoverKey = a.cover_key;
      audioCoverData = a.cover || "";
    }

    if (!a.active) {
      audioAnchor = null;
      $("auTitle").textContent = "暂无播放";
      $("auTitle").classList.add("na");
      $("auState").textContent = "未在播放";
      $("auState").classList.remove("playing");
      $("auCover").classList.remove("playing");
      $("auArtist").textContent = audioFail >= 5 ? "媒体控制在此环境不可用（云桌面）" : "打开任意播放器试试";
      $("auPos").textContent = "-:--"; $("auDur").textContent = "-:--";
      $("auFill").style.width = "0%";
      $("auToggle").innerHTML = AU_PLAY;
      setAudioCover(null);
      setCapCover("");
      setAudioApp(null);
      resetLyric();
      return;
    }
    $("auTitle").classList.remove("na");
    $("auTitle").textContent = a.title || "未知曲目";
    $("auArtist").textContent = a.artist || "—";
    $("auState").textContent = a.playing ? "正在播放" : "已暂停";
    $("auState").classList.toggle("playing", !!a.playing);
    $("auCover").classList.toggle("playing", !!a.playing);
    setAudioCover(a.title || "杶");
    setCapCover(a.title || "杶");
    // 程序/图标：仅在程序变化时接收新图标（同程序轮询不再回传 base64）
    if ((a.app || "") !== audioAppKey) { audioAppKey = a.app || ""; audioAppIcon = a.app_icon || ""; }
    else if (!audioAppIcon && a.app_icon) { audioAppIcon = a.app_icon; }
    setAudioApp(a.app ? { ...a, app_icon: audioAppIcon } : a);
    ensureLyric(a);
    updateLyric(audioPosNow);
    if (a.playing) lyricKick();
    // 进度：duration 缺失（媒体源不给）时隐藏数字仅显示动画条
    if (a.duration_ms > 0) {
      $("auPos").textContent = fmt(a.position_ms);
      $("auDur").textContent = fmt(a.duration_ms);
      $("auFill").style.width = (a.position_ms / a.duration_ms) * 100 + "%";
    } else {
      $("auPos").textContent = "--";
      $("auDur").textContent = "--";
      $("auFill").style.width = "100%";
    }
    $("auToggle").innerHTML = a.playing ? AU_PAUSE : AU_PLAY;
    $("auControl").classList.toggle("playing", !!a.playing);
  } catch (e) {
    // SMTC 不可用（如云桌面媒体服务挂起）：UI 与“暂无播放”同步，提示环境限制
    audioFail++;
    audioOn = false;
    audioAnchor = null;
    capAudioEl.classList.remove("on");
    capAudioEl.classList.remove("playing");
    audioSpecState(false, false);
    if (wasOn) syncCapsuleLayoutIfIdle(); // 音浪被移除 → 胶囊收窄，同步 rgn/热区
    $("auTitle").textContent = "暂无播放";
    $("auTitle").classList.add("na");
    $("auState").textContent = "未在播放";
    $("auState").classList.remove("playing");
    $("auCover").classList.remove("playing");
    $("auArtist").textContent = audioFail >= 5 ? "媒体控制在此环境不可用（云桌面）" : "正在连接媒体服务…";
    $("auPos").textContent = "-:--"; $("auDur").textContent = "-:--";
    $("auFill").style.width = "0%";
    $("auToggle").innerHTML = AU_PLAY;
    setAudioCover(null);
    setCapCover("");
    setAudioApp(null);
    resetLyric();
    $("auControl").classList.remove("playing");
  }
}
/* 自适应轮询：SMTC 正常 1 秒一次，挂起环境连续失败 5 次后 8 秒一次 */
function audioLoop() {
  loadAudio().finally(() => {
    setTimeout(audioLoop, audioFail >= 5 ? 8000 : 1000);
  });
}

/* 进度插值：两次 SMTC 轮询（1s）之间按 playing 状态推进（250ms 补间），
   进度条不再每秒跳一格；seek 后由下一次 loadAudio 的锚点校准 */
function audioProgressTick() {
  if (!audioAnchor || !audioAnchor.dur) return;
  const pos = audioAnchor.playing
    ? Math.min(audioAnchor.dur, audioAnchor.pos + (Date.now() - audioAnchor.t))
    : audioAnchor.pos;
  $("auPos").textContent = fmt(pos);
  $("auFill").style.width = (pos / audioAnchor.dur) * 100 + "%";
  audioPosNow = pos;
  updateLyric(pos);
}

document.querySelectorAll(".au-btn").forEach((btn) => {
  btn.addEventListener("click", async () => {
    const act = btn.dataset.act;
    try {
      // 音量三键走系统媒体键（不含在 SMTC 语义内；系统自带 OSD 反馈）
      if (act === "volup" || act === "voldown" || act === "mute") {
        await invoke("volume_key", { action: act });
        return;
      }
      await invoke("smtc_control", { action: act }); setTimeout(loadAudio, 300);
    }
    catch (e) { console.warn(e); }
  });
});

/* 进度条点击快进：定位到点击位置 */
$("auBar").addEventListener("click", async (e) => {
  if (!lastAudio.duration_ms) return;
  const r = e.currentTarget.getBoundingClientRect();
  const ratio = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
  try {
    await invoke("smtc_seek", { posMs: Math.floor(ratio * lastAudio.duration_ms) });
    setTimeout(loadAudio, 260);
  } catch (err) { console.warn("seek", err); }
});

/* 点击封面/标题/播放程序图标进入对应播放程序 */
[$("auCover"), $("auTitle"), $("auApp")].forEach((el) =>
  el.addEventListener("click", async () => {
    if (!lastAudio.active) return;
    try {
      const ok = await invoke("focus_player");
      if (ok === false) {
        const artist = $("auArtist");
        const keep = artist.textContent;
        artist.textContent = "未找到播放器窗口";
        setTimeout(() => (artist.textContent = keep), 1600);
      }
    } catch (err) { console.warn("focus_player", err); }
  }));

/* ============================================================
   剪贴板
   ============================================================ */
let clipItems = [];
const CLIP_KEEP_MS = 8 * 3600 * 1000; // 剪贴板历史保留窗口：8 小时
function clipPurge() {
  const now = Date.now();
  clipItems = clipItems.filter((i) => now - (i.t || now) < CLIP_KEEP_MS);
}
function clipAdd(text) {
  const d = new Date();
  clipItems = clipItems.filter((i) => i.text !== text);
  clipItems.unshift({ text: text.slice(0, 120), time: d.toTimeString().slice(0, 5), t: d.getTime() });
  clipPurge();
  if (clipItems.length > 50) clipItems.length = 50; // 防洪上限（窗口内最多保留 50 条）
  renderClip();
  $("clTip").textContent = "8 小时内的复制记录 · 点击条目再次复制";
}
function renderClip() {
  clipPurge();
  $("clCount").textContent = `${clipItems.length} 条`;
  if (!clipItems.length) {
    $("clList").innerHTML = `<div class="cl-empty">暂无记录 · 复制点什么试试</div>`;
    return;
  }
  $("clList").innerHTML = clipItems.map((i, k) =>
    `<div class="cl-item" data-k="${k}">
       <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M5 6h14M5 10h9M5 14h11M5 18h7"/></svg>
       <span class="txt"></span><time>${i.time}</time>
     </div>`).join("");
  document.querySelectorAll(".cl-item .txt").forEach((el, k) => (el.textContent = clipItems[k].text));
  document.querySelectorAll(".cl-item").forEach((el) => {
    el.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(clipItems[+el.dataset.k].text);
        el.classList.add("flash");
        setTimeout(() => el.classList.remove("flash"), 500);
      } catch (e) { console.warn(e); }
    });
  });
}
listenRaw("clipboard://changed", (ev) => {
  if (!setOn("clipHistory")) return; // 闸门：剪贴板历史已关（不记录）
  clipAdd(ev.payload || "");
});
// 8 小时窗口到期自动清退（不复制也走时间边界）
setInterval(() => { clipPurge(); renderClip(); }, 60 * 1000);

/* ============================================================
   通知（系统 Toast 实时捕获 + 微信未读）
   ============================================================ */
const NT_KEY = "inkrock.notifs";
const NT_TTL_MS = 7 * 24 * 3600 * 1000; // 通知记录本地保留 7 天（消息 / 蓝牙 / 其他；老曹 2026-12-25）
const NT_MAX = 200; // 7 天窗口内的条数上限（原 20 条会让 7 天保留名存实亡）
let notifItems = [];
let notifUnread = 0;
let ntSeq = 0, ntSeqSeen = 0; // 序号机制：新通知/IM 上升沿 ++；进通知视图对齐——胶囊红点=iOS 角标「看过即清」（卡片未读高亮仍点击才算）
let wxWx = false, wxQq = false, wxLastSrc = "wechat"; // 微信/QQ 已确认未读与最近来源（shell hook 通道：只有有无语义，无条数）
let shellWx = false, shellQq = false; // shell hook 原始未读（微信=消息；QQ 闪烁仅候选，须 Toast 佐证）
try { notifItems = JSON.parse(localStorage.getItem(NT_KEY)) || []; } catch { }
// 存量清洗：旧版捕获混入了输入法候选窗/悬浮窗噪声，启动时按新规则过滤
const LEGACY_NOISE = /wetype|candidate|emoji|assistant_button|悬浮窗|闪传|拖到这|legacy window/i;
notifItems = notifItems.filter((n) => !LEGACY_NOISE.test(`${n.app} ${n.title} ${n.body}`));
// TTL 清退：超 48h 的旧卡退役（无 ts 的旧堆积一次性清零，解决旧卡长期堵列表）
notifItems = notifItems.filter((n) => n.ts && Date.now() - n.ts < NT_TTL_MS);
notifUnread = notifItems.filter((n) => n.unread).length;

/* 应用/通知图标（macOS 风格 · SF Symbols 式圆润线条 + 圆角方形渐变底，底色由 CSS 类控制） */
const NT_ICONS = {
  wechat: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M8.4 4.8c-2.9 0-5.2 1.9-5.2 4.3 0 1.5.9 2.8 2.3 3.6L4.9 15l2.6-1.2c.3 0 .5.1.8.1 2.9 0 5.2-1.9 5.2-4.3S11.3 4.8 8.4 4.8z" opacity=".62"/><path d="M15.8 8.8c-3.1 0-5.6 2-5.6 4.5s2.5 4.5 5.6 4.5c.5 0 .9-.1 1.4-.2l2.5 1.2-.6-2.1c1.3-.8 2.2-2.1 2.2-3.4 0-2.5-2.5-4.5-5.5-4.5z"/></svg>',
  qq: '<svg viewBox="0 0 24 24" fill="currentColor"><path fill-rule="evenodd" clip-rule="evenodd" d="M12 3.6c-2.9 0-4.9 2.1-4.9 5 0 .9-.3 1.7-.9 2.4-.9 1.2-1.7 2.4-1.7 3.9 0 1.4.9 2.3 2 2.3.7 0 1.3-.3 1.8-.8.8 1.2 2.2 2 3.7 2s2.9-.8 3.7-2c.5.5 1.1.8 1.8.8 1.1 0 2-.9 2-2.3 0-1.5-.8-2.7-1.7-3.9-.6-.7-.9-1.5-.9-2.4 0-2.9-2-5-4.9-5zM9.8 8.7a1.05 1.05 0 1 0 0 2.1 1.05 1.05 0 0 0 0-2.1zm4.4 0a1.05 1.05 0 1 0 0 2.1 1.05 1.05 0 0 0 0-2.1z"/></svg>',
  cloudmusic: '<svg viewBox="0 0 24 24" fill="currentColor"><path fill-rule="evenodd" clip-rule="evenodd" d="M12 3.4a8.6 8.6 0 1 0 0 17.2 8.6 8.6 0 0 0 0-17.2zm0 5.1a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7z"/><circle cx="12" cy="12" r="1.15"/></svg>',
  mail: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="3.2" y="5.6" width="17.6" height="12.8" rx="2.8"/><path d="M4.8 8.2l6 4.4a2 2 0 0 0 2.4 0l6-4.4"/></svg>',
  music: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M9 17.4V6.6l9-2v10.2"/><circle cx="6.6" cy="17.4" r="2.4" fill="currentColor" stroke="none"/><circle cx="15.6" cy="14.8" r="2.4" fill="currentColor" stroke="none"/></svg>',
  system: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8.3"/><path d="M12 11v5.4"/><circle cx="12" cy="7.9" r="1.2" fill="currentColor" stroke="none"/></svg>',
  bt: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M7 8l10 8.6L12 20V4l5 3.4L7 16"/></svg>',
  mic: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="2.8" width="6" height="11.2" rx="3"/><path d="M5.4 11.4a6.6 6.6 0 0 0 13.2 0M12 18v3M8.6 21h6.8"/></svg>',
  cam: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="2.8" y="6.4" width="12.8" height="11.2" rx="3"/><path d="M15.6 10.6l5.6-2.8v8.4l-5.6-2.8"/></svg>',
  im: '<svg viewBox="0 0 24 24" fill="currentColor"><path fill-rule="evenodd" clip-rule="evenodd" d="M5.2 4.8h13.6A2.2 2.2 0 0 1 21 7v8.2a2.2 2.2 0 0 1-2.2 2.2h-6.5L7 20.6v-3.2H5.2A2.2 2.2 0 0 1 3 15.2V7a2.2 2.2 0 0 1 2.2-2.2zM7.6 9.3a1.15 1.15 0 1 0 0 2.3 1.15 1.15 0 0 0 0-2.3zm4.4 0a1.15 1.15 0 1 0 0 2.3 1.15 1.15 0 0 0 0-2.3zm4.4 0a1.15 1.15 0 1 0 0 2.3 1.15 1.15 0 0 0 0-2.3z"/></svg>',
  def: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M18 16.2v-4.6a6 6 0 1 0-12 0v4.6l-1.7 2.4h15.4z"/><path d="M9.9 21.2a2.2 2.2 0 0 0 4.2 0"/></svg>',
};
/* 原生程序图标缓存（kind → data URI）：QQ/微信等读得到 exe 真图标就优先用它，
   读不到才回退到上面重设的 macOS 风格设计图标（老曹 2026-12-23 约定）。 */
const REAL_ICONS = {};
function appIcoHtml(kind, icon) {
  const real = icon || REAL_ICONS[kind] || "";
  return real ? `<img src="${real}" alt=""/>` : (NT_ICONS[kind] || NT_ICONS.def);
}
function ntKind(app) {
  const n = (app || "").toLowerCase();
  if (/蓝牙|bluetooth/.test(n)) return "bt";
  // 摄像头 / 麦克风占用事件（通知-其他）：app 固定为「麦克风」「摄像头」，程序名在 title
  if (/麦克风|microphone/.test(n)) return "mic";
  if (/摄像头|camera|webcam/.test(n)) return "cam";
  if (/微信|wechat|weixin/.test(n)) return "wechat";
  if (/(^|[^a-z])qq($|[^a-z])/.test(n)) return "qq";
  // 钉钉/企微/飞书等办公通讯：与 QQ/微信同级（消息未读 → 弹层 + 红点）
  if (/钉钉|dingtalk|企业微信|wxwork|wecom|飞书|feishu|lark/.test(n)) return "im";
  if (/网易云|cloudmusic/.test(n)) return "cloudmusic";
  if (/mail|outlook|邮件/.test(n)) return "mail";
  if (/音乐|music|spotify|kugou|kuwo/.test(n)) return "music";
  if (/系统|windows|安全|defender|更新|运维/.test(n)) return "system";
  return "def";
}
/* 规则（老曹 2026-12-21）：只有 QQ / 微信 / 钉钉 / 企微等通讯办公消息未读
   才弹动画通知、亮红点；蓝牙连接提醒只弹专属动画不计未读；其余通知一律
   静默入表不动画不红点 —— 存量数据里非通讯类的未读态启动时降为已读 */
const NT_UNREAD_KINDS = { qq: 1, wechat: 1, im: 1 };
notifItems.forEach((n) => {
  if (n.unread) {
    const k = ntKind(n.app);
    if (!NT_UNREAD_KINDS[k]) n.unread = false;
  }
});
notifUnread = notifItems.filter((n) => n.unread).length;
// 启动时仍有 QQ/微信未读 → 角标序号对齐为 1，胶囊红点立即亮（iOS 角标语义跨重启保留）
if (notifUnread > 0) { ntSeq = 1; ntSeqSeen = 0; }
function ntSave() {
  localStorage.setItem(NT_KEY, JSON.stringify(notifItems.slice(0, NT_MAX)));
}
/* 胶囊通知展示：图标 + 文案弹入，停留 4 秒后收回；弹层结束后未读红点才
   出现。opts 可覆盖图标与分类类（蓝牙设备按耳机/鼠标/键盘弹入专属动画）。
   动画时序（iOS 式三段）：轮廓/宽度先展开 → 内容后入场 → 结束时内容先淡出
   → 深色壳收窄 → 默认层（时间/红点）最后淡入。 */
let capNotifyTimer = null;
let capNotifyGen = 0; // 通知动画轮次：新一轮通知/展开接管后，旧收回定时器全部作废
/* 动画通知弹层停留时长：设置页「动画通知停留时长」（默认 4 秒，1~15 秒钳制） */
function capNotifyMs() {
  return Math.max(1, Math.min(15, Math.round(setNum("capNotifySec", 4)))) * 1000;
}
/* 胶囊通知宽度快照（收回用）：notify 前锁定默认层实际宽度 */
let capDefaultW = 0;
function capsuleNotify(app, text, opts = {}) {
  // 面板展开 / 形变进行中时胶囊不可见，不做变宽动画（避免污染收展态）
  if (expanded || morphBusy) return;
  // 勿扰闸门：关闭弹层动画后只走红点（ntAdd 已入列表，红点由 renderNotifs 点亮）；
  // bypassDnd=健康提醒预览（设置页「预览提醒」强制播放，不受勿扰影响）
  if (!setOn("notifyPopup") && !opts.bypassDnd) return;
  // 弹层真正要展示时才响（勿扰/面板展开态不响）；健康提醒归类为“提醒”音
  chime(opts.cls === "health" ? "remind" : "notify");
  // 小白条态收到带动画提示的通知：横线淡出 → 弹胶囊动画 → 横线淡入回归。
  // homeMode 记忆不清（收回后仍回横线）；rgn 在弹层结束时切回横线命中域
  // 来源判断：展示胶囊期间 nav 类已摘除，仅看 classList 会把「上一轮通知/提醒收回
  // 途中来了新通知」误判为非横条来源而不回横条 → 以 homeMode 记忆为准
  const fromNav = !expanded && (island.classList.contains("nav") || homeMode === "nav");
  if (fromNav) island.classList.remove("nav");
  const kind = ntKind(app);
  const ico = $("capNoteIco");
  ico.className = "nt-pic " + (opts.cls || (kind === "def" ? "system" : kind));
  ico.innerHTML = opts.ico || appIcoHtml(kind, "");
  $("capNoteText").textContent = text;
  const capsule = $("capsule");
  const gen = ++capNotifyGen; // 作废旧通知动画的收尾定时器
  const wasNotifying = island.classList.contains("notifying");
  const midShrink = island.classList.contains("capshrink"); // 正处在收回途中
  // 默认层宽度必须按当前真实状态现测（含红点显隐/播放音浪）：旧实现只在首次
  // 锁定一次，红点出现后默认层变宽 9.5px，收回落定时 width:auto 会突然“抽搐”
  // 一下并让 rgn 与 DOM 错位。收回途中/弹层中保留快照，避免测到宽态盒
  if (!wasNotifying && !midShrink) capDefaultW = capsuleWidthAuto() || capsule.offsetWidth || 0;
  // 离屏测量通知层内容宽（复用 .cap-note 排版样式）
  let targetW = capDefaultW;
  try {
    const probe = document.createElement("div");
    probe.className = "cap-note";
    probe.style.cssText = "position:fixed;left:-9999px;top:0;visibility:hidden;pointer-events:none;inset:auto";
    probe.appendChild(ico.cloneNode(true));
    const t = document.createElement("span");
    t.className = "cap-note-text";
    t.textContent = $("capNoteText").textContent;
    probe.appendChild(t);
    document.body.appendChild(probe);
    // 内容(图标21+gap8+文字) + 胶囊 padding 20（0 10px）
    targetW = Math.round(probe.getBoundingClientRect().width + 20);
    probe.remove();
  } catch { /* 测量失败退回默认宽度 */ }
  targetW = Math.max(capDefaultW, Math.min(targetW, 320)); // clamp：不窄于默认、不超 320

  // 重启内容弹入动画（同步 reflow，不产生中间帧闪烁）；capshrink 立即解除
  island.classList.remove("notifying", "capshrink");
  void island.offsetWidth;
  island.classList.add("notifying");
  // DOM 宽度一步到位（notifying/capshrink 态 CSS 已禁用 width 过渡），形变
  // 完全交给 rgn 逐帧轮廓插值：WebView 只重排/重绘一次，不再出现 CSS width
  // 过渡与 rgn 双动画并跑、文字每帧重排的卡顿/抽搐
  capsule.style.width = targetW + "px";
  const capH = capsule.offsetHeight || 30;
  const capY = capsule.offsetTop;
  const targetRect = { x: Math.round(((window.innerWidth - targetW) / 2) * 10) / 10, y: capY, w: targetW, h: capH };
  stageOn();
  const POP_MS = 380;
  requestAnimationFrame(() => {
    if (gen !== capNotifyGen) return;
    // 起点由 Rust 侧取 RGN_STATE 现值：弹层中途重定目标（wasNotifying）/
    // 收回途中反向展开（midShrink）都从当前轮廓平滑续播，不跳变
    animRgn(targetRect, capH / 2, POP_MS, EASE_NOTIFY);
    invoke("dbg_ping", { tag: `notify rgn-anim w=${targetW}${wasNotifying ? " (retarget)" : ""}${midShrink ? " (from-shrink)" : ""}` });
  });
  hotLockUntil = Math.max(hotLockUntil, Date.now() + POP_MS + 80);
  setTimeout(() => {
    if (gen !== capNotifyGen) return;
    if (!expanded && !morphBusy) island.classList.remove("stageon");
    if (Date.now() >= hotLockUntil) { hotLockUntil = 0; reportHot(); }
  }, POP_MS + 110);
  if (capNotifyTimer) clearTimeout(capNotifyTimer);
  capNotifyTimer = setTimeout(() => {
    capNotifyTimer = null;
    if (gen !== capNotifyGen) return; // 已被新一轮通知/展开接管
    // 内容先淡出（notifying 移除）+ 深色壳保持（capshrink 隐藏默认层）→ rgn 收窄
    island.classList.remove("notifying");
    island.classList.add("capshrink");
    // 先解除宽度锁定回 auto，再让红点/未读态落定并实测默认层终态宽（红点会占
    // 5.5+4px），锁定到终止宽后再由 rgn 从宽态逐帧收窄：收尾 width:auto 与
    // 已上报 rgn 同宽，红点淡入不再把胶囊撑跳一下
    capsule.style.width = "";
    renderNotifs(); // 弹层结束时若有未读，此刻点亮红点（capshrink 期间默认层隐藏，红点动画随层淡入重放）
    // 弹层播完后：日程提醒还在 1 分钟窗口内 → 恢复日程提醒态
    const resumeSched = () => {
      if (Date.now() < schedUntil) {
        setTimeout(() => { if (gen === capNotifyGen) schedCapsuleOn(schedText); }, 560);
      }
    };
    const SHRINK_MS = 340;
    // 来自小横条：收回全程直接以横条壳 + 同色 #stage 铺底渲染，由 clip-path
    // 把 150×30 平滑收成 120×5。旧实现在 capshrink 期间把胶囊宽度瞬间打回 auto(85px)，
    // 动画前段靠「中间 85px 胶囊 + 两侧舞台」拼形状，落定瞬间才换成 #navBar →
    // 先显一半、另一半突然出现且圆角拼缝/色差。起点即 landNavInstant 隐藏胶囊、
    // 亮出横条；navmorph 期间去掉横条内描边，全程纯色无接缝，落定零跳变。
    if (fromNav && homeMode === "nav" && !expanded) {
      const nb = navBarRectCss();
      island.classList.remove("capshrink");
      landNavInstant();
      island.classList.add("navmorph");
      stageOn();
      animRgn(nb, 0, SHRINK_MS, EASE_IOS);
      hotLockUntil = Math.max(hotLockUntil, Date.now() + SHRINK_MS + 80);
      setTimeout(() => {
        // 无论被哪条路径接管，先保证舞台铺底与临时裁剪不残留：
        // 否则 stageon 铺底 + 包络 rgn 会让形变舞台一直占着窗口轮廓
        if (gen !== capNotifyGen) {
          island.classList.remove("stageon", "navmorph");
          clearClip();
          invoke("dbg_ping", { tag: "notify-back-to-bar superceded heal" });
          return;
        }
        if (expanded || homeMode !== "nav") { // 期间被展开/切回胶囊模式接管
          capsule.style.width = "";
          island.classList.remove("capshrink", "stageon", "navmorph");
          clearClip();
          if (!expanded && !morphBusy) { hotLockUntil = 0; reportHotCapsuleLayout(); }
          return;
        }
        capsule.style.width = "";
        island.classList.remove("capshrink", "stageon", "navmorph");
        invoke("nav_flush", { on: true });
        invoke("dbg_ping", { tag: "notify-back-to-bar" });
        navUnreadSync();
        navBarRgnReport();
        morphBusy = false;
        hotLockUntil = 0;
      }, SHRINK_MS + 34);
      resumeSched();
      return;
    }
    const backW = capsule.offsetWidth || capDefaultW;
    capDefaultW = backW;
    // DOM 先回默认宽（无过渡），rgn 从宽轮廓逐帧收窄：多出的 rgn 区域由舞台
    // 深色填充（不露白），视觉上是深色外壳平滑收成默认胶囊
    capsule.style.width = backW + "px";
    stageOn();
    const backH = capsule.offsetHeight || 30;
    const backY = capsule.offsetTop;
    animRgn({ x: Math.round(((window.innerWidth - backW) / 2) * 10) / 10, y: backY, w: backW, h: backH }, backH / 2, SHRINK_MS, EASE_IOS);
    hotLockUntil = Math.max(hotLockUntil, Date.now() + SHRINK_MS + 80);
    setTimeout(() => {
      if (gen !== capNotifyGen) return;
      capsule.style.width = "";
      island.classList.remove("capshrink"); // 默认层（时间/红点）淡入 + 红点弹入
      if (!expanded && !morphBusy) {
        island.classList.remove("stageon");
        hotLockUntil = 0;
        reportHot();
      }
    }, SHRINK_MS + 40);
    resumeSched();
  }, capNotifyMs());
}

/* 分类筛选芯片：消息/蓝牙/其他 三档常显（不再随数据增减隐藏，删“全部”）*/
const NT_FILTER_NAMES = { msg: "消息", bt: "蓝牙", other: "其他" };
/* 三档分类：IM/通信 → 消息；蓝牙 → 蓝牙；其余（音乐/系统/未识别）→ 其他 */
function ntCat(app) {
  const k = ntKind(app);
  return k === "wechat" || k === "qq" || k === "im" || k === "mail" ? "msg" : k === "bt" ? "bt" : "other";
}
let ntFilter = "msg"; // 默认落在“消息”（首页即消息界面）
function renderNtFilters() {
  const host = $("ntFilters");
  const kinds = ["msg", "bt", "other"];
  if (!kinds.includes(ntFilter)) ntFilter = "msg";
  host.hidden = false;
  // 筛选集合未变时不重建按钮（每次 renderNotifs 都重建会让悬停态闪动、多做一次 DOM 解析）
  if (host.dataset.filter === ntFilter) {
    host.querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.k === ntFilter));
    return;
  }
  host.dataset.filter = ntFilter;
  host.innerHTML = kinds.map((k) =>
    `<button data-k="${k}" class="${k === ntFilter ? "on" : ""}">${NT_FILTER_NAMES[k] || k}</button>`).join("");
  host.querySelectorAll("button").forEach((b) =>
    b.addEventListener("click", () => { ntFilter = b.dataset.k; renderNotifs(); }));
}

/* 通知入表公共内核：unread=true 仅用于 QQ/微信消息（红点/未读高亮唯一来源） */
function ntInsert(n, unread) {
  const app = n.app || "系统通知";
  const title = n.title || "";
  if (n.icon) {
    const rk = ntKind(app);
    if (rk === "qq" || rk === "wechat" || rk === "cloudmusic" || rk === "mail") REAL_ICONS[rk] = n.icon;
  }
  notifItems = notifItems.filter((x) => x.ts && Date.now() - x.ts < NT_TTL_MS);
  const dupe = notifItems.find((x) =>
    !x.body && x.app === app && x.title === title && x.ts && Date.now() - x.ts < 5 * 60 * 1000);
  if (dupe) {
    dupe.ts = Date.now();
    dupe.time = n.time || dupe.time;
    if (unread) dupe.unread = true;
  } else {
    notifItems.unshift({ app, title, body: n.body || "", time: n.time || "", ts: Date.now(),
      unread: !!unread, pid: n.pid || 0, proc: n.proc || "", icon: n.icon || "" });
    if (notifItems.length > NT_MAX) notifItems.pop();
  }
  if (unread) ntSeq++; // 角标序号：只有 QQ/微信消息未读才推进（胶囊红点唯一来源）
  notifUnread = notifItems.filter((i) => i.unread).length;
  ntSave();
  renderNotifs();
}

function nowHm() {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/* QQ 消息通道：任务栏闪烁（候选）与 QQ 系统 Toast（佐证）双信号互相印证。
   QQ 常因启动/子窗口/自身状态类事件闪任务栏，单独闪烁不再弹任何提醒；
   状态类 Toast（无正文/标题就是 QQ 且内容为登录·安全·空间等）也不单独算消息。
   真消息 Toast（有联系人/群名或正文）自身即充分信号；"QQ/QQ/空" 这类
   无内容 Toast 需与 5s 内闪烁配对才算消息。 */
let qqFlashAt = 0, qqToastAt = 0, qqMsgAt = 0, qqToastInfo = null;
function qqConfirm(src) {
  if (!setOn("wxMonitor")) return;
  const now = Date.now();
  if (now - qqMsgAt < 4000) return; // 同一条消息连发去抖：只弹一次
  qqMsgAt = now;
  const info = qqToastInfo || {};
  const hasTitle = info.title && !/^qq$/i.test(String(info.title).trim());
  const title = hasTitle ? info.title : "新消息";
  const body = hasTitle ? (info.body || "") : "";
  wxQq = true;
  wxLastSrc = "qq";
  invoke("dbg_ping", { tag: "qq msg confirm " + src });
  ntInsert({ app: "QQ", title, body, time: nowHm(), icon: info.icon || "", proc: "qq.exe" }, true);
  capsuleNotify("QQ", "你收到一条消息", info.icon ? { ico: `<img src="${info.icon}" alt=""/>` } : undefined);
}
function onQqToast(n) {
  const title = String(n.title || "").trim();
  const body = String(n.body || "").trim();
  // 状态类 Toast 直接忽略（登录/下线/安全/空间/游戏/频道/钱包/更新等）
  if (/^qq$/i.test(title) && /(登录|下线|安全|验证|异常|更新|版本|修复|空间|游戏|频道|钱包|小程序|清理|退出的|公告)/.test(body)) {
    invoke("dbg_ping", { tag: "qq status toast ignored" });
    return;
  }
  qqToastAt = Date.now();
  qqToastInfo = n;
  const hasText = (title && !/^qq$/i.test(title)) || !!body;
  if (hasText) { qqConfirm("toast"); return; }
  // 无内容 Toast（"QQ"）：需与任务栏闪烁 5s 内互相佐证
  if (Date.now() - qqFlashAt <= 5000) qqConfirm("flash+toast");
}

function ntAdd(n) {
  const app = n.app || "系统通知";
  const title = n.title || "";
  const body = n.body || "";
  const kind = ntKind(app);
  // QQ：走双信号确认通道（绝不直接入表/弹层）
  if (kind === "qq") { onQqToast(n); return; }
  // 微信消息：唯一与 QQ 同级的未读提醒（未读红点 + 胶囊动画）
  if (kind === "wechat") {
    ntInsert({ app, title, body, time: n.time, pid: n.pid, proc: n.proc, icon: n.icon }, true);
    wxWx = true; wxLastSrc = "wechat";
    capsuleNotify(app, "你收到一条消息", n.icon ? { ico: `<img src="${n.icon}" alt=""/>` } : undefined);
    return;
  }
  // 钉钉 / 企微 / 飞书等办公通讯：机制与 QQ/微信一致（未读红点 + 胶囊弹层动画）
  if (kind === "im") {
    // 状态类提示（登录/退出/版本更新等）不当消息
    if (/(登录|下线|退出|更新|版本|升级|修复|公告|安全|验证|异常)/.test(title + " " + body)) {
      ntInsert({ app, title, body, time: n.time, pid: n.pid, proc: n.proc, icon: n.icon }, false);
      return;
    }
    ntInsert({ app, title, body, time: n.time, pid: n.pid, proc: n.proc, icon: n.icon }, true);
    capsuleNotify(app, "你收到一条消息", n.icon ? { ico: `<img src="${n.icon}" alt=""/>` } : undefined);
    return;
  }
  // 蓝牙连接/断开：设备状态提醒（非消息）——保留专属弹入动画，但不计未读/红点
  if (/蓝牙|bluetooth/i.test(app)) {
    ntInsert({ app, title, body, time: n.time, pid: n.pid, proc: n.proc, icon: n.icon }, false);
    const dk = devKind(body || title || "");
    const off = /断开/.test(title || "");
    const low = /低电|电量/.test(title || "");
    const text = low ? `${body || "蓝牙设备"} 电量低` : `${body || "蓝牙设备"} ${off ? "已断开" : "已连接"}`;
    const cls = dk === "headset" ? "btheadset" : dk === "mouse" ? "btmouse" : dk === "keyboard" ? "btkeyboard" : "bt";
    const ico = dk === "headset" ? BT_NT_HEADSET : dk === "mouse" ? BT_NT_MOUSE : dk === "keyboard" ? BT_NT_KEYBOARD : NT_ICONS.bt;
    capsuleNotify(app, text, { cls, ico });
    return;
  }
  // 其余系统通知（钉钉/企业微信/邮件/音乐/系统…）：静默入列表，不弹动画、不红点
  ntInsert({ app, title, body, time: n.time, pid: n.pid, proc: n.proc, icon: n.icon }, false);
}
function ntMarkRead() {
  notifItems.forEach((i) => (i.unread = false));
  notifUnread = 0;
  wxWx = false;
  wxQq = false;
  ntSeqSeen = ntSeq;
  ntSave();
  renderNotifs();
}
/* IM 已读回归：shell hook 报“该 IM 未读清零”（用户回应用看过了）→
   该 IM 的全部未读卡片同步转已读（红点熄灭+降透明度） */
function ntReadByKind(kind) {
  let hit = false;
  notifItems.forEach((i) => {
    if (i.unread && ntKind(i.app) === kind) { i.unread = false; hit = true; }
  });
  // 源 app 已读回归 / 点击跳转视为该 IM 已读：卡片与 wx 标志一起清
  if (kind === "wechat") wxWx = false;
  if (kind === "qq") wxQq = false;
  notifUnread = notifItems.filter((i) => i.unread).length;
  if (hit) ntSave();
}
/* 未读标志与卡片对齐：wxWx/wxQq 只能在「还有该来源未读卡片」时保持 true。
   旧实现里 wx 标志只靠 shell hook 下降沿清、卡片已读/标记全部已读/删除/清空
   都不动它 → 卡片全已读后 wxQq/wxWx 仍挂 true，renderCapIndicators 胶囊红点
   又被「进通知视图看过即清」隐藏，而展开路由 still 判 unread → 每次展开都跳
   通知/消息界面（老曹 2026-12-23 反馈）。这里在每次渲染前自愈对齐。 */
function syncImFlags() {
  if (wxWx && !notifItems.some((n) => n.unread && ntKind(n.app) === "wechat")) wxWx = false;
  if (wxQq && !notifItems.some((n) => n.unread && ntKind(n.app) === "qq")) wxQq = false;
}
function ntClear() {
  notifItems = [];
  notifUnread = 0;
  wxWx = false;
  wxQq = false;
  ntSeqSeen = ntSeq;
  ntSave();
  renderNotifs();
}
/* ============================================================
   胶囊默认层指示区：未读图标（右上角红点）+ 隐私占用（橙点 + 麦克风/摄像头图标）
   · 未读图标：每个未读的通讯类（微信/QQ/钉钉企微飞书）一枚应用图标，右上角挂红点角标
     （取代旧版单颗裸红点）。图标优先取通知里抓到的真实应用图标，没有则内置线稿图标。
   · 隐私占用：Rust 侧句柄扫描（摄像头）/ 注册表（麦克风）实时检测 → media://status 推送，
     被占用即显示「占用程序图标 + 右上角橙点」（同 iOS 橙点），与未读图标同一视觉语言；
     取不到程序图标时回退内置摄像头/麦克风线稿。同一程序同时占麦+摄像头只显示一枚图标。
   ============================================================ */
const PRIV_ICONS = {
  mic: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="2.8" width="6" height="11.2" rx="3"/><path d="M5.4 11.4a6.6 6.6 0 0 0 13.2 0M12 18v3M8.6 21h6.8"/></svg>',
  cam: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="2.8" y="6.4" width="12.8" height="11.2" rx="3"/><path d="M15.6 10.6l5.6-2.8v8.4l-5.6-2.8"/></svg>',
};
let privState = { mic: false, cam: false, mic_app: "", cam_app: "", mic_icon: "", cam_icon: "" };
let capIndKey = "";    // 指示内容指纹（未读种类 | 隐私占用）
let capIndLayout = ""; // 上次布局状态（判断胶囊宽度是否变化 → 重报 rgn）
/* 未读程序列表：按应用聚合、最近通知在前（notifItems 新→旧）。
   旧实现按 kind 聚合 → 钉钉/企微/飞书同归 im 只显示一枚；改为按 app 各自一枚。 */
function unreadApps() {
  const out = [];
  for (const n of notifItems) {
    if (!n.unread) continue;
    const k = ntKind(n.app);
    if (!NT_UNREAD_KINDS[k]) continue;
    const app = n.app || "未知";
    if (out.some((x) => x.key === app)) continue;
    out.push({ key: app, kind: k, icon: n.icon || "" });
  }
  return out;
}
// 隐私占用项：按程序聚合（同一程序同时占麦+摄像头 → 一枚图标）
function privItems() {
  const items = [];
  const add = (kind, app, icon) => {
    const key = (app || kind).toLowerCase();
    const hit = items.find((x) => x.key === key);
    if (hit) { hit.kinds.push(kind); if (!hit.icon && icon) hit.icon = icon; return; }
    items.push({ key, kinds: [kind], icon: icon || "" });
  };
  if (privState.mic) add("mic", privState.mic_app, privState.mic_icon);
  if (privState.cam) add("cam", privState.cam_app, privState.cam_icon);
  return items;
}
/* 胶囊左侧图标槽位：空模式（未开启待机显示内容）最多 2 槽（未读优先，隐私图标补位），
   多余未读程序收进 +N 徽标，保持 85px 基准宽度不随程序数无限拉长；
   开启待机内容后左侧是内容 + 图标组，放宽到 4 枚。 */
const CAP_ICON_MAX_BARE = 2;
const CAP_ICON_MAX_IDLE = 4;
function renderCapIndicators() {
  const cd = $("capDot"), pv = $("capPriv");
  if (!cd || !pv) return;
  const apps = unreadApps();
  const notch = island.classList.contains("notifying");
  const bare = !!($("capsule") && $("capsule").classList.contains("capbare"));
  const unreadHidden = ntSeq <= ntSeqSeen || notch; // 看过即清（进通知视图对齐）+ 弹层期隐藏
  const maxU = bare ? CAP_ICON_MAX_BARE : CAP_ICON_MAX_IDLE;
  const showU = unreadHidden ? [] : apps.slice(0, maxU);
  const more = unreadHidden ? 0 : Math.max(0, apps.length - showU.length);
  const allPv = privItems();
  const showPv = bare ? allPv.slice(0, Math.max(0, CAP_ICON_MAX_BARE - showU.length)) : allPv;
  const privHidden = !showPv.length || notch;
  const key = (bare ? "b" : "n") + "|"
    + showU.map((a) => a.key + ":" + a.kind + ":" + (a.icon ? "i" : "s")).join(",")
    + "|" + more + "|"
    + showPv.map((x) => x.key + ":" + x.kinds.join("+") + ":" + (x.icon ? "i" : "s")).join(",");
  if (key !== capIndKey) {
    capIndKey = key;
    cd.innerHTML = showU.map((a) =>
      `<span class="cap-ui nt-pic ${a.kind}">${appIcoHtml(a.kind, a.icon)}</span>`).join("")
      + (more ? `<span class="cap-more" data-tip="另有 ${more} 个程序有未读通知">+${more}</span>` : "");
    pv.innerHTML = showPv.map((x) => {
      const ico = x.icon ? `<img src="${x.icon}" alt=""/>` : (PRIV_ICONS[x.kinds[0]] || "");
      return `<span class="cap-pv ${x.kinds.join(" ")}">${ico}</span>`;
    }).join("");
  }
  cd.hidden = unreadHidden || (!showU.length && !more);
  pv.hidden = privHidden;
  // 指示显隐/数量变化会改变默认层宽度（胶囊 width:auto 即时变宽）→ 胶囊常态下
  // 同步重报 rgn，避免胶囊比窗口形状宽被裁 / 消失后 rgn 多出透明余量。
  // 弹层/收回/展开/形变期间由各自动画接管（记账后由它们收尾时重报）
  const layout = (unreadHidden ? "0" : String(showU.length) + (more ? "+" + more : "")) + "|" + (privHidden ? "0" : String(showPv.length));
  if (layout !== capIndLayout) {
    capIndLayout = layout;
    syncCapsuleLayoutIfIdle();
  }
  syncCapSigs(); // 空模式右侧红点/橙点跟随左侧图标组显隐
}
/* ---------- 摄像头 / 麦克风 连接·关闭 通知（通知-其他） ----------
   media://status 推送的是原始占用态（~260ms 轮询，可能瞬时抖动）：
   · 700ms 稳定确认后才记事件；首次（启动基线）只登记不补发；
   · 进行中只按「开始使用 / 已停止使用」各记一条，静默入表（不计未读、不红点、不弹层）；
   · app 固定为「麦克风」「摄像头」（ntCat → 其他），程序名放 title，程序图标有则用真图标 */
let privPrimed = false;
let privActive = { mic: null, cam: null }; // 当前占用中的稳定记录 {app, icon}
let privSettleTimer = 0;
function privSnap() {
  return {
    mic: !!privState.mic, cam: !!privState.cam,
    mic_app: privState.mic_app || "", cam_app: privState.cam_app || "",
    mic_icon: privState.mic_icon || "", cam_icon: privState.cam_icon || "",
  };
}
function privNotify(kind, name, icon, on) {
  const label = kind === "mic" ? "麦克风" : "摄像头";
  const body = on ? `开始使用${label}` : `已停止使用${label}`;
  // 同程序同状态 8s 内去重（防个别程序反复开关刷屏）
  const recent = notifItems.find((x) => x.app === label && x.title === name && x.body === body && Date.now() - (x.ts || 0) < 8000);
  if (recent) return;
  ntInsert({ app: label, title: name, body, time: nowHm(), icon: icon || "" }, false);
}
function privCommit() {
  const s = privSnap();
  const nameOf = (v) => String(v || "").trim() || "未知程序";
  if (!privPrimed) {
    privPrimed = true;
    privActive.mic = s.mic ? { app: nameOf(s.mic_app), icon: s.mic_icon } : null;
    privActive.cam = s.cam ? { app: nameOf(s.cam_app), icon: s.cam_icon } : null;
    return;
  }
  for (const k of ["mic", "cam"]) {
    const on = s[k];
    const app = nameOf(s[k + "_app"]);
    const icon = s[k + "_icon"];
    const cur = privActive[k];
    if (on && !cur) {
      privActive[k] = { app, icon };
      privNotify(k, app, icon, true);
    } else if (on && cur) {
      // 占用期间程序名由空补全（首次扫描没拿到 exe 名）：只修正记录，不重复通知
      if (cur.app === "未知程序" && app !== "未知程序") { cur.app = app; if (icon) cur.icon = icon; }
    } else if (!on && cur) {
      privActive[k] = null;
      privNotify(k, cur.app, cur.icon, false); // 关闭沿用占用时记住的程序名/图标
    }
  }
}
function privScheduleSettle() {
  if (privSettleTimer) clearTimeout(privSettleTimer);
  privSettleTimer = setTimeout(() => { privSettleTimer = 0; privCommit(); }, 700);
}
listenRaw("media://status", (ev) => {
  privState = { mic: false, cam: false, mic_app: "", cam_app: "", mic_icon: "", cam_icon: "", ...(ev.payload || {}) };
  renderCapIndicators();
  privScheduleSettle();
});

/* 通知记录保留 7 天：今天只显时间，昨天加「昨天」，更早加「M/D」避免跨日混淆 */
function ntTimeText(n) {
  const d = new Date(n.ts || 0);
  const t = n.time || `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  const now = new Date();
  const day0 = (x) => `${x.getFullYear()}-${x.getMonth()}-${x.getDate()}`;
  if (day0(d) === day0(now)) return t;
  const y = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  if (day0(d) === day0(y)) return `昨天 ${t}`;
  return `${d.getMonth() + 1}/${d.getDate()} ${t}`;
}
function renderNotifs() {
  syncImFlags(); // 卡片已读/删除/清空后自愈清掉残留的 wx 未读标志（防展开路由卡在通知视图）
  const list = $("ntList");
  const keepTop = list.scrollTop; // 重绘（新通知/点读）后保持滚动位置，不跳回顶部
  // 微信/QQ 未读 pill（只有有无语义，无条数——shell hook 通道能力边界）
  $("wxPill").hidden = !(wxWx || wxQq);
  if (wxWx || wxQq) $("wxPill").textContent = (wxLastSrc === "qq" ? "QQ" : "微信") + " · 新消息";
  // 胶囊红点：未读通知或微信/QQ 未读；弹层展示期隐藏（默认层被通知层替代，
  // 红点发生在弹层结束之后——“图标 2 秒 → 红点”时序）
  // 胶囊红点=iOS 角标：「有事没看」；序号对齐=看过。卡片未读高亮不受影响（仍点击才算）
  if (expanded && VIEWS[viewIdx] && VIEWS[viewIdx].key === "notify") ntSeqSeen = ntSeq; // 用户正看通知视图 → 实时对齐
  // 胶囊默认层指示区（未读图标+角标 / 隐私橙点+图标）：统一渲染 + 宽度变化时重报 rgn
  renderCapIndicators();
  navUnreadSync(); // 小白条态：未读状态同步（横线泛红呼吸/熄灭）
  renderNtFilters();
  if (!notifItems.length) {
    list.innerHTML = `<div class="cl-empty">暂无通知 · 新的系统提示会出现在这里<br/>（微信需开启通知并处于后台）</div>`;
    return;
  }
  const shown = notifItems
    .map((n, i) => ({ n, i }))
    .filter((x) => ntFilter === "all" || ntCat(x.n.app) === ntFilter);
  if (!shown.length) {
    list.innerHTML = `<div class="cl-empty">“${NT_FILTER_NAMES[ntFilter] || "该分类"}”暂无通知</div>`;
    return;
  }
  list.innerHTML = shown.map(() => `
    <div class="nt-card" data-pid="0">
      <span class="nt-pic"></span>
      <div class="nt-body"><b></b><span></span></div>
      <div class="nt-meta"><time></time></div>
    </div>`).join("");
  const cards = list.querySelectorAll(".nt-card");
  shown.forEach((x, k) => {
    const n = x.n;
    cards[k].dataset.idx = String(x.i);
    const kind = ntKind(n.app);
    const pic = cards[k].querySelector(".nt-pic");
    pic.classList.add(kind === "def" ? "system" : kind);
    pic.innerHTML = appIcoHtml(kind, n.icon);
    cards[k].dataset.pid = String(n.pid || 0);
    if (n.proc) cards[k].dataset.proc = n.proc;
    cards[k].querySelector(".nt-body b").textContent = n.title ? `${n.title}` : n.app;
    cards[k].querySelector(".nt-body span").textContent = n.body || (n.title ? n.app : "");
    cards[k].querySelector("time").textContent = ntTimeText(n);
    if (n.unread) {
      cards[k].querySelector(".nt-meta").insertAdjacentHTML("beforeend", '<span class="nt-dot"></span>');
      cards[k].classList.add("unread"); // 未读高亮：亮底 + inset 描边（与已读降透明形成明暗对比）
    } else {
      cards[k].classList.add("read"); // 已读降透明度（与未读红点形成“已读/未读”标识）
    }
  });
  list.scrollTop = keepTop;
}
/* 【run151 回归还原】点卡跳转恢复为最初的最小链路：只唤起，不做任何
   收回 / 遮罩 / 隐藏 / 延时。此前围绕白闪叠加的 collapse-on-click、
   物理隐藏、暗纱，每一个前置动作本身都在触发一次 DWM 重建（rgn 收缩、
   窗口隐藏、场景切换），补丁越叠闪得越勤。跳转瞬间窗口画面零变化，
   岛的去留交给光标离开后 idle 的自然收回（与最初行为一致）。 */

/* 点击通知卡片 → 跳回源程序（QQ 专用三级回退；其余 pid 优先，无 pid 按进程名） */
$("ntList").addEventListener("click", (e) => {
  const card = e.target.closest(".nt-card");
  if (!card) return;
  const pid = +card.dataset.pid || 0;
  const proc = card.dataset.proc || "";
  const item = notifItems[+card.dataset.idx || 0];
  // 点击即视为已读（进入源应用了，卡片红点立即熄灭）；QQ/微信整类清读 + 清 wx 标志，
  // 防止只清一条卡片后 wxQq/wxWx 残留导致展开继续跳通知视图
  const itemKind = item ? ntKind(item.app) : "";
  if (item && (itemKind === "qq" || itemKind === "wechat")) {
    ntReadByKind(itemKind);
    renderNotifs();
  } else if (item && item.unread) {
    item.unread = false;
    notifUnread = notifItems.filter((i) => i.unread).length;
    ntSave();
    renderNotifs();
  }
  // 跳转：唤起源程序 → force_repaint 刷掉 DWM 重建残影 → 即时收回视图
  // 【顺序不能换】先 focus + 重绘把残影刷掉，再收回：若先收回，收回期间
  // rgn 仍是面板形状，残影会被看见（16:57 白条闭环结论）。
  // 【jumpInProgress】跳转期间失焦触发的 window blur 监听让路，否则会在
  // force_repaint 之前抢跑 collapse 并触发输入模式切换重绘 → 白边闪。
  jumpInProgress = true;
  setTimeout(() => { jumpInProgress = false; }, 1500); // 兜底
  const afterJump = () => {
    jumpInProgress = false;
    const ae = document.activeElement;
    if (ae && /INPUT|TEXTAREA/.test(ae.tagName)) ae.blur(); // 只切回 NOACTIVATE，不强绘
    if (expanded) collapse("notif-click"); // 舞台 + rgn 轮廓收回：失焦也安全播完整收回动画
  };
  const failJump = () => {
    jumpInProgress = false;
    if (expanded) collapse("notif-click-fail");
  };
  if (item && ntKind(item.app) === "qq") {
    // 与微信路径对齐：聚焦成功后 force_repaint 重绘一次（白条闭环）。
    invoke("qq_focus", { pid })
      .then(() => invoke("force_repaint").catch(() => {}))
      .then(afterJump)
      .catch(failJump);
    return;
  }
  if (item && ntKind(item.app) === "wechat") {
    invoke("wx_focus", { pid, hwnd: 0 })
      .then(() => invoke("force_repaint").catch(() => {}))
      .then(afterJump)
      .catch(failJump);
    return;
  }
  if (pid > 0) {
    invoke("focus_app", { pid }).then(afterJump).catch(failJump);
  } else if (proc) {
    invoke("focus_by_name", { name: proc }).then(afterJump).catch(failJump);
  } else {
    afterJump();
  }
});
/* 通知卡右键：标记全部已读 / 删除该条（两段式确认） */
$("ntList").addEventListener("contextmenu", (e) => {
  const card = e.target.closest(".nt-card");
  if (!card) return;
  e.preventDefault();
  const idx = +card.dataset.idx;
  const item = notifItems[idx];
  if (!item) return;
  openCtxMenu(e.clientX, e.clientY, [
    { label: "标记全部已读", fn: () => { ntMarkRead(); } },
    { label: "删除这条", danger: true, arm: "再次点击删除", fn: () => {
        notifItems.splice(idx, 1);
        notifUnread = notifItems.filter((i) => i.unread).length;
        syncImFlags();
        ntSave();
        renderNotifs();
      } },
  ], item.title || item.app || "通知");
});
listenRaw("notif://event", (ev) => {
  const payload = ev.payload || {};
  // 闸门：系统通知监听已关时，除 QQ 消息确认信号（IM 通道）外一律忽略
  if (!setOn("notifListen") && ntKind(payload.app || "") !== "qq") return;
  ntAdd(payload);
});
// 微信 / QQ 未读（shell hook 能力边界：只有有无语义，拿不到条数）。
// 各自跟踪上升沿（无→有）弹胶囊通知层（图标 2 秒 → 红点接管），互不抢占
listenRaw("wx://unread", (ev) => {
  const p = ev.payload || {};
  if (p.qq_icon) REAL_ICONS.qq = p.qq_icon;
  const wechat = !!p.wechat, qq = !!p.qq;
  if (!setOn("wxMonitor")) { shellWx = wechat; shellQq = qq; return; }
  let dirty = false;
  // ---- 微信：任务栏闪烁（隐私边界无正文）上升沿 = 新消息 ----
  if (wechat && !shellWx) {
    wxLastSrc = "wechat";
    if (p.card) {
      wxWx = true;
      ntAdd({ app: p.card.app, title: p.card.title, body: "", time: p.card.time || "", pid: p.card.pid || 0, proc: p.card.proc || "", icon: p.card.icon || "" });
    }
    dirty = true;
  }
  if (!wechat && (shellWx || wxWx)) { // 已读回归：回微信看过了 → 卡片转已读 + 红点熄灭
    wxWx = false;
    ntReadByKind("wechat");
    ntSeqSeen = ntSeq;
    const cd = $("capDot");
    if (cd && !island.classList.contains("notifying")) cd.hidden = true;
    dirty = true;
  }
  // ---- QQ：任务栏闪烁只作为候选信号（不单独弹/不亮红点），需 QQ Toast 佐证 ----
  if (qq && !shellQq) {
    qqFlashAt = Date.now();
    if (Date.now() - qqToastAt <= 5000) qqConfirm("flash+toast");
    dirty = true;
  }
  if (!qq && (shellQq || wxQq)) { // 回 QQ 看过了 → QQ 未读清零
    if (wxQq || shellQq) {
      wxQq = false;
      ntReadByKind("qq");
      ntSeqSeen = ntSeq;
      const cd = $("capDot");
      if (cd && !island.classList.contains("notifying")) cd.hidden = true;
      dirty = true;
    }
  }
  shellWx = wechat;
  shellQq = qq;
  if (dirty) renderNotifs();
});
// 未读 pill 点击 → 唤起对应应用（微信三级回退；QQ 同款三级回退）
$("wxPill").addEventListener("click", () => {
  // 点 pill = 去源应用看消息：该 IM 立即清读并收掉 pill/未读标志
  if (wxLastSrc === "qq") {
    ntReadByKind("qq");
    renderNotifs();
    invoke("qq_focus", { pid: 0 }).catch(() => {});
    return;
  }
  ntReadByKind("wechat");
  renderNotifs();
  invoke("wx_focus", { pid: 0, hwnd: 0 }).catch(() => {});
});
// 通知通道状态（授权/系统开关/单应用关闭 → 用户可读提示，不静默失败）
listenRaw("notif://channel", (ev) => {
  const s = ev.payload || {};
  const el = $("ntChannel");
  const lines = [];
  if (s.access && !String(s.access).includes("Allowed")) {
    lines.push("未获系统通知授权：设置 → 系统 → 通知 允许桌面应用");
  }
  for (const t of s.tips || []) lines.push(t);
  el.hidden = lines.length === 0;
  el.innerHTML = lines.map((t) => `· ${t}`).join("<br>");
});
$("ntClear").addEventListener("click", ntClear);

/* 测试按钮：发一条真实系统 Toast（捕获链路自测闭环） */
$("ntTest").addEventListener("click", async () => {
  const el = $("ntTest");
  try {
    await invoke("send_test_toast");
    el.textContent = "已发送，等捕获…";
  } catch (e) {
    el.textContent = "发送失败";
  }
  setTimeout(() => (el.textContent = "测试"), 3000);
});

/* ============================================================
   位置设置（天气城市 · 自动定位 / 手动搜索）
   ============================================================ */
let cfg = { mode: "manual", city: "深圳市", lat: 22.5431, lon: 114.0579, inited: false };

function locMsg(msg, err) {
  const el = $("locMsg");
  el.hidden = !msg;
  el.textContent = msg || "";
  el.classList.toggle("err", !!err);
}
function renderLocCur() {
  $("locCur").textContent = `当前：${cfg.city}（${cfg.mode === "auto" ? "自动定位" : "手动"}）`;
}
const ICO_LOC = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="var(--accent)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 21s7-6.4 7-11.5A7 7 0 0 0 5 9.5C5 14.6 12 21 12 21z"/><circle cx="12" cy="9.5" r="2.6"/></svg>';
$("wxCityIco").innerHTML = ICO_LOC;
$("wxCityWrap").addEventListener("click", () => {
  const el = $("wxLoc");
  el.hidden = !el.hidden;
  if (!el.hidden) {
    renderLocCur();
    setTimeout(() => { syncPanelSize(); reportHot(); }, 360);
  } else {
    setTimeout(() => { syncPanelSize(); reportHot(); }, 120);
  }
});

async function applyLocation(mode, city, lat, lon) {
  try { await invoke("set_location", { mode, city, lat, lon }); } catch (e) { console.warn(e); }
  cfg = { mode, city, lat, lon, inited: true };
  renderLocCur();
  loadWeather();
  setTimeout(() => { syncPanelSize(); reportHot(); }, 420);
}

async function doAutoLocate() {
  locMsg("定位中…");
  try {
    const r = await invoke("auto_locate");
    await applyLocation("auto", r.city, r.lat, r.lon);
    locMsg(`已定位：${r.city}（${r.source === "gps" ? "系统定位" : "IP 定位"}）`);
  } catch (e) {
    locMsg("定位失败，保持当前城市", true);
  }
}
$("locAuto").addEventListener("click", doAutoLocate);

async function doSearch() {
  const q = $("locQ").value.trim();
  if (!q) return;
  locMsg("搜索中…");
  try {
    const hits = await invoke("search_city", { q });
    if (!hits.length) { $("locRes").innerHTML = ""; locMsg("没有找到匹配的城市", true); return; }
    locMsg("");
    $("locRes").innerHTML = hits.map(() =>
      `<div class="loc-hit"><span class="name"></span><span class="reg"></span></div>`).join("");
    const rows = document.querySelectorAll(".loc-hit");
    hits.forEach((h, k) => {
      rows[k].querySelector(".name").textContent = h.name;
      rows[k].querySelector(".reg").textContent = [h.region, h.country].filter(Boolean).join(" · ");
      rows[k].addEventListener("click", () => {
        applyLocation("manual", h.name, h.lat, h.lon);
        locMsg(`已切换到 ${h.name}`);
        $("locQ").value = "";
        $("locRes").innerHTML = "";
      });
    });
  } catch (e) { locMsg("搜索失败，请稍后重试", true); }
}
$("locGo").addEventListener("click", doSearch);
$("locQ").addEventListener("keydown", (e) => { if (e.key === "Enter") doSearch(); });

async function initConfig() {
  try { cfg = await invoke("get_config"); } catch { }
  renderLocCur();
  // 首次启动自动定位，失败保持默认；用户手动选择后不再自动
  if (!cfg.inited) await doAutoLocate();
}

/* ============================================================
   日历 · 法定节假日 + 农历 + 选中日期日程增删
   ============================================================ */
const SCH_KEY = "inkrock.sched";
let calY = new Date().getFullYear(), calM = new Date().getMonth();
let holidays = {}; // 当前年 "MM-DD" -> {holiday, name}
const holidayCache = {}; // 年份 -> 节假日表（切年/乱序返回都按年隔离，当前年永远不被旧响应覆盖）
const holidayReq = {}; // 年份 -> 是否在请求中（防重入）
let lunarLabels = {}; // 当前月 公历日 -> 农历标签（初一显示月名）
const lunarCache = {}; // "y-m" -> 标签表（切月即时复用 + 防乱序覆盖）
const lunarReq = {}; // "y-m" -> 请求中
const ymd = (y, m, d) => `${y}-${String(m + 1).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
let selDate = ymd(calY, calM, new Date().getDate());
function schedAll() { try { return JSON.parse(localStorage.getItem(SCH_KEY)) || {}; } catch { return []; } }
/* 历史日程本地保留 7 天（老曹 2026-12-25）：早于 7 天前的日期键清理，未来日期不动；
   跨天由 schedSweep 每日复核一次，启动时也先清一遍 */
const SCH_KEEP_DAYS = 7;
let schedPurgeDay = "";
function schedPurge() {
  const m = schedAll();
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - SCH_KEEP_DAYS);
  const cutoff = ymd(d.getFullYear(), d.getMonth(), d.getDate());
  let changed = false;
  for (const k of Object.keys(m)) {
    if (/^\d{4}-\d{2}-\d{2}$/.test(k) && k < cutoff) { delete m[k]; changed = true; }
  }
  if (changed) localStorage.setItem(SCH_KEY, JSON.stringify(m));
  return changed;
}
function schedPurgeIfNewDay() {
  const now = new Date();
  const day = ymd(now.getFullYear(), now.getMonth(), now.getDate());
  if (day === schedPurgeDay) return false;
  schedPurgeDay = day;
  return schedPurge();
}
/* 日程条目归一：旧字符串 → {t, remind:-1}；新对象 {t, remind, reminded}
   remind：-1 不提醒 / 0 到期时 / N 提前 N 分钟 */
function evNorm(v) {
  return typeof v === "string" ? { t: v, remind: -1, reminded: false }
    : { t: String(v && v.t || ""), remind: Number.isFinite(v && v.remind) ? v.remind : -1, reminded: !!(v && v.reminded) };
}
/* 宽松时间解析：前缀 "14:00 评审" 或后缀 "评审 14:00" 均可 → {time, text} */
function evTime(s) {
  const str = String(s || "").trim();
  const head = str.match(/^(\d{1,2}:\d{2})\s*(.*)$/);
  if (head) return { time: head[1], text: head[2] || "(待定)" };
  const tail = str.match(/^(.*?)\s*(\d{1,2}:\d{2})$/);
  if (tail) return { time: tail[2], text: tail[1] || "(待定)" };
  return { time: "", text: str };
}
function schedSave(m) { localStorage.setItem(SCH_KEY, JSON.stringify(m)); renderCapClock(); }

async function loadHolidays(y) {
  const apply = (map) => {
    // 只在请求年份仍是当前显示年份时才落到界面：切年/快速来回翻时，
    // 迟到的旧响应只进缓存、不污染当前年（旧版在这里直接覆盖 holidays →
    // 明明在看 2026 却被 2027 的迟到响应清空/替换，表现为"节假日一会有一会没有"）
    if (calY === y) {
      holidays = map;
      renderCal();
      renderSched(); // 选中日若是节假日，日程区同步显示
      holidayEggCheck();
    }
  };
  if (holidayCache[y]) { apply(holidayCache[y]); return; }
  if (holidayReq[y]) return;
  holidayReq[y] = true;
  let map = {};
  try {
    const got = await invoke("get_holidays", { year: y });
    if (got && typeof got === "object") map = got;
  } catch (e) {
    invoke("dbg_ping", { tag: `holiday ERR ${e}` });
  }
  delete holidayReq[y];
  if (Object.keys(map).length) holidayCache[y] = map; // 空表不缓存：下次进入该年还会重试
  apply(map);
}

async function loadLunar(y, m) {
  const key = `${y}-${m}`;
  const apply = (map) => {
    // 同样只在仍是当前月时落到界面，避免旧月份响应覆盖新月份
    if (`${calY}-${calM}` === key) {
      lunarLabels = map;
      renderCal();
    }
  };
  if (lunarCache[key]) { apply(lunarCache[key]); return; }
  if (lunarReq[key]) return;
  lunarReq[key] = true;
  let map = {};
  try {
    const list = await invoke("get_lunar_month", { y, m: m + 1 });
    (list || []).forEach((item) => { if (item.label) map[item.d] = item.label; });
  } catch (e) {
    invoke("dbg_ping", { tag: `lunar ERR ${e}` });
  }
  delete lunarReq[key];
  if (Object.keys(map).length) lunarCache[key] = map; // 失败不缓存，下次可重试
  apply(map);
}

function calDstr() {
  const [y, m, d] = selDate.split("-").map((x) => +x);
  return `${m}月${d}日`;
}

/* 回到当前月 + 选中今天：每次展开面板进入日历 / 切回日历视图时调用 */
function calGotoToday() {
  const d = new Date();
  calY = d.getFullYear();
  calM = d.getMonth();
  selDate = ymd(calY, calM, d.getDate());
  holidays = holidayCache[calY] || {};
  lunarLabels = lunarCache[`${calY}-${calM}`] || {};
  clearCalMotion();
  renderCal();
  renderSched();
  loadHolidays(calY);
  loadLunar(calY, calM);
}

function renderCal() {
  const now = new Date();
  const first = new Date(calY, calM, 1);
  const pad = (first.getDay() + 6) % 7; // 周一起始
  const days = new Date(calY, calM + 1, 0).getDate();
  const prevDays = new Date(calY, calM, 0).getDate();
  const schedMap = schedAll();

  $("calTitle").textContent = `${calY}年${calM + 1}月`;
  $("calWeek").innerHTML = ["一", "二", "三", "四", "五", "六", "日"].map((d) => `<span>${d}</span>`).join("");

  let html = "";
  for (let i = pad - 1; i >= 0; i--) html += `<span class="day dim">${prevDays - i}</span>`;
  for (let d = 1; d <= days; d++) {
    const key = `${String(calM + 1).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
    const full = `${calY}-${key}`;
    const hol = holidays[key];
    const isToday = d === now.getDate() && calM === now.getMonth() && calY === now.getFullYear();
    const hasSched = (schedMap[full] || []).length > 0;
    const cls = ["day", isToday ? "today" : "", full === selDate ? "sel" : "",
      hasSched ? "mark" : "", hol ? (hol.holiday ? "hol" : "work") : ""].filter(Boolean).join(" ");
    // 角标：休（左上·绿）/ 班（右上·红）；节假日在角标下方小字
    const rest = hol && hol.holiday ? '<i class="drest">休</i>' : "";
    const workday = hol && !hol.holiday ? '<i class="dsub">班</i>' : "";
    const lunar = lunarLabels[d] ? `<em class="dl">${lunarLabels[d]}</em>` : `<em class="dl"></em>`;
    html += `<span class="${cls}" data-d="${full}" data-tip="${hol ? hol.name : ""}"><i class="dwrap"><b>${d}</b>${lunar}</i>${rest}${workday}</span>`;
  }
  const tail = (7 - ((pad + days) % 7)) % 7;
  for (let i = 1; i <= tail; i++) html += `<span class="day dim">${i}</span>`;
  $("calGrid").innerHTML = html;

  // 本月节假日聚合：连续休息日并成区间（春节等假期每天名字不同 → 归并为节日名），
  // 补班日单独列出。例：春节 15-23日 · 补班 14/28日
  const mm = String(calM + 1).padStart(2, "0");
  const monthDays = new Date(calY, calM + 1, 0).getDate();
  const restDays = [], workDays = [];
  for (let d = 1; d <= monthDays; d++) {
    const hol = holidays[`${mm}-${String(d).padStart(2, "0")}`];
    if (!hol) continue;
    if (hol.holiday) restDays.push({ d, name: hol.name || "" });
    else workDays.push(d);
  }
  const segs = [];
  if (restDays.length) {
    const runs = [];
    restDays.forEach((it) => {
      const last = runs[runs.length - 1];
      if (last && it.d === last.end + 1) { last.end = it.d; last.names.push(it.name); }
      else runs.push({ start: it.d, end: it.d, names: [it.name] });
    });
    const LUNAR_DAY = /^(初|十|廿|卅)/;
    runs.forEach((r) => {
      const names = r.names.filter((n) => n && n !== "除夕");
      const real = names.find((n) => !LUNAR_DAY.test(n));
      let nm = real || names[0] || "休";
      if (!real && r.names.some((n) => n === "除夕" || /^初[一二三]/.test(n))) nm = "春节";
      segs.push(`${nm} ${r.start === r.end ? r.start + "日" : `${r.start}-${r.end}日`}`);
    });
  }
  if (workDays.length) segs.push(`补班 ${workDays.join("/")}日`);
  $("calHolid").textContent = segs.join(" · ");
  $("calHolid").hidden = !segs.length;
}

function renderSched() {
  const list = schedAll()[selDate] || [];
  $("calAddLabel").textContent = `${calDstr()} +`;
  $("calInput").placeholder = `为 ${calDstr()} 添加日程…`;
  // 选中日的节假日名（若有；选中日与当前查看月份同年才查，防跨年串台）
  const selHol = selDate.startsWith(`${calY}-`) ? holidays[selDate.slice(5)] : null;
  const holHtml = selHol
    ? `<div class="ev ev-holiday"><time>${selHol.holiday ? "休" : "班"}</time><span></span></div>`
    : "";
  const emptyHtml = !list.length && !selHol
    ? `<div class="cl-empty">${calDstr()} 无日程 · 点日期后输入添加</div>`
    : "";
  $("calEvents").innerHTML = holHtml + list.map(() =>
    `<div class="ev"><time></time><span></span><b class="ev-del" data-tip="删除">×</b></div>`).join("") + emptyHtml;
  // 文本安全填充（先 innerHTML 再 textContent，杜绝注入）
  const rows = document.querySelectorAll("#calEvents .ev");
  let idx = 0;
  if (selHol && rows[idx]) {
    rows[idx].querySelector("span").textContent = selHol.name;
    idx++;
  }
  list.forEach((raw) => {
    if (!rows[idx]) return;
    const s = evNorm(raw);
    const p = evTime(s.t);
    rows[idx].querySelector("time").textContent = p.time || "全天";
    rows[idx].querySelector("span").textContent = p.text + (s.remind >= 0 ? " ⏰" : "");
    rows[idx].querySelector("span").dataset.tip = s.remind >= 0
      ? (s.remind === 0 ? "到期时提醒" : `提前 ${s.remind >= 1440 ? "1 天" : s.remind + " 分钟"}提醒`)
      : "";
    rows[idx].querySelector(".ev-del").dataset.k = String(idx);
    idx++;
  });
  // 删除按钮 data-k 与 list 索引对齐（dels 顺序即 list 顺序）
  document.querySelectorAll("#calEvents .ev-del").forEach((el, k) => { el.dataset.k = String(k); });
}

$("calGrid").addEventListener("click", (e) => {
  const cell = e.target.closest(".day[data-d]");
  if (!cell) return;
  selDate = cell.dataset.d;
  renderCal();
  renderSched();
});

$("calEvents").addEventListener("click", (e) => {
  const del = e.target.closest(".ev-del");
  if (!del) return;
  const m = schedAll();
  const list = m[selDate] || [];
  list.splice(+del.dataset.k, 1);
  if (list.length) m[selDate] = list; else delete m[selDate];
  schedSave(m);
  renderCal();
  renderSched();
});

/* ---- 日程提醒时机：自绘下拉（弃用原生 select——系统渲染白底直角风格） ---- */
let calRemindVal = 1; // 默认提前 1 分钟（老曹 2026-12-23）；-1 不提醒 / 0 到期时 / N 提前 N 分钟
const CAL_REMINDS = [
  [-1, "不提醒"], [0, "到期时提醒"], [1, "提前 1 分钟"], [5, "提前 5 分钟"], [15, "提前 15 分钟"],
  [30, "提前 30 分钟"], [60, "提前 1 小时"], [180, "提前 3 小时"], [1440, "提前 1 天"],
];
$("calRemindBtn").addEventListener("click", (e) => {
  const r = e.currentTarget.getBoundingClientRect();
  const items = CAL_REMINDS.map(([v, label]) => ({
    label,
    fn: () => {
      calRemindVal = v;
      $("calRemindBtn").textContent = label;
    },
  }));
  // 自定义任意分钟（不受预设档限制）
  items.push({ label: "自定义分钟…", tip: "任意提前量", fn: () => {
    showNumPrompt("提前多少分钟提醒？", (min) => {
      if (!Number.isFinite(min) || min < 0) return;
      calRemindVal = Math.round(min);
      $("calRemindBtn").textContent = `提前 ${calRemindVal} 分钟`;
    });
  } });
  openCtxMenu(r.left, r.bottom + 6, items, "提醒时机", $("calRemindBtn")); // 底部空间不足时向上弹
});

/* 通用数字输入小卡：单输入框 + 确定/取消，Esc 关闭，Enter 确定 */
function showNumPrompt(placeholder, onOk) {
  document.getElementById("numPrompt")?.remove();
  const el = document.createElement("div");
  el.id = "numPrompt";
  el.innerHTML = `<input type="number" min="0" step="1" placeholder="${placeholder}"/><button class="ok">确定</button><button class="cancel">取消</button>`;
  document.getElementById("island").appendChild(el);
  const inp = el.querySelector("input");
  inp.focus();
  const close = () => el.remove();
  const ok = () => { const v = parseFloat(inp.value); close(); onOk && onOk(v); };
  el.querySelector(".ok").addEventListener("click", ok);
  el.querySelector(".cancel").addEventListener("click", close);
  inp.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") ok();
    if (ev.key === "Escape") { ev.stopPropagation(); close(); }
  });
  setTimeout(close, 60000); // 60s 未操作自动关闭
}

$("calInput").addEventListener("keydown", (e) => {
  if (e.key !== "Enter" || !e.target.value.trim()) return;
  const m = schedAll();
  (m[selDate] = m[selDate] || []).push({
    t: e.target.value.trim(),
    remind: calRemindVal,
    reminded: false,
  });
  schedSave(m);
  e.target.value = "";
  renderCal();
  renderSched();
});

/* ============================================================
   健康提醒（喝水 / 站立）与触控板三指手势
   - 健康提醒：Rust 侧 GetLastInputInfo 检测键鼠活跃时长，到点推
     health://remind → 胶囊动画 + 静默入通知列表（不计未读、不亮红点）。
     面板展开/形变中先排队，收起后自动补播。
   - 三指手势：Rust Raw Input 线程监听精密触控板，状态走 gesture://status。
   ============================================================ */
const HEALTH_ICONS = {
  water: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3.4c3.2 4.2 5.6 7.3 5.6 10.4a5.6 5.6 0 0 1-11.2 0c0-3.1 2.4-6.2 5.6-10.4z"/><path d="M9.4 14.3a2.7 2.7 0 0 0 2 2.5"/></svg>',
  stand: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="4.7" r="2.1"/><path d="M12 7.8v6M8 10.2l4-1.6 4 1.6M9.4 20.6L12 14l2.6 6.6"/></svg>',
};
const HEALTH_TEXT = {
  water: ["喝水提醒", "该喝水了，起来喝口水吧"],
  stand: ["站立提醒", "久坐有一阵了，起来活动一下"],
};
let healthRetryTimer = null;
let healthPending = null; // 等待展示的提醒（面板展开 / 形变期间先排队）
function pushHealthCfg() {
  invoke("health_cfg", {
    water: setOn("healthWater"), stand: setOn("healthStand"),
    waterMin: Math.round(setNum("healthWaterMin", 45)), standMin: Math.round(setNum("healthStandMin", 60)),
  }).catch(() => {});
}
function pushGestureCfg() {
  invoke("gesture_cfg", { drag: setOn("gestureDrag"), copy: setOn("gestureCopy"), speed: setNum("gestureSpeed", 0.55) }).catch(() => {});
}
function renderHealthStat(p) {
  const el = $("healthStat");
  if (!el || !p) return;
  const hm = (s) => {
    s = Math.max(0, Math.floor(s || 0));
    return s >= 3600 ? `${Math.floor(s / 3600)} 小时 ${Math.floor((s % 3600) / 60)} 分` : `${Math.floor(s / 60)} 分钟`;
  };
  const rem = (s) => {
    s = Math.max(0, s || 0);
    if (s >= 60) {
      const m = Math.ceil(s / 60);
      if (m >= 60) {
        const h = Math.floor(m / 60), r = m % 60;
        return r ? `${h} 小时 ${r} 分钟后` : `${h} 小时后`;
      }
      return `${m} 分钟后`;
    }
    return `${Math.max(1, Math.ceil(s))} 秒后`;
  };
  const parts = [];
  if (p.water_rem !== undefined) parts.push(p.water_rem < 0 ? "喝水提醒已关闭" : `下次喝水：${rem(p.water_rem)}`);
  if (p.stand_rem !== undefined) parts.push(p.stand_rem < 0 ? "站立提醒已关闭" : `下次站立：${rem(p.stand_rem)}`);
  const tail = `已连续使用 ${hm(p.cont_secs)} · 累计使用 ${hm(p.total_secs)}`;
  el.textContent = `${parts.length ? parts.join(" · ") + " ｜ " : ""}${tail} · 键鼠无操作 60 秒暂停计时、满 5 分钟重新计时`;
}
function renderGestureStatus(s) {
  const el = $("gestureStat");
  if (!el || !s) return;
  // Rust 侧按实时计数生成完整诊断信息（设备/帧数/最近触点数/原始消息数）
  const msg = s.msg || (s.touchpad ? "已检测到精密触控板，三指手势就绪" : "等待触控板…");
  el.textContent = msg;
  el.style.color = s.touchpad ? "var(--green)" : (s.registered ? "var(--ink-3)" : "var(--red)");
  const row = $("sysGestureRow");
  if (row) row.hidden = !s.sys_gesture;
}
/* 关闭「微信 / QQ 未读监听」时清理存量 IM 未读态（否则 wxWx/wxQq 残留会把红点一直挂住） */
function clearImUnread() {
  wxWx = false; wxQq = false;
  ntReadByKind("wechat");
  ntReadByKind("qq");
  notifUnread = notifItems.filter((i) => i.unread).length;
  ntSeqSeen = ntSeq; // 看过即清：红点语义与 IM 未读态同步熄灭
  renderNotifs();
  const cd = $("capDot");
  if (cd && !island.classList.contains("notifying")) cd.hidden = true;
}
function healthShowReminder(kind, preview) {
  const [title, body] = HEALTH_TEXT[kind] || HEALTH_TEXT.water;
  // 面板展开或形变中胶囊不可见：排队，待收起后自动补播
  if (expanded || morphBusy) { healthPending = { kind, preview }; scheduleHealthRetry(); return; }
  if (!preview) ntInsert({ app: "健康提醒", title, body, time: nowHm(), icon: "" }, false); // 静默入表：无红点
  capsuleNotify("健康提醒", body, { cls: "health", ico: HEALTH_ICONS[kind] || HEALTH_ICONS.water, bypassDnd: !!preview });
}
function scheduleHealthRetry() {
  if (healthRetryTimer) return;
  let tries = 0;
  healthRetryTimer = setInterval(() => {
    tries++;
    if (!healthPending || tries > 150) { // 最多等 60 秒
      clearInterval(healthRetryTimer); healthRetryTimer = null;
      if (tries > 150) healthPending = null;
      return;
    }
    if (expanded || morphBusy) return;
    const p = healthPending; healthPending = null;
    clearInterval(healthRetryTimer); healthRetryTimer = null;
    healthShowReminder(p.kind, p.preview);
  }, 400);
}
listenRaw("health://remind", (ev) => {
  const p = ev.payload || {};
  const kind = p.kind === "stand" ? "stand" : "water";
  // 开关关闭时忽略（防止配置刚下发时的尾包）
  if (kind === "water" && !setOn("healthWater")) return;
  if (kind === "stand" && !setOn("healthStand")) return;
  healthShowReminder(kind, false);
});
listenRaw("health://tick", (ev) => renderHealthStat(ev.payload || {}));

/* ============ 日程到点提醒：每 20s 扫描，到点提醒（reminded 防重复） ============
   两通道：面板展开中 → 跳日历视图高亮该日程（内容直接可见）；胶囊态 →
   sched-alert 持续 1 分钟提醒态（铃铛摇摆 + 呼吸描边，hover/点击进日历）。
   旧实现直接 capsuleNotify 2s 一闪即逝，且 expanded 时被静默吞掉
   ——“到期提醒没有内容”的两个来源，均已根治。 */
const SCHED_BELL = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M18 16.2v-4.6a6 6 0 1 0-12 0v4.6l-1.7 2.4h15.4z"/><path d="M9.9 21.2a2.2 2.2 0 0 0 4.2 0"/></svg>';
let schedUntil = 0; // 日程提醒持续到此刻（0=无提醒进行中）
let schedText = "";
/* 提示音（设置页「提示音」开关）：通知=双音玻璃钟，提醒（日程/健康）=三音上行钟 */
function chime(kind) {
  if (!setOn("soundOn")) return;
  invoke("play_sound", { kind: kind === "remind" ? "remind" : "notify" }).catch(() => {});
}
function schedAlert(txt) {
  schedText = txt;
  schedUntil = Date.now() + 60000; // 持续 1 分钟（老曹 2026-12-23：由 2 分钟改为 1 分钟）
  chime("remind");
  invoke("dbg_ping", { tag: "sched-alert: " + txt });
  if (expanded) {
    // 面板已在屏上：直达日历视图 + 该日程行闪烁（提醒内容直接可见）
    if (VIEWS[viewIdx] && VIEWS[viewIdx].key !== "calendar") showView(1);
    flashSchedRow(txt);
    return;
  }
  if (island.classList.contains("nav")) { schedCapsuleOn(txt); return; } // 小白条态：横线淡出直接展示胶囊提醒（homeMode 记忆保留，熄灭后回横线）
  schedCapsuleOn(txt);
}
/* 胶囊提醒态：通知层显示（铃铛+日程文案），sched-alert 呼吸动画，1 分钟自熄。
   小白条态：先退出横线显胶囊（记忆保留），提醒态结束时回横线 */
function schedCapsuleOn(txt) {
  if (expanded || morphBusy) { setTimeout(() => { if (!expanded && !morphBusy) schedCapsuleOn(txt); }, 420); return; }
  // 来源判断：展示胶囊期间 nav 类已摘除，仅看 classList 会把「上一轮通知/提醒收回
  // 途中来了新通知」误判为非横条来源而不回横条 → 以 homeMode 记忆为准
  const fromNav = !expanded && (island.classList.contains("nav") || homeMode === "nav");
  if (fromNav) island.classList.remove("nav");
  const ico = $("capNoteIco");
  ico.className = "nt-pic todo";
  ico.innerHTML = SCHED_BELL;
  $("capNoteText").textContent = txt;
  const capsule = $("capsule");
  capDefaultW = capsuleWidthAuto() || capsule.offsetWidth || capDefaultW; // 现测（含红点/音浪占位）
  capsule.style.width = capDefaultW + "px";
  // 离屏测宽（与 capsuleNotify 同法）
  let targetW = capDefaultW;
  try {
    const probe = document.createElement("div");
    probe.className = "cap-note";
    probe.style.cssText = "position:fixed;left:-9999px;top:0;visibility:hidden;pointer-events:none;inset:auto";
    probe.appendChild(ico.cloneNode(true));
    const t = document.createElement("span");
    t.className = "cap-note-text";
    t.textContent = txt;
    probe.appendChild(t);
    document.body.appendChild(probe);
    targetW = Math.round(probe.getBoundingClientRect().width + 20);
    probe.remove();
  } catch { }
  targetW = Math.max(capDefaultW, Math.min(targetW, 320));
  island.classList.remove("notifying", "sched-alert");
  void island.offsetWidth;
  island.classList.add("notifying", "sched-alert");
  // 与 capsuleNotify 同口径：DOM 宽度一步到位（notifying 态 CSS 禁 width 过渡），
  // 轮廓由 rgn 单独驱动
  capsule.style.width = targetW + "px";
  const capH = capsule.offsetHeight || 30;
  const capY = capsule.offsetTop;
  stageOn();
  animRgn({ x: Math.round(((window.innerWidth - targetW) / 2) * 10) / 10, y: capY, w: targetW, h: capH }, capH / 2, 360, EASE_NOTIFY);
  hotLockUntil = Math.max(hotLockUntil, Date.now() + 460);
  setTimeout(() => {
    if (!expanded && !morphBusy) island.classList.remove("stageon");
    if (Date.now() >= hotLockUntil) { hotLockUntil = 0; reportHot(); }
  }, 480);
  // 1 分钟自动熄灭
  if (schedCapTimer) clearTimeout(schedCapTimer);
  schedCapTimer = setTimeout(schedOff, schedUntil - Date.now());
}
let schedCapTimer = null;
function capsuleWidthAuto() { const c = $("capsule"); const w0 = c.style.width; c.style.width = ""; const w = c.offsetWidth; c.style.width = w0; return w; }
/* 日程提醒熄灭：普通胶囊 → rgn 收窄回默认胶囊（红点/时间淡入）；
   小横条用户（homeMode==="nav"）→ 深色壳直接收成横条，落地同帧无过渡亮出横线
   （与 capsuleNotify 同一处理，避免「先缩胶囊再淡出消失」的不流畅切换） */
function schedOff() {
  schedUntil = 0;
  if (schedCapTimer) { clearTimeout(schedCapTimer); schedCapTimer = null; }
  island.classList.remove("sched-alert");
  const backNav = homeMode === "nav" && !expanded;
  if (!island.classList.contains("notifying")) {
    renderNotifs();
    if (backNav && !island.classList.contains("nav") && !morphBusy) {
      landNavInstant();
      navUnreadSync();
      navBarRgnReport();
    }
    return;
  }
  island.classList.remove("notifying");
  island.classList.add("capshrink");
  // 与 capsuleNotify 同口径：先解除宽度锁定回 auto、让红点态落定，再按终态宽收窄
  $("capsule").style.width = "";
  renderNotifs();
  const SHRINK_MS = 340;
  if (backNav) {
    // 与 capsuleNotify 回横条同口径：起点即切横条壳，clip-path 收窄全程纯色无拼缝
    const nb = navBarRectCss();
    island.classList.remove("capshrink");
    landNavInstant();
    island.classList.add("navmorph");
    stageOn();
    animRgn(nb, 0, SHRINK_MS, EASE_IOS);
    hotLockUntil = Math.max(hotLockUntil, Date.now() + SHRINK_MS + 80);
    setTimeout(() => {
      if (expanded || homeMode !== "nav" || island.classList.contains("notifying")) {
        $("capsule").style.width = "";
        island.classList.remove("capshrink", "stageon", "navmorph");
        if (!expanded && !morphBusy) { hotLockUntil = 0; reportHotCapsuleLayout(); }
        return;
      }
      $("capsule").style.width = "";
      island.classList.remove("capshrink", "stageon", "navmorph");
      invoke("nav_flush", { on: true });
      invoke("dbg_ping", { tag: "sched-back-to-bar" });
      navUnreadSync();
      navBarRgnReport();
      morphBusy = false;
      hotLockUntil = 0;
    }, SHRINK_MS + 34);
    return;
  }
  const backW = $("capsule").offsetWidth || capDefaultW;
  capDefaultW = backW;
  $("capsule").style.width = backW + "px";
  stageOn();
  const backH = $("capsule").offsetHeight || 30;
  const backY = $("capsule").offsetTop;
  animRgn({ x: Math.round(((window.innerWidth - backW) / 2) * 10) / 10, y: backY, w: backW, h: backH }, backH / 2, SHRINK_MS, EASE_IOS);
  hotLockUntil = Math.max(hotLockUntil, Date.now() + SHRINK_MS + 80);
  setTimeout(() => {
    $("capsule").style.width = "";
    island.classList.remove("capshrink");
    if (!expanded && !morphBusy) {
      island.classList.remove("stageon");
      hotLockUntil = 0;
      reportHot();
    }
  }, SHRINK_MS + 40);
}
/* 面板内日程行闪烁（提醒定位到具体条目） */
function flashSchedRow(txt) {
  const key = txt.replace(/ \(\d{1,2}:\d{2}\)$/, "").slice(0, 12);
  document.querySelectorAll("#calEvents .ev").forEach((row) => {
    const s = row.querySelector("span");
    if (s && s.textContent.includes(key)) {
      row.style.transition = "box-shadow .4s, background .4s";
      row.style.boxShadow = "inset 0 0 0 1.5px rgba(247,185,85,.9)";
      row.style.background = "rgba(247,185,85,.10)";
      setTimeout(() => { row.style.boxShadow = ""; row.style.background = ""; }, 6000);
    }
  });
}
function schedSweep() {
  if (schedPurgeIfNewDay()) { renderCal(); renderSched(); } // 跨天清理 7 天前历史日程
  const m = schedAll();
  const now = Date.now();
  let changed = false;
  let touched = false;
  for (const [date, rawList] of Object.entries(m)) {
    const list = (rawList || []).map(evNorm);
    for (let i = 0; i < list.length; i++) {
      const s = list[i];
      if (s.reminded || !(s.remind >= 0)) continue;
      const p = evTime(s.t);
      // 无时间前缀的日程按当天 09:00 为准；跨过去日期未触发的也补提醒一次
      const due = new Date(`${date}T${p.time || "09:00"}:00`).getTime();
      if (Number.isFinite(due) && now >= due - s.remind * 60000) {
        list[i].reminded = true;
        changed = true;
        const txt = (p.text || s.t).slice(0, 18) + (p.time ? ` (${p.time})` : "");
        schedAlert(txt);
      }
    }
    if (changed) m[date] = list;
    touched = touched || (rawList || []).length > 0;
  }
  if (changed) schedSave(m);
  else if (touched) renderSched(); // 刷新 ⏰ 等标记态
}
setInterval(schedSweep, 20000);

// 选中日期变化时刷新日程（含节假日名）

/* 翻月动画：direction dir=+1 下月（新内容自右滑入、旧月向左滑出淡去），-1 上月反向。
   旧月网格克隆成绝对定位幽灵层（.cal-ghost，位于 .cal-stage 原位）做滑出淡出，新网格/标题
   同时反向滑入；只用 opacity + translateX（合成器属性，无高度/布局形变）。连翻时上一轮
   立即取消清理；prefers-reduced-motion 直接跳过。 */
let calMotion = null;
function clearCalMotion() {
  const m = calMotion;
  if (!m) return;
  calMotion = null;
  for (const a of [m.aGhost, m.aGrid, m.aTitle, m.aHolid]) { if (a) { try { a.cancel(); } catch { } } }
  if (m.ghost && m.ghost.parentNode) m.ghost.parentNode.removeChild(m.ghost);
}
function animateCalShift(dir, prevGridHtml) {
  clearCalMotion();
  if (reduceMotion()) return;
  const grid = $("calGrid"), stage = $("calStage"), title = $("calTitle"), holid = $("calHolid");
  if (!grid || !stage) return;
  const easeOut = "cubic-bezier(.4, 0, .6, 1)";
  const easeIn = "cubic-bezier(.22, .8, .25, 1)";
  const dist = 22;
  let ghost = null, aGhost = null;
  if (prevGridHtml) {
    ghost = document.createElement("div");
    ghost.className = "cal-grid cal-ghost";
    ghost.setAttribute("aria-hidden", "true");
    ghost.innerHTML = prevGridHtml;
    stage.appendChild(ghost);
    aGhost = ghost.animate(
      [{ opacity: 1, transform: "translateX(0px)" }, { opacity: 0, transform: `translateX(${-dir * dist}px)` }],
      { duration: 150, easing: easeOut, fill: "forwards" }
    );
  }
  const aGrid = grid.animate(
    [{ opacity: 0, transform: `translateX(${dir * dist}px)` }, { opacity: 1, transform: "translateX(0px)" }],
    { duration: 250, delay: 45, easing: easeIn, fill: "backwards" }
  );
  const aTitle = title ? title.animate(
    [{ opacity: 0, transform: `translateX(${dir * 10}px)` }, { opacity: 1, transform: "translateX(0px)" }],
    { duration: 230, easing: easeIn }
  ) : null;
  const aHolid = holid && !holid.hidden ? holid.animate(
    [{ opacity: 0, transform: `translateY(${dir * 4}px)` }, { opacity: 1, transform: "translateY(0px)" }],
    { duration: 230, easing: easeIn }
  ) : null;
  const m = { ghost, aGhost, aGrid, aTitle, aHolid };
  calMotion = m;
  if (aGhost) aGhost.onfinish = () => { if (calMotion === m) { if (ghost && ghost.parentNode) ghost.parentNode.removeChild(ghost); try { aGhost.cancel(); } catch { } } };
  // 结束即 cancel：fill:backwards/forwards 的已结束动画会持续压住 opacity/transform（同 showView 教训）
  aGrid.onfinish = () => {
    if (calMotion !== m) return;
    calMotion = null;
    for (const a of [aGrid, aTitle, aHolid, aGhost]) { if (a) { try { a.cancel(); } catch { } } }
    if (ghost && ghost.parentNode) ghost.parentNode.removeChild(ghost);
  };
}

function calShiftMonth(dir) {
  const prevGridHtml = $("calGrid").innerHTML; // 旧月网格（动画幽灵层用），须在 renderCal 覆盖前取
  calM += dir;
  if (calM < 0) { calM = 11; calY--; }
  if (calM > 11) { calM = 0; calY++; }
  // 先同步取缓存（该年节假日 / 该月农历），没有则先空着等异步回来 ——
  // 绝不拿上一月/上一年的残留数据去渲染新月份
  holidays = holidayCache[calY] || {};
  lunarLabels = lunarCache[`${calY}-${calM}`] || {};
  renderCal();
  renderSched();
  loadHolidays(calY);
  loadLunar(calY, calM);
  animateCalShift(dir, prevGridHtml);
}

document.querySelectorAll(".cal-nav b").forEach((b) =>
  b.addEventListener("click", () => calShiftMonth(+b.dataset.m)));

/* 日历页滚轮换月：向上 = 上一月，向下 = 下一月。
   · 视图内容超高（有滚动条）时先正常滚动，滚到顶/底再翻月，不抢滚动；
   · 260ms 节流：触控板惯性滚动一次滑动不会连翻好几个月。 */
let calWheelLock = 0;
$("v-calendar").addEventListener("wheel", (e) => {
  if (!expanded) return;
  const view = e.currentTarget;
  const scrollable = view.scrollHeight > view.clientHeight + 2;
  if (scrollable) {
    if (e.deltaY > 0 && view.scrollTop + view.clientHeight < view.scrollHeight - 1) return;
    if (e.deltaY < 0 && view.scrollTop > 0) return;
  }
  e.preventDefault();
  const dy = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
  if (Math.abs(dy) < 4) return;
  const now = Date.now();
  if (now < calWheelLock) return;
  calWheelLock = now + 260;
  calShiftMonth(dy > 0 ? 1 : -1);
}, { passive: false });

/* ev-del 按钮注入（renderSched 之后绑定用事件委托，元素在 HTML 里拼好） */

/* ============================================================
   键盘输入模式：窗口带 WS_EX_NOACTIVATE（点击不抢焦点），
   但输入框需要真实键盘焦点——focus 时临时激活窗口，blur 后恢复。
   否则待办/日历/城市输入全部进不了字（本 bug 的根因）。
   ============================================================ */
[$("calInput"), $("locQ")].forEach((el) => {
  // 【2026-12-22】focus → set_input_mode(true)：Rust 侧摘 NOACTIVATE + 前置窗口并
  // 立即/延迟 flush 重绘，刷掉 DWM 给激活窗口补画的浅蓝标题栏残影（顶角白色镶边）。
  el.addEventListener("focus", () => invoke("set_input_mode", { on: true }).catch(() => {}));
  el.addEventListener("blur", () => invoke("set_input_mode", { on: false }).catch(() => {}));
});

/* 点击通知卡片跳转期间：源程序抢前台会让岛窗口失焦触发下面的 blur 监听，
   若此时立即收回，会在 focus/force_repaint 之前抢跑（白条残影回归）。跳转
   流程自己负责 afterJump 收回，blur 侧见到此标志直接让路。 */
let jumpInProgress = false;

/* 窗口失焦（点到别的程序/桌面）：
   Chromium 在窗口失去激活时【不会】给当前焦点元素派发 blur，activeElement
   仍是输入框 → armIdle 与 Rust force-collapse 的"输入框聚焦不收起"守卫
   永远 hold，1) set_input_mode 摘掉 NOACTIVATE 后一直没机会挂回；
   2) 日历视图点过输入框后再点程序外就再也收不回来。
   这里在 window blur 时主动 blur 输入框（只切回 NOACTIVATE，不重绘）并
   即时收回面板（无过渡、同帧缩 rgn，避免收回期露后窗）。 */
window.addEventListener("blur", () => {
  if (jumpInProgress) return;
  if (hotkeyRec) { stopHotkeyRec(); setWxHotkeyLabel(wxHotkeyCur); }
  const ae = document.activeElement;
  const inInput = ae && /INPUT|TEXTAREA/.test(ae.tagName);
  if (inInput) ae.blur();
  if (expanded) collapse(inInput ? "winblur-input" : "winblur");
});

/* ============================================================
   时钟 + 启动
   ============================================================ */
/* 图标内联 SVG：音频控制键三枚（prev/next/toggle）+ 音量三键 */
$("auPrev").innerHTML = AU_PREV;
$("auNext").innerHTML = AU_NEXT;
$("auToggle").innerHTML = AU_PLAY;
$("auVolDown").innerHTML = AU_VOLDOWN;
$("auMute").innerHTML = AU_MUTE;
$("auVolUp").innerHTML = AU_VOLUP;

/* ---------- 快捷便签 / 置顶备忘（与剪贴板历史打通）---------- */
const NOTE_KEY = "inkrock.notes";
let notes = [];
try { const a = JSON.parse(localStorage.getItem(NOTE_KEY) || "[]"); if (Array.isArray(a)) notes = a.slice(0, 30); } catch { }
function noteSave() { localStorage.setItem(NOTE_KEY, JSON.stringify(notes)); }
function notePinned() { return notes.find((n) => n.pinned) || null; }
const NOTE_PIN = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 3.5h6l-.7 5.2 2.7 2.6v1.7H7v-1.7l2.7-2.6z"/><path d="M12 13v7.5"/></svg>';
const NOTE_COPY = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="8.5" y="8.5" width="11" height="11" rx="2.2"/><path d="M15.5 8.5V6.7A2.2 2.2 0 0 0 13.3 4.5H6.7A2.2 2.2 0 0 0 4.5 6.7v6.6a2.2 2.2 0 0 0 2.2 2.2h1.8"/></svg>';
const NOTE_DEL = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 7h15M9 7V5.2A1.2 1.2 0 0 1 10.2 4h3.6A1.2 1.2 0 0 1 15 5.2V7M6.5 7l.8 11.4A1.6 1.6 0 0 0 8.9 20h6.2a1.6 1.6 0 0 0 1.6-1.6L17.5 7"/></svg>';
function noteAdd(text) {
  text = String(text || "").trim();
  if (!text) return;
  notes.unshift({ id: Date.now() + Math.random(), text, time: new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" }), pinned: false });
  if (notes.length > 30) notes.length = 30;
  noteSave(); renderNotes(); renderCapClock();
}
function renderNotes() {
  const box = $("noteList"), cnt = $("noteCount");
  if (!box) return;
  if (cnt) cnt.textContent = `${notes.length} 条`;
  if (!notes.length) { box.innerHTML = `<div class="cl-empty">暂无便签 · 记一条 or 从剪贴板粘贴</div>`; return; }
  const sorted = [...notes].sort((a, b) => (b.pinned ? 1 : 0) - (a.pinned ? 1 : 0));
  box.innerHTML = sorted.map((n) => `<div class="note-list-item ${n.pinned ? "pinned" : ""}" data-id="${n.id}">
      <div class="note-body"><div class="note-txt"></div><span class="note-time">${n.pinned ? "已置顶 · " : ""}${n.time}</span></div>
      <button type="button" class="note-act ${n.pinned ? "on" : ""}" data-act="pin" data-tip="${n.pinned ? "取消置顶" : "置顶到胶囊"}">${NOTE_PIN}</button>
      <button type="button" class="note-act" data-act="copy" data-tip="复制">${NOTE_COPY}</button>
      <button type="button" class="note-act" data-act="del" data-tip="删除">${NOTE_DEL}</button>
    </div>`).join("");
  box.querySelectorAll(".note-list-item").forEach((el) => {
    const n = notes.find((x) => String(x.id) === el.dataset.id);
    if (!n) return;
    el.querySelector(".note-txt").textContent = n.text;
  });
}
boxNoteEvents();
function boxNoteEvents() {
  const input = $("noteInput");
  if (input) input.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); noteAdd(input.value); input.value = ""; }
  });
  $("noteAdd")?.addEventListener("click", () => { noteAdd(input?.value); if (input) input.value = ""; });
  $("notePaste")?.addEventListener("click", async () => {
    try {
      const txt = await navigator.clipboard.readText();
      if (txt) { noteAdd(txt); if (input) input.value = ""; }
    } catch { if (input) { input.focus(); input.placeholder = "请手动粘贴（Ctrl+V）…"; } }
  });
  $("noteList")?.addEventListener("click", async (e) => {
    const btn = e.target.closest(".note-act");
    if (!btn) return;
    const item = btn.closest(".note-list-item");
    const n = notes.find((x) => String(x.id) === item?.dataset.id);
    if (!n) return;
    const act = btn.dataset.act;
    if (act === "pin") {
      const turnOff = n.pinned;
      notes.forEach((x) => { x.pinned = false; });
      if (!turnOff) n.pinned = true;
      noteSave(); renderNotes(); renderCapClock();
    } else if (act === "copy") {
      try { await navigator.clipboard.writeText(n.text); btn.classList.add("on"); setTimeout(() => btn.classList.remove("on"), 500); } catch { }
    } else if (act === "del") {
      notes = notes.filter((x) => x.id !== n.id);
      noteSave(); renderNotes(); renderCapClock();
    }
  });
  renderNotes();
}

/* ---------- 番茄钟 / 倒计时（iOS 计时器风格）---------- */
const POMO_KEY = "inkrock.pomodoro";
const POMO_MODES = { focus: { name: "专注", min: () => +setNum("pomodoroMin", 25) }, short: { name: "短休", min: () => +setNum("pomodoroShort", 5) }, long: { name: "长休", min: () => +setNum("pomodoroLong", 15) } };
const POMO_CIRC = 2 * Math.PI * 86;
let pomo = { mode: "focus", left: 25 * 60, endAt: 0, running: false, done: 0, day: "" };
try {
  const saved = JSON.parse(localStorage.getItem(POMO_KEY) || "{}");
  if (saved.day === new Date().toDateString()) pomo.done = +saved.done || 0;
} catch { }
function pomoSave() { localStorage.setItem(POMO_KEY, JSON.stringify({ day: new Date().toDateString(), done: pomo.done })); }
function pomoTotal() { return (POMO_MODES[pomo.mode] ? POMO_MODES[pomo.mode].min() : 25) * 60; }
function pomoFmt(s) { s = Math.max(0, Math.ceil(s)); return String(Math.floor(s / 60)).padStart(2, "0") + ":" + String(s % 60).padStart(2, "0"); }
function pomoRender() {
  const view = $("v-timer");
  if (!view) return;
  view.dataset.mode = pomo.mode;
  const total = pomoTotal();
  const left = pomo.running ? Math.max(0, (pomo.endAt - Date.now()) / 1000) : pomo.left;
  const t = $("pomoTime"), sub = $("pomoSub"), arc = $("pomoArc"), go = $("pomoGo");
  if (t) t.textContent = pomoFmt(left);
  if (sub) sub.textContent = pomo.running ? "计时中 · 点击暂停" : (left < total - 1 ? "已暂停" : "准备开始");
  if (arc) arc.style.strokeDashoffset = (POMO_CIRC * (1 - Math.max(0, Math.min(1, left / total)))).toFixed(2);
  if (go) go.textContent = pomo.running ? "暂停" : (left < total - 1 ? "继续" : "开始");
  const foot = $("pomoDone"), cyc = $("pomoCycle");
  if (foot) foot.textContent = `今日完成 ${pomo.done} 次`;
  if (cyc) cyc.textContent = `${POMO_MODES[pomo.mode].name} ${Math.round(total / 60)} 分钟`;
  document.querySelectorAll("#pomoSeg .pomo-tab").forEach((b) => b.classList.toggle("on", b.dataset.mode === pomo.mode));
}
function pomoTick() {
  if (!pomo.running) return;
  const left = (pomo.endAt - Date.now()) / 1000;
  if (left <= 0) { pomoFinish(); return; }
  pomo.left = left;
  pomoRender();
  if (capOn("capPomodoro")) renderCapClock();
}
function pomoToggle() {
  if (pomo.running) {
    pomo.left = Math.max(0, (pomo.endAt - Date.now()) / 1000);
    pomo.running = false; pomo.endAt = 0;
  } else {
    if (pomo.left <= 0) pomo.left = pomoTotal();
    pomo.endAt = Date.now() + pomo.left * 1000;
    pomo.running = true;
  }
  pomoRender(); renderCapClock();
  invoke("dbg_ping", { tag: `pomo ${pomo.running ? "start" : "pause"} ${pomo.mode}` });
}
function pomoSetMode(mode, reset = false) {
  if (!POMO_MODES[mode]) return;
  pomo.mode = mode; pomo.running = false; pomo.endAt = 0;
  if (reset || pomo.left > pomoTotal()) pomo.left = pomoTotal();
  pomoRender(); renderCapClock();
}
function pomoFinish() {
  pomo.running = false; pomo.endAt = 0;
  const wasFocus = pomo.mode === "focus";
  if (wasFocus) { pomo.done++; pomoSave(); }
  chime("remind");
  const msg = wasFocus ? "专注完成，休息一下" : "休息结束，继续专注";
  ntInsert({ app: "番茄钟", title: msg, body: "", time: Date.now() }, false); // 不计未读红点
  if (setOn("notifyPopup")) capsuleNotify("番茄钟", msg, { cls: "todo", bypassDnd: true });
  if (setOn("pomodoroAuto")) pomoSetMode(wasFocus ? (pomo.done % 4 === 0 ? "long" : "short") : "focus", true);
  else { pomo.left = pomoTotal(); pomoRender(); }
  renderCapClock();
  invoke("dbg_ping", { tag: "pomo finish " + msg });
}
$("pomoGo")?.addEventListener("click", pomoToggle);
$("pomoReset")?.addEventListener("click", () => pomoSetMode(pomo.mode, true));
document.querySelectorAll("#pomoSeg .pomo-tab").forEach((b) => b.addEventListener("click", () => pomoSetMode(b.dataset.mode, true)));
setInterval(pomoTick, 250);
pomoRender();

/* ---------- 胶囊待机层内容（设置·待机显示：时间 / 日期 / 天气 / 灵动的眼睛）----------
   老曹 2026-12-23：默认什么都不显示（空胶囊只承担未读 / 隐私 / 播放指示）；
   设置里可按需开启 时间 / 日期 / 天气 / 灵动的眼睛（眼睛开启时独占待机层）。
   · 任一开启 → 胶囊回到「内容 + 图标组（带角点）」布局（移除 #capsule.capbare）；
   · 全部关闭 → 空模式（#capsule.capbare，85×30）：左 = 应用图标 / 占用图标 / 封面，右 = 6 柱音浪 + 红点 / 橙点。
   弹层/提醒/形变逻辑不变。 */
const CAP_WEEK = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
let wxNow = null;   // { temp, code } ← loadWeather
let capClockKey = "";
let clockTimer = 0;
const capOn = (k) => settings[k] === true; // 缺省 false：待机显示默认全关
function capIdleOn() { return capOn("capTime") || capOn("capDate") || capOn("capWeather") || capOn("capEyes") || (capOn("capPomodoro") && pomo.running) || (capOn("capNote") && notePinned()); }
/* 灵动的眼睛（待机显示可选）：两只实心眼白 + 可移动瞳孔。
   瞳孔水平/垂直偏移由 --px / --py 驱动（CSS px 数值）：跟随全局光标 · 靠近睁大 · 18s 不动半闭打盹 */
const CAP_EYES_HTML = `<span class="ct-eyes" aria-hidden="true"><span class="ct-eye"><span class="ct-pupil"></span></span><span class="ct-eye"><span class="ct-pupil"></span></span></span>`;
const EYE_IDLE_MS = 18000; // 光标静止多久打盹
let eyeCur = { x: 0, y: 0, has: false, at: 0, raf: 0 };
function eyeEl() { return document.querySelector("#capTime .ct-eyes"); }
function paintEyes() {
  eyeCur.raf = 0;
  const box = eyeEl();
  if (!box || !eyeCur.has) return;
  const r = box.getBoundingClientRect();
  if (!r.width) return;
  const dist = Math.hypot(eyeCur.x - (r.left + r.width / 2), eyeCur.y - (r.top + r.height / 2));
  const k = Math.min(1, dist / 150);          // 越远越满偏，≤150px 内线性
  const ux = dist > 0.01 ? (eyeCur.x - (r.left + r.width / 2)) / dist : 0;
  const uy = dist > 0.01 ? (eyeCur.y - (r.top + r.height / 2)) / dist : 0;
  box.style.setProperty("--px", (ux * k * 2.3).toFixed(2));
  box.style.setProperty("--py", (uy * k * 2.9).toFixed(2));
  const near = dist < 120;                    // 鼠标凑近：眼睛睁大盯住
  box.classList.toggle("near", near);
  box.classList.toggle("sleepy", !near && Date.now() - eyeCur.at > EYE_IDLE_MS);
}
function eyeKick() { if (!eyeCur.raf) eyeCur.raf = requestAnimationFrame(paintEyes); }
listenRaw("cursor://pos", (ev) => {
  const p = ev && ev.payload;
  if (!p || p.length < 2) return;
  const dpr = window.devicePixelRatio || 1;
  eyeCur.x = p[0] / dpr; eyeCur.y = p[1] / dpr; eyeCur.has = true; eyeCur.at = Date.now();
  eyeKick();
});
setInterval(() => {
  const box = eyeEl();
  if (box && Date.now() - eyeCur.at > EYE_IDLE_MS) box.classList.add("sleepy");
}, 1500);
function capWxAux() {
  return wxNow && Number.isFinite(+wxNow.temp)
    ? `<span class="ct-aux"><span class="ct-wx">${wxIcon(wxNow.code)}</span><b>${Math.round(wxNow.temp)}°</b></span>`
    : `<span class="ct-aux"><b>--°</b></span>`;
}
/* 空模式右侧指示点（红点=未读 / 橙点=隐私占用）：与左侧图标组显隐同步（#capDot / #capPriv 为真源） */
function syncCapSigs() {
  const box = $("capSig"), su = $("sigUnread"), sp = $("sigPriv"), cd = $("capDot"), pv = $("capPriv");
  if (!box || !su || !sp || !cd || !pv) return;
  const hasU = !cd.hidden && cd.children.length > 0;
  const hasP = !pv.hidden && pv.children.length > 0;
  const ch = su.hidden !== !hasU || sp.hidden !== !hasP || box.hidden !== !(hasU || hasP);
  su.hidden = !hasU;
  sp.hidden = !hasP;
  box.hidden = !(hasU || hasP);
  // 空模式下点阵显隐改变胶囊宽度 → 重报热区（非空模式点不显示，宽度由图标组角点表达）
  if (ch) { const capEl = $("capsule"); if (capEl && capEl.classList.contains("capbare")) syncCapsuleLayoutIfIdle(); }
}
let capBareLast = null;
function renderCapClock() {
  const el = $("capTime");
  if (!el) return;
  const now = Date.now();
  const t = new Date(now);
  const hh = String(t.getHours()).padStart(2, "0");
  const mm = String(t.getMinutes()).padStart(2, "0");
  const md = `${t.getMonth() + 1}月${t.getDate()}日 ${CAP_WEEK[t.getDay()]}`;
  const bare = !capIdleOn();
  const capEl = $("capsule");
  if (capEl) capEl.classList.toggle("capbare", bare);
  if (capBareLast !== bare) { capBareLast = bare; renderCapIndicators(); } // 空模式↔待机内容：图标槽位上限变更需重排
  let key = "bare", html = "", plainText = null;
  if (capOn("capEyes")) {
    html = CAP_EYES_HTML;
    key = "eyes";
  } else if (capOn("capPomodoro") && pomo.running) {
    const txt = pomoFmt((pomo.endAt - Date.now()) / 1000);
    html = `<span class="ct-pomo">${txt}</span>`;
    key = "pomo" + txt;
  } else if (capOn("capNote") && notePinned()) {
    const txt = notePinned().text.slice(0, 8);
    html = `<span class="ct-note"></span>`;
    key = "note" + txt;
    plainText = txt;
  } else if (!bare) {
    const h = [], k = [];
    if (capOn("capTime")) { h.push(`<span class="ct-main ct-clock">${hh}:${mm}</span>`); k.push(`t${hh}${mm}`); }
    if (capOn("capDate")) { h.push(`<span class="ct-main">${md}</span>`); k.push(`d${md}`); }
    if (capOn("capWeather")) { h.push(capWxAux()); k.push(`w${wxNow ? Math.round(wxNow.temp) + "|" + wxNow.code : ""}`); }
    html = h.join(""); key = k.join("|");
  }
  el.hidden = bare;
  syncCapSigs();
  if (key === capClockKey) return;
  capClockKey = key;
  el.innerHTML = html;
  if (plainText !== null && el.firstElementChild) el.firstElementChild.textContent = plainText;
  if (key === "eyes") { eyeCur.at = Date.now(); eyeKick(); } // 刚进眼睛态先精神，不立刻犯困
  syncCapIdleWidth();
}
/* 默认层内容宽度变化（切换方案 / 跨月出两位数 / 日程文案变化）→ 空闲态重报胶囊热区 */
function syncCapIdleWidth() {
  const idle = () => !expanded && !morphBusy && Date.now() >= hotLockUntil
    && !island.classList.contains("notifying") && !island.classList.contains("capshrink");
  const run = () => {
    if (!idle()) return false;
    const w = $("capsule").offsetWidth;
    if (w && w !== capDefaultW) {
      capDefaultW = w;
      reportHotCapsuleLayout();
    }
    return true;
  };
  requestAnimationFrame(() => { if (!run()) setTimeout(run, 300); });
}
function scheduleClock() {
  if (clockTimer) clearTimeout(clockTimer);
  const t = new Date();
  // 对齐整分：跨天换日期 / 日程过点后自动切「下一项 / 今日 N 项」；数据变更由各自入口即时刷新
  const wait = (60 - t.getSeconds()) * 1000 - t.getMilliseconds() + 40;
  clockTimer = setTimeout(() => { clockTimer = 0; renderCapClock(); scheduleClock(); }, Math.max(250, wait));
}
function tickClock() {
  renderCapClock();
  scheduleClock();
}
function boot() {
  invoke("dbg_ping", { tag: "boot-start" });
  tickClock();
  renderNotifs();
  initConfig();
  schedPurgeIfNewDay(); // 历史日程仅保留 7 天（启动先清一遍）
  renderCal();
  renderSched();
  loadHolidays(calY);
  loadLunar(calY, calM);
  renderClip();
  loadWeather();
  loadBattery();
  audioLoop(); // 自适应轮询替代固定 1s setInterval
  setInterval(audioProgressTick, 100); // 进度插值：两次 SMTC 轮询之间 100ms 补间（配合 .12s width 过渡连续前进）
  loadBluetooth();
  // 事件驱动（bt://devices push），不再轮询
  loadUsb();                         // U 盘：3s 轮询（插拔自动刷新；无变化不重建 DOM）
  setInterval(loadUsb, 3000);
  invoke("media_status").then((s) => {  // 隐私占用：首拉一次当前态作为基线（不补发通知），之后靠 media://status 推送
    if (!s) return;
    privState = { mic: false, cam: false, mic_app: "", cam_app: "", mic_icon: "", cam_icon: "", ...s };
    renderCapIndicators();
    if (!privPrimed) privCommit(); // 仅登记当前占用，不产生「开始使用」通知
  }).catch(() => {});
  setInterval(loadWeather, 10 * 60 * 1000);
  setInterval(loadBattery, 2000);   // 电量实时：本机 2s（蓝牙设备量走事件推送，见上）
  sysLoopInit();                    // 监控：CPU/内存 1s + 进程 3.5s
  showView(0);
  // 启动即预取 QQ/微信等原生图标（缓存命中零开销）：历史卡片/胶囊指示区补真图标
  ["qq", "wechat", "cloudmusic", "mail"].forEach((k) => {
    invoke("app_icon", { kind: k }).then((u) => {
      if (u) { REAL_ICONS[k] = u; renderNotifs(); renderCapIndicators(); }
    }).catch(() => {});
  });
  requestAnimationFrame(() => setTimeout(reportHot, 150));
  // 启动补帧：RDP/云桌面会话切换时 WebView 初始合成帧可能丢失且永不再交
  // （屏幕零像素但 DOM 活着）。2.1s FRAMECHANGED 唤醒，6s 若仍丢则 1px 抖动兜底。
  setTimeout(() => invoke("force_repaint").catch(() => {}), 2100);
  setTimeout(() => { invoke("force_repaint").catch(() => {}); invoke("force_recompose").catch(() => {}); }, 6000);
  window.addEventListener("resize", () => { fitCapWave(); reportHot(); });
  // 面板内容高度变化时同步窗口尺寸（位置编辑器、日历日程、通知列表等）
  new ResizeObserver(() => syncPanelSize()).observe(panel);
  initSettings(); // 设置开关闸门就位（在所有事件处理器之后调用）
  // 自定义主题取色控件
  const cc = $("setCustomColor");
  if (cc) cc.addEventListener("input", () => {
    settings.customColor = cc.value; setSave();
    if (settings.theme === "custom") applyTheme();
  });
  const sws = $("setSwatches");
  if (sws) sws.addEventListener("click", (e) => {
    const i = e.target.closest("i[data-c]"); if (!i) return;
    settings.customColor = i.dataset.c; settings.theme = "custom"; setSave();
    applyTheme(); renderSettings();
  });
}

/* 测试钩子：Rtestshow-view (idx, expand) → 展开并切视图（仅用于自动化验证） */
listenRaw("test://show-view", (ev) => {
  const [idx, doExpand] = ev.payload || [0, false];
  if (doExpand && !expanded) expand();
  showView(+idx || 0);
});

setTimeout(holidayEggCheck, 1500); // 启动后检查今日节日彩蛋（按日去重）
boot();

/* 全局错误上报（诊断用） */
window.addEventListener("error", (e) => {
  try { invoke("dbg_ping", { tag: `JS-ERR ${e.message} @${e.filename}:${e.lineno}` }); } catch { }
});
