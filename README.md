# 墨岩灵动岛 · InkRock Island

> 一只驻留在 Windows 桌面顶部的「灵动岛」：一枚会呼吸的悬浮胶囊 + 一展开就变成面板的深色玻璃，把通知、天气、日历、音乐、蓝牙电量、系统监控都收进去。

![platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6)
![tauri](https://img.shields.io/badge/Tauri-2.x-24C8DB)
![rust](https://img.shields.io/badge/Rust-2021-DEA584)
![version](https://img.shields.io/badge/version-v0.1.0-blue)
![license](https://img.shields.io/badge/license-MIT-green)

<p align="center">
  <img src="docs/screenshots/device.png" width="270" alt="设备与蓝牙电量"/>
  &nbsp;
  <img src="docs/screenshots/notify.png" width="270" alt="通知视图"/>
  &nbsp;
  <img src="docs/screenshots/weather.png" width="270" alt="天气视图"/>
</p>
<p align="center"><sub>设备（蓝牙真实电量 + U 盘） · 通知 · 天气（深色主题，实际程序界面）</sub></p>

---

## 特性

### 胶囊与外观

- **一枚胶囊常驻屏幕顶部居中**：默认极简，鼠标移上去自动展开面板（可在设置里关掉悬停、改用 `Ctrl+Alt+I` 呼出）。
- **空态 = iOS 式指示布局**：左侧是未读应用图标（优先读运行中程序的原生图标）/ 麦克风摄像头占用图标 / 音乐封面，右侧是红点 / 橙点 / 音浪，左右分居两端；没有任何指示时是一枚 76×34 的短胶囊。
- **待机显示按需开启**（默认全关）：`时间` / `日期` / `天气` / `灵动的眼睛`。开启任一项后左侧才显示内容，通知布局切回「图标组带角点」；眼睛模式独占待机层——瞳孔跟随全局光标、凑近睁大、定时自然眨眼、18 秒不动半闭打盹。
- **四套主题 + 自定义底色**：暗色 / 亮色 / 亚克力 / 磨砂玻璃，自定义颜色会自动推导文字与叠层色并做对比度校验。
- 展开/收回是圆角轮廓形变（Rust 侧窗口区域与前端 clip 同步），不是整窗缩放；圆角抗锯齿、无 DWM 白边。

### 视图（分页轮播，每个都可在设置里单独隐藏）

| 视图 | 能力 |
|---|---|
| **天气** | 实时温度 / 体感 / 逐时 / 逐日 / 湿度 / 紫外线 / 日出日落；自动定位（GPS → IP → 默认城市）与城市搜索；离线自动降级为示例数据并标注 |
| **日历** | 公历 + 农历、法定节假日与调休标记；点日期添加日程，到点胶囊提醒（默认提前 1 分钟，可调） |
| **通知** | QQ / 微信 / 钉钉 / 企微 / 飞书未读与系统通知汇总，按「消息 / 蓝牙 / 其他」筛选；未读红点、点击卡片跳回源程序并已读、右键标记全部已读 / 删除、清空；48 小时自动过期 |
| **音频** | 读 Windows SMTC：封面、歌名/歌手、进度、播放/上一首/下一首/音量；频谱声浪；**多源歌词**（QQ 音乐 / 酷狗 / 网易云），支持增强 LRC 逐字滚动 |
| **设备** | 蓝牙设备真实连接列表与电量（HFP 系统电量 → BLE → GATT 兜底，读不到就显示「—」不造假）；U 盘列表与安全弹出 |
| **监控** | CPU / 内存占用环、开机时长、进程 Top 榜（CPU / 内存 / 占用率可排序）、结束进程（系统关键进程白名单拦截） |
| **剪贴板** | 自动记录 8 小时内的复制文本（最多 50 条），点击条目再次复制，可清空 |

### 通知与提醒

- **未读双通道**：微信 / QQ 走「任务栏闪烁 + 系统通知平台」双信号确认，只判断「有/无未读」，**不读取消息内容**；钉钉 / 企微 / 飞书等办公 IM 同机制（状态类文案自动过滤）。
- **胶囊通知态**：来消息时胶囊变宽弹出图标 + 文案，停留时长可调（默认 4 秒）；勿扰关闭后只亮红点。
- **蓝牙提醒**：设备连接 / 断开提醒；**低电量提醒**（已连接且读数 ≤ 20%、未充电时提醒一次，充上电/回升/断开即复位）。
- **健康提醒**：连续使用电脑计时，喝水 / 站立按间隔提醒；键鼠静止 5 分钟视为休息并重新计时，进度持久化。
- **提示音**：程序启动时用代码合成通知音与提醒音（无外部音频文件），设置里可关。

### 系统与隐私

- **麦克风 / 摄像头占用指示**：扫描系统句柄 + 注册表实时判断，占用时胶囊左侧亮出占用程序图标、右侧亮橙点（呼吸动效）。
- **触控板手势**（仅 Windows 精密触控板）：三指按住滑动 = 左键拖拽（移动窗口/框选）；三指轻点 = 复制选中文本；检测到系统三指手势冲突时可一键设为「无」。
- 全局热键、开机自启、位置记忆（拖动面板记住位置）、托盘常驻、设置即时生效。

## 截图

<p align="center">
  <img src="docs/screenshots/settings.png" width="300" alt="设置页"/>
</p>
<p align="center"><sub>设置页：待机显示、主题、热键、通知、蓝牙、健康提醒、触控板手势等开关一目了然</sub></p>

## 系统要求

- **Windows 10（1903+）/ Windows 11，x64**
- **Microsoft Edge WebView2 Runtime**（Windows 11 自带；Windows 10 一般已随系统更新安装，缺失时从微软官网安装）
- 蓝牙电量、媒体信息、系统通知监听依赖 Windows 系统接口；触控板手势需要精密触控板（Precision Touchpad）
- 不支持 macOS / Linux（大量 Win32 与 WinRT 调用）

## 快速开始

1. 打开 [Releases](../../releases)，下载最新的 `InkRock-Island-v0.1.0-win-x64.zip`；
2. 解压到任意目录（无需安装），双击 `inkrock-island.exe`；
3. 首次运行若出现 SmartScreen 提示（程序未做代码签名），点「更多信息 → 仍要运行」；
4. 胶囊出现在屏幕顶部居中：鼠标移上去展开面板，面板右上角齿轮进设置；
5. **退出 / 重开请用托盘图标右键 → 退出**（托盘菜单：显示 / 隐藏、开机自启、退出）。运行中不要在任务管理器强杀，WebView2 可能卡死。

> 开机自启、通知监听、微信/QQ 未读、系统媒体控制等功能建议以普通用户权限运行即可；如需监听管理员程序的系统通知，请自行以管理员身份启动。

## 快捷键与手势

| 操作 | 默认值 | 说明 |
|---|---|---|
| 呼出 / 收起面板 | `Ctrl+Alt+I` | 全局热键，可在设置中关闭 |
| 切换「小白条」 | `Ctrl+Alt+N` | 胶囊 ↔ 屏幕顶端极简横条（防遮挡）；来消息时横线泛红，点一下唤起 |
| 唤起微信 | `Ctrl+Alt+W` | 仅当点微信卡片无法前置窗口时使用，须与微信「设置 → 快捷键 → 打开微信」一致 |
| 三指按住滑动 | — | 左键拖拽（精密触控板） |
| 三指轻点 | — | 复制当前选中文本（`Ctrl+C`） |

## 从源码构建

环境：Windows x64、[Rust](https://rustup.rs/)（stable，MSVC 工具链）、WebView2 Runtime。

```bash
# 1. 拉取代码
git clone https://github.com/rulethesky/inkrock-island.git
cd InkRock-Island

# 2. 编译 release（首次会编译依赖，约 2~4 分钟）
cd src-tauri
cargo build --release

# 3. 产物
#    src-tauri/target/release/inkrock-island.exe
```

> **注意**：前端 UI（`ui/`）在编译时由 `tauri.conf.json` 的 `frontendDist: ../ui` 嵌入 exe。
> 只改 `ui/` 下的 HTML/CSS/JS 也必须重新 `cargo build`，否则运行的还是旧界面；
> 改 `ui/style.css` 时请同时递增 `ui/index.html` 里的 `?v=NN`（WebView2 会缓存样式）。

## 数据与隐私

**全部数据保存在本机，没有任何遥测或统计上报。**

| 位置 | 内容 |
|---|---|
| `%APPDATA%\inkrock-island\config.json` | 天气城市/坐标等配置 |
| `%APPDATA%\inkrock-island\health.json` | 使用时长统计与喝水/站立提醒进度 |
| `%APPDATA%\inkrock-island\holidays-YYYY.json` | 法定节假日缓存（30 天过期） |
| `%APPDATA%\inkrock-island\sounds\` | 启动时合成的提示音 WAV |
| `%APPDATA%\inkrock-island\gesture.log` | 触控板手势诊断日志（仅出现问题时有内容） |
| WebView2 localStorage | 设置、通知列表、剪贴板历史、日程等前端数据 |

**联网接口（均非必需，失败自动降级）**

| 用途 | 服务 |
|---|---|
| 天气实况 / 预报、城市搜索 | Open-Meteo（免密钥） |
| 自动定位 | Windows 定位服务 → `ipapi.co`（IP 兜底）→ 逆地理 BigDataCloud |
| 法定节假日 | `timor.tech` 免费接口（失败走缓存 / 内置 2026、2027 安排） |
| 歌词 | QQ 音乐 / 酷狗 / 网易云公开搜索与歌词接口 |

完整重置：退出程序 → 删除 exe 与 `%APPDATA%\inkrock-island` 目录即可。

## 已知限制

- 仅支持 Windows x64；界面为中文。
- QQ / 微信只判断「有/无未读」，不读取聊天内容；已读依赖窗口激活与任务栏闪烁消失。
- 蓝牙电量依赖设备上报（HFP / BLE / GATT），部分设备读不到电量；读数超过 3 分钟标记过期并按读不到处理。
- 低电量提醒阈值为 20%，同一台设备一次低电周期只提醒一次。
- 云桌面 / 远程桌面环境下：蓝牙枚举（AEP）、系统通知监听、定位等系统能力可能受限，程序会降级提示。
- 日历的农历、法定节假日与日程数据依赖本地计算 / 在线接口；节日接口不可用时使用内置安排。
- 未做代码签名，首次运行会出现 SmartScreen 提示；未提供 MSI/NSIS 安装包（绿色单文件）。

## 项目结构

```
InkRock-Island/
├─ ui/                      前端（原生 HTML / CSS / JS，无构建步骤）
│  ├─ index.html            胶囊 + 面板 + 设置层 DOM
│  ├─ style.css             主题、组件、动效样式
│  ├─ app.js                状态机、视图渲染、通知/蓝牙/手势/设置逻辑
│  └─ fonts/                内嵌字体
├─ src-tauri/               Rust 后端（Tauri 2）
│  ├─ src/
│  │  ├─ main.rs            入口、命令注册、托盘、开机自启
│  │  ├─ win.rs             Win32 窗口、热区、圆角轮廓动画、全局热键、光标监听
│  │  ├─ bt.rs              蓝牙连接状态与电量（HFP / BLE / GATT 状态机）
│  │  ├─ notif.rs           系统通知监听与 IM 图标提取
│  │  ├─ wxr.rs             微信 / QQ 未读（Shell Hook 闪烁 + 已读判定）
│  │  ├─ smtc.rs            Windows 媒体控制、封面、多源歌词
│  │  ├─ audio_spec.rs      WASAPI 回环采集 + FFT → 频谱声浪
│  │  ├─ privacy.rs         麦克风 / 摄像头占用监测
│  │  ├─ gesture.rs / ptp.rs  精密触控板三指手势（系统钩子 + 触点帧状态机）
│  │  ├─ sound.rs           提示音合成与播放
│  │  ├─ health.rs          使用时长与喝水 / 站立提醒
│  │  ├─ sysinfo.rs         系统监控与进程管理
│  │  ├─ power.rs           本机电池数据
│  │  ├─ weather.rs         天气（Open-Meteo）
│  │  ├─ geo.rs             定位与城市搜索
│  │  ├─ holidays.rs        法定节假日（含缓存与内置兜底）
│  │  ├─ lunar.rs           农历换算（1900–2100 查表法）
│  │  ├─ usb.rs             可移动磁盘检测与弹出
│  │  ├─ clip.rs            剪贴板监听
│  │  ├─ autostart.rs       开机自启（HKCU Run）
│  │  └─ config.rs          配置持久化
│  ├─ tauri.conf.json
│  ├─ Cargo.toml
│  └─ icons/               应用图标（icon.ico 16~256 多尺寸 + icon.svg 设计源）
├─ docs/
│  ├─ screenshots/          README 用图
│  ├─ PUBLISH.md            GitHub 发布步骤
│  └─ release-notes-v0.1.0.md  本版 Release 说明
├─ .gitignore
└─ README.md
```

## 贡献与反馈

- 发现 Bug 或有建议：直接开 [Issue](../../issues)，附上系统版本、复现步骤与现象（截图更好）。
- 提交代码前请在实际 Windows 环境跑一遍，确保 `cargo build --release` 通过且不引入新的编译警告为佳。

## 许可

本项目采用 MIT 许可，详见仓库根目录的 [LICENSE](LICENSE)。
