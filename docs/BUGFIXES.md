# Bug 修复速查（现象 → 根因 → 直接改哪里）

用途：这些 Bug 在 v0.2.0 周期都已定位并修复过。**如果再复现，按本页直接改对应位置，不必重写抓帧 / 诊断脚本。**
通用第一证据：`%TEMP%\inkrock-shape.log`（Rust `dbg_ping` 写入的窗口形态序列，256KB 自动截断），先看它再看代码。

---

## 1. 收到通知后不点灵动岛、直接打开程序 → 小横条变宽 / 变灰紫色块

- **根因判据**：横条（nav）态下仍有代码把 rgn 按「胶囊盒」上报。日志特征：`hotCapL 232,1 76x34`（nav 态本不该有 76×34 的胶囊盒）或 `hot r=242,6 57x9`（`#island.nav #capsule` 的 `scale(.75,.25)` 缩放盒 57×9）。
- **改哪里**（`ui/app.js`）：
  - `reportHot()` 开头：`if (island.classList.contains("nav") && !expanded) { navBarRgnReport(); return; }`
  - `reportHotCapsuleLayout()` 开头：同一行判断 + `return`
  - `syncCapsuleLayoutIfIdle()` 入口与 rAF 回调：都加 `if (island.classList.contains("nav")) return;`
- **验证点**：通知到达后不点胶囊、直接打开微信/QQ，等弹层收回，小横条宽度与颜色正常，无多出透明块。

## 2. 通知收回小横条：颜色先变黑再变主题色 / 先显示一半再出现另一半

- **根因判据**：
  - 色差：navBar / stage / 面板壳四处色源不统一（`#navBar` 曾写死黑色，而主题色由 `applyCustomTheme()` 推导后才是实际值）。
  - 拼缝：收回动画前段仍是小胶囊裁形 + 两侧平顶舞台（`anim_hot_rect` 只扩包络矩形），到动画中途才切横条壳。
- **改哪里**（`ui/style.css`、`ui/app.js`）：
  - `--island-bg` 统一给 `#capsule` / `#navBar` / `#stage`；`applyTheme` 下发 `set_backdrop` 时传 CSS 推导后的实际色，不要传原始配置色。
  - `capsuleNotify()` 的 `fromNav` 分支与 `schedOff` 的 `backNav` 分支：**收回起点**就 `landNavInstant()` + `island.classList.add("navmorph")`（`#island.navmorph #navBar { box-shadow: none }`）+ `animRgn(navBarRect, 0, 340)`，全程用横条壳，落地不再切壳。
- **验证点**：微信来消息 → 不点灵动岛 → 直接点开微信，弹层收回全过程中间没有颜色/形状突变。

## 3. 播放音乐时展开面板，背景变「虚化」透出壁纸

- **根因判据**：**不是模糊滤镜**（程序里没有任何抓屏模糊）。看 `#panel` 计算样式的 `background-color` 是否为 `rgba(0, 0, 0, 0)`。机制：
  1. `acrylic` / `liquid` 主题用 `background: linear-gradient(...)` 简写画底色，简写会把 `background-color` 重置为 `transparent`（不透明底色其实只写在 `background-image` 里）；
  2. `#island.cover-glow #panel`（优先级 2,1,0）高于主题规则（1,1,1），只写 `background-image:` → 把主题的不透明渐变整个换成仅 .22/.09 alpha 的氛围光；
  3. 底色透明 + 背景图半透明 = 透出壁纸。
- **改哪里**（`ui/style.css`）：
  - 主题 `background` 简写**末尾补不透明纯色**（如 `linear-gradient(...) #14161c` / `#0a0f1c`）；
  - `#island.cover-glow #panel` 显式加 `background-color: var(--island-bg);`；
  - 新增 `html[data-theme="acrylic"] #island.cover-glow #panel` / `liquid` 同款规则：氛围光两层渐变**叠在**主题渐变之上，不要替换。
- **判据**：任何用 `background:` 简写画不透明材质的规则，一旦有更高优先级规则只改 `background-image`，底色就会回落 transparent —— 材质底色必须落在 `background-color`。

## 4. 胶囊音浪 6 根柱粗细不一

- **根因判据**：系统 DPI 缩放非 100% 时（老曹机器 175%，DPR=1.75），固定 CSS 像素宽度（旧 `width: 2.2px`）乘以 dpr 得非整数物理像素（3.85），6 根柱各自取整成 3 或 4 物理像素。
- **改哪里**（`ui/app.js` → `fitCapWave()`、`ui/style.css` → `.wave i / .wave`）：
  - 用 `round(目标 × dpr) / dpr` 算出物理整数像素宽与间距，写到 `:root` 的 `--cap-wave-w` / `--cap-wave-gap`，CSS 用 `var(--cap-wave-w, 2.2px)`；
  - `window.addEventListener("resize", ...)` 里重新调用 `fitCapWave()`。
- **验证点**：缩放 100% / 125% / 150% / 175% 下 6 柱等宽。

## 5. 音浪整排一起抖动、没有逐柱跳动感（或反过来：纯随机不跟频谱）

- **根因判据**：6 柱直接取 6 个相邻频带的瞬时值 → 频带间高度相关、同起同落。
- **正确公式**（`ui/app.js` → `renderCapWave()`，v220.1 最终版）：
  - 每柱自己的频带：`band = clamp(specTarget[CAP_WAVE_BANDS[i]] * gain)`，权重 **`0.35 + 0.65 * band`**（频谱主导）；
  - 合成脉冲 `pulse = 0.65 + 0.35 * sin^1.5(t * CAP_WAVE_RATE[i] + CAP_WAVE_PHASE[i])`，**只防六柱完全同步**，不允许压过频带权重；
  - 整体能量 `lift = 0.42 + 0.58 * clamp(均值 * 1.35)` 控制整组幅度；
  - 平滑：快升慢落 `0.86 / 0.34`，高度映射 `2 + round(nv * 11)` px；
  - 参数：`CAP_WAVE_BANDS=[0,2,3,4,5,6]`、`CAP_WAVE_SHAPE=[0.68,0.94,1.08,1.02,0.88,0.66]`、`CAP_WAVE_PHASE=[0,2.15,4.25,1.15,3.35,5.2]`、`CAP_WAVE_RATE=[8.6,9.7,8.1,10.4,9.1,8.9]`。
- **改参数前先想清楚**：把 `pulse` 权重调大就退回「合成节拍主导」（用户已否）；把频带权重调回 `0.78+0.22*band` 就退回「只抖动」。

## 6. 监控里磁盘行「GB」掉到第二行

- **根因**：`.sdt-val` 宽 98px 且没有 `nowrap`，`82% · 617.8/757.2 GB` 放不下。
- **改哪里**（`ui/style.css`）：`.sdt-val { width: 152px; flex: none; text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }`

## 7. 在程序外展开灵动岛、点击日历输入框 → 面板上方左右圆角闪一下浅蓝白边

- **根因判据**：点输入框 `focus` → `set_input_mode(true)`（摘 `WS_EX_NOACTIVATE` + `SetForegroundWindow`）→ 窗口激活；DWM 在窗口表面**之下**补画激活态浅蓝标题栏带（实测像素 `(180,218,255)`，右角 `(207,238,255)`）。面板体盖住它，但 rgn 给 CSS 圆角抗锯齿留了 `RGN_PAD=4 物理px` 的外扩余量，圆角外那圈透明环把它露出来 → 只顶角两段弧。
- **改哪里**（`src-tauri/src/win.rs`）：
  - `suppress_dwm_border()` 里加 `DWMWA_NCRENDERING_POLICY = DWMNCRP_DISABLED`（关非客户区渲染）；
  - 子类过程 `WM_ACTIVATE | WM_NCACTIVATE | WM_STYLECHANGED | WM_THEMECHANGED | WM_DWMCOMPOSITIONCHANGED` 分支顺序：**先 `suppress_dwm_border` → `DefSubclassProc` → 再 `suppress_dwm_border`** → `schedule_frame_refresh()`。
- ⚠ **不要再用 CSS 盒阴影外扩环去堵**（见第 8 条）。

## 8. 面板四边出现一圈黑边 / 展开动画最后一帧跳一下然后黑边出现 / 圆角锯齿

- **根因判据**：v0.2.0 开发中曾用 CSS `box-shadow: 0 0 0 2.5px var(--island-bg)` 同色外扩环填 rgn 圆角余量，三条副作用：
  1. 纯色环压在渐变面板外沿（亚克力 `#22242e→#14161c`、液态玻璃同理）→ 边缘一圈色差「黑边」；且盖到 `inset 0 0 0 1px` 亮线外侧 → 双线描边感。截图像素特征：窗口外 → 1px AA → 3~4 物理px 纯色环（亚克力 `(25,27,32)`）→ 亮线 `(38,39,46)` → 面板 `(22,24,30)`。
  2. 展开动画期间 `#island` 有 `clip-path: inset(... round 26px)`，盒阴影被裁在面板盒内；落地 `reportHot() → staticClipSync() → clearClip()` 那一帧环整圈突现 = 「最后卡顿 + 黑边出现」。
  3. 环 2.5 CSS（4.375 物理）> rgn 外扩 4 物理 → 环外缘 AA 被 1-bit rgn 硬裁 → 圆角锯齿。
- **状态**：已在 v224 全部回退（`#panel` 基类、`html[data-theme="acrylic"] #panel`、`html[data-theme="liquid"] #panel` 三处环都不存在）。若日后发现 CSS 里又出现 `0 0 0 2.5px` 系列 → 直接删掉。
- **判据**：透明余量环 / DWM 白边只能在窗口层解决；CSS 层保持面板材质原样，不要给面板加纯色外扩环。

## 9. 内存占用高 / 任务管理器周期性出现 powershell.exe

- **根因判据**：热路径或周期轮询里拉外部进程（v0.2.0 开发中 `read_cpu_temp()` 每秒 spawn PowerShell 查 `MSAcpi_ThermostableZone`，单进程 ~110MB），以及面板收起时仍在高频轮询系统数据。
- **改哪里**：
  - `src-tauri/src/sysinfo.rs`：`read_cpu_temp()` 用原生 WMI COM（`IWbemLocator` → `ExecQuery` → `Next`，ROOT\WMI `MSAcpi_ThermostableZone`）+ 缓存（有值 30s，无传感器 5min）；`disk_temp_stat` async + `spawn_blocking` + 2.5s 超时。
  - `ui/app.js`：`sysViewActive()` 门控（只在面板展开且停在监控视图时跑 `sys_stat` / `sys_processes` / `host`）；`showView` 进监控视图立即拉一轮；磁盘 / 温度拆出单独节流（可见 ~2s，不可见 15s 仅告警检查）。
  - `src-tauri/src/smtc.rs`：`smtc_state(known, known_app)` 增量下发、`AUMID_CACHE`、`LYRIC_CACHE` 上限 80。
  - `src-tauri/src/audio_spec.rs`：有声才 emit，静音补一帧全 0 后停发。
  - `src-tauri/src/main.rs`：WebView2 `additional_browser_args` 加 `--js-flags="--max-old-space-size=64 --max-semi-space-size=4"` 与关后台服务参数。
- **判据**：周期采集禁止拉起外部进程 / shell；新增轮询必须核对单次调用的进程与内存成本。

## 10. 通用判据（圆角 / 裁剪 / 动画类问题）

- 形状由 CSS `clip-path: inset(... round R)` 逐帧画，rgn 只做包络；静态 rgn 比视觉轮廓外扩 `RGN_PAD = 4 物理px`（`src-tauri/src/win.rs`），1-bit 圆弧落在透明区外侧，不裁 CSS 抗锯齿。
- 如果出现「圆角锯齿」：先查是不是有元素在 rgn 余量环内画东西被 rgn 硬裁（如框阴影、外扩环），而不是去改 CSS 圆角。
- 如果出现「动画落地瞬间跳变」：对比动画中的 `clip-path` 终态与落地后 CSS 静态渲染是否完全一致（任何只在 statically 可见、被 clip 裁掉的装饰如 box-shadow 都会在落地瞬间突现）。
- 如果出现「色块 / 透底」：看横条 / 舞台 / 面板三处底色是否同一个 `--island-bg`，以及主题 `background` 简写有没有把 `background-color` 置成 transparent。
