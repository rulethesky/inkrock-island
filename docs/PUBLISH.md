# 发布到 GitHub 步骤

适用仓库：`InkRock-Island`（项目目录 `D:\inkrock-island`）。
本文档分两部分：**首次上传**（只做一次）和**日后每个版本的发布流程**。

---

## 0. 发布前检查清单

- [ ] `README.md` 存在且图片能显示（引用的是 `docs/screenshots/*.png`，这些干净图要一起提交）
- [ ] `.gitignore` 生效，确认以下目录**不会**被提交：`src-tauri/target/`、`src-tauri/gen/`、`dist/`、`.temp/`、`.workbuddy/`、`*.bak_*`、`*.prev_v*`、`screenshots/`（早期开发截图含桌面私密内容，不公开）
- [ ] 版本号一致：
  - `src-tauri/Cargo.toml` → `version = "0.1.0"`
  - `src-tauri/tauri.conf.json` → `"version": "0.1.0"`
  - `src-tauri/src/main.rs` → `version: "0.1.0"`（设置 → 关于）
  - 发布包文件名 `InkRock-Island-v0.1.0-win-x64.zip`
  - `README.md` 徽章 `version-v0.1.0` 与「快速开始」里的下载名
- [ ] `cargo build --release` 通过，产物为 `src-tauri/target/release/inkrock-island.exe`
- [ ] 发布包已生成：`dist/InkRock-Island-v0.1.0-win-x64.zip`
- [ ] `LICENSE` 文件已在仓库根目录（MIT），README 徽章与「许可」一节与之一致

清理确认（稳妥起见，提交前看一眼）：

```bash
cd /d/inkrock-island
git status --short            # 应只看到源码/文档/截图，没有 target、.temp、dist
git ls-files | wc -l          # 首次提交后应约 38 个文件（含 4 张截图与发布文档）
```

---

## 1. 首次上传（只做一次）

### 1.1 在 GitHub 网页建一个空仓库

1. 打开 https://github.com/new
2. Repository name 填 `InkRock-Island`（也可以自定义，命令里的地址跟着换）
3. 选 **Public**
4. **不要勾选** Add a README / .gitignore / license（本地已有，勾了会冲突）
5. 点 Create repository

### 1.2 本地初始化并推送

Git Bash 中执行（首次推送会弹浏览器登录或要求填用户名 + Personal Access Token）：

```bash
cd /d/inkrock-island
git init -b main
git add .
git status --short                      # 再确认一次没有大文件/私密文件
git commit -m "chore: initial public release v0.1.0"
git remote add origin https://github.com/rulethesky/inkrock-island.git
git push -u origin main
```

> 若 `git push` 提示输入密码：GitHub 已停用账号密码，密码处填 **Personal Access Token**（GitHub → Settings → Developer settings → Personal access tokens → Fine-grained tokens，勾选该仓库的 Contents 读写）。也可以改用 SSH：`git remote set-url origin git@github.com:rulethesky/inkrock-island.git`。

### 1.3 验证

浏览器打开仓库，确认：

- 首页 README 正常显示（徽章、三张截图、目录结构）；
- 仓库里没有 `target/`、`.temp/`、`dist/`、`screenshots/`（旧图）；
- 代码文件共 41 个（含 4 张 README 截图与发布文档）。

### 1.4 不用 Git、直接网页上传时

点 **Add file → Upload files**，把干净目录（例如 `.temp/upload/`，仅含 `.gitignore`、`README.md`、`ui/`、`src-tauri/`、`docs/`）里的 5 项**整选拖入**即可，同名 `README.md` 与 `.gitignore` 会覆盖初始提交。

> ⚠️ 网页上传**不读 `.gitignore`**：千万不要直接拖整个 `src-tauri/` 原目录，那会把 `src-tauri/target/`（数 GB 编译产物）一起传上去。若要拖原目录，请先只复制白名单文件到临时目录再拖。
> 仓库若在建库时勾选了 MIT `LICENSE`，则保留仓库里的 `LICENSE` 不传，本地 `README.md` 的许可徽章与「许可」一节已按 MIT 对齐。

---

## 2. 发布 v0.1.0 的 Release（上传 exe）

发布包已经在 `dist/InkRock-Island-v0.1.0-win-x64.zip`（内含 `InkRock-Island/inkrock-island.exe`）。
如果改动过代码，先按第 3 节的「重新打包」命令重做一次。

### 方式 A：网页操作（无需额外工具）

1. 仓库首页右侧 → **Releases** → **Draft a new release**
2. **Choose a tag**：输入 `v0.1.0` → 选 `Create new tag: v0.1.0 on publish`
3. **Release title**：`v0.1.0 — 首个公开版本`
4. **Describe this release**：粘贴下面的说明（按需修改）
5. **Attach binaries**：把 `dist/InkRock-Island-v0.1.0-win-x64.zip` 拖进框内
6. 点 **Publish release**

Release 说明模板：

```markdown
首个公开版本。

### 下载
- `InkRock-Island-v0.1.0-win-x64.zip`：Windows 10/11 x64 绿色版，解压后运行 `inkrock-island.exe`（需要系统自带或已安装 WebView2 Runtime）。

### 本次包含
- 顶部灵动胶囊：四套主题 + 自定义底色，空态 iOS 式指示（图标在左、红点/橙点/音浪在右）
- 待机显示（按需开启）：时间 / 日期 / 天气 / 灵动的眼睛
- 视图：天气、日历（农历/节假日/日程提醒）、通知、音频（SMTC + 多源歌词 + 声浪）、设备（蓝牙真实电量 + U 盘）、监控、剪贴板
- 通知：QQ / 微信 / 钉钉 / 企微 / 飞书未读与系统通知监听，胶囊弹层动画，提示音
- 蓝牙连接 / 断开提醒、蓝牙低电量提醒（≤20%）
- 麦克风 / 摄像头占用指示、健康提醒（喝水/站立）、三指触控板手势
- 全局热键：`Ctrl+Alt+I` 呼出/收起，`Ctrl+Alt+N` 小白条，`Ctrl+Alt+W` 唤起微信

### 已知问题
- 未做代码签名，首次运行可能出现 SmartScreen 提示，请点「更多信息 → 仍要运行」。
- 仅支持 Windows x64。
```

### 方式 B：命令行（安装 GitHub CLI 后）

```bash
# 一次性：安装并登录 gh
winget install GitHub.cli
gh auth login

cd /d/inkrock-island
git tag v0.1.0
git push origin v0.1.0
gh release create v0.1.0 "dist/InkRock-Island-v0.1.0-win-x64.zip" \
  --title "v0.1.0 — 首个公开版本" \
  --notes-file docs/release-notes-v0.1.0.md
```

（`docs/release-notes-v0.1.0.md` 已提供，内容与上面模板一致；不建文件则改用 `--notes "…"` 直接写。）

---

## 3. 以后每个版本的发布流程

以 `v0.2.0` 为例：

### 3.1 改版本号

| 位置 | 改成 |
|---|---|
| `src-tauri/Cargo.toml` | `version = "0.2.0"` |
| `src-tauri/tauri.conf.json` | `"version": "0.2.0"` |
| `src-tauri/src/main.rs` | `channel_status` 里的 `version: "0.2.0"`（设置 → 关于实际显示的值，硬编码，别漏） |
| `ui/index.html` | 关于块 `<small id="setVersion">v0.2.0</small>`（启动前占位，运行时会被 `channel_status` 覆盖，两处都要改） |
| `ui/index.html` | `style.css?v=NN` 递增（仅 CSS 缓存键，跟功能改动走，与发版号无关） |
| `README.md` | 徽章 `version-v0.2.0`、快速开始里的 zip 文件名、目录树里的 release-notes 文件名 |

### 3.2 构建并打包

```bash
cd /d/inkrock-island/src-tauri
cargo build --release

cd /d/inkrock-island
mkdir -p dist
python - <<'EOF'
import zipfile, os
ver = "0.2.0"
src = "src-tauri/target/release/inkrock-island.exe"
dst = f"dist/InkRock-Island-v{ver}-win-x64.zip"
with zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    z.write(src, "InkRock-Island/inkrock-island.exe")
print(dst, round(os.path.getsize(dst) / 1048576, 2), "MB")
EOF
```

> 没有 Python 时可用系统自带解压工具压缩：右键 `src-tauri\target\release\inkrock-island.exe` → 压缩为 ZIP，再重命名为 `InkRock-Island-v0.2.0-win-x64.zip`（zip 内根级放 exe 即可，与 python 版的 `InkRock-Island/` 子目录不影响使用）。

改完 `ui/` 任何文件都必须重新 `cargo build`（前端是编译时嵌入 exe 的）。

### 3.3 提交、打 tag、发布

```bash
cd /d/inkrock-island
git add -A
git commit -m "release: v0.2.0"
git tag v0.2.0
git push origin main --tags
```

然后按 2A（网页）或 2B（gh）新建 Release 并上传新的 zip。
用 gh 的话一条命令：

```bash
gh release create v0.2.0 "dist/InkRock-Island-v0.2.0-win-x64.zip" --title "v0.2.0" --notes "变更说明…"
```

---

## 4. 版本号在哪里（别漏改）

| 文件 | 字段 | 作用 |
|---|---|---|
| `src-tauri/Cargo.toml` | `version` | exe 文件版本、cargo 元数据 |
| `src-tauri/tauri.conf.json` | `version` | Tauri 应用版本 |
| `src-tauri/src/main.rs` | `channel_status` 的 `version` | 设置页「关于」**实际**显示（运行时前端用 `s.version` 覆盖） |
| `ui/index.html` | 关于块 `v0.2.0` | 启动前占位值，也必须同步改 |
| `ui/index.html` | `style.css?v=NN` | 仅 CSS 缓存键，每次改 UI 递增 |
| `README.md` | 徽章、下载文件名 | 文档展示 |
| 发布包名 | `InkRock-Island-vX.Y.Z-win-x64.zip` | Release 资产名 |

---

## 5. 常见问题

**Q：`git push` 时提示文件过大？**
不会。`.gitignore` 已排除 `src-tauri/target/`（几个 GB）、`.temp/`、`dist/`、`screenshots/`（旧图）。发布用的 exe 只作为 Release 资产上传，不进 Git 历史。GitHub Release 单个资产上限 2 GB，单文件超 100 MB 才需要 Git LFS。

**Q：旧截图 `screenshots/` 要不要一起传？**
不要。里面是早期开发截图，带个人桌面与其他窗口内容。README 只引用 `docs/screenshots/` 下新生成的 4 张干净界面图（由真实 `ui/style.css` 离线渲染，无隐私内容）。`.gitignore` 已把 `/screenshots/` 排除。

**Q：为什么 `dist/` 被 `.gitignore` 忽略，Release 还能上传？**
Release 资产是从本地文件上传到 GitHub 的，与 Git 仓库是否跟踪无关；忽略只是防止误提交二进制到源码历史。

**Q：用户下载后 Windows 报「已保护你的电脑」？**
因为没有代码签名证书。可以在 Release 说明里提示点「更多信息 → 仍要运行」；后续若想彻底消除，需要购买代码签名证书并对 exe 签名。

**Q：桌面端会不会被误报病毒？**
未签名的自解压/单文件 exe 偶尔会被个别杀软启发式误报。可以让用户在 VirusTotal 核对，或后续签名解决。

**Q：改完 `ui/style.css` 没生效？**
两个原因：① 没重新 `cargo build`（UI 在编译时嵌入 exe）；② WebView2 缓存了旧 CSS，需要在 `ui/index.html` 递增 `?v=NN`（当前 `?v=208`）。

**Q：想改开源协议？**
替换根目录 `LICENSE` 全文，同步更新 `README.md` 顶部的 license 徽章与「许可」一节，然后 `git add LICENSE README.md && git commit && git push`（GitHub 右侧 About 里的许可标识也会随之更新）。
