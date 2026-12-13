# TokenPulse

Windows 桌面上的本地 Token 用量悬浮窗。常驻时只占 96 × 28 个逻辑像素，点击查看今日合计、用量前三名、近 7 天、按模型统计和逐日明细。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/dark.png">
  <img src="docs/light.png" width="720" alt="TokenPulse 五种圆角、今日快览与 Codex 详情，使用模拟数据">
</picture>

上图为程序使用模拟记录绘制的界面，展示五种圆角、快览与工具明细。

## 快速开始

在仓库的 Releases 中下载适合 Windows x64 的文件。建议使用 Windows 10 或 11，界面为简体中文。

- **安装版**　运行 `TokenPulse-Setup-1.1.0-x64.exe`。安装到当前账户的 `%LOCALAPPDATA%\Programs\TokenPulse`，通过开始菜单启动。
- **便携版**　解压 `TokenPulse-1.1.0-windows-x64.zip`，双击 `TokenPulse.exe`。便携版也在当前用户的本地应用数据目录保存设置和统计。

无需安装 Rust、Python、Node.js 或数据库服务。程序不要求管理员权限、API 密钥或账号登录。当前发布包未做代码签名，Windows 可能提示发布者未知。请从可信的仓库版本页下载，并核对随附的 SHA256SUMS.txt。

**第一次打开**　单击胶囊，进入「全部工具 → 覆盖与对账」查看已发现的数据源。若当前还没有记录，先正常使用支持的工具。日志写入可读位置后程序会自动刷新。右键可选 5 档圆角、锁定位置、暂停或设置开机自启。更多操作见[使用说明](使用说明.md)。

## 可统计的数据

| 范围 | 读取方式 |
| --- | --- |
| Codex、Claude Code、DeepSeek Harness、Gemini CLI、Cline、LM Studio | 读取当前 Windows 用户的本地会话与任务记录。Cline 支持 VS Code 和 Cursor 的默认扩展目录 |
| OpenCode | 读取默认本地 SQLite 消息库 |
| Antigravity、Antigravity ACP | 优先读取原生会话和带用量的模型步骤，按会话和步骤去重。已归属且缺少原生用量的会话可以用 CC Switch 补齐 |
| CocoaBot Bridge | 可选。检测到本机账号库才显示「可可 · ACP」。Bridge 主调用和预检仅用于对账 |
| ZCode | 需要 CC Switch 的本地会话汇总 |

仅统计实际可读的用量。非默认路径、WSL、远程环境、没有保存用量的工具及已轮转的历史可能缺失。第三方应用更改日志格式后，可能需要更新解析器。

默认统计新鲜输入和输出，切换「含缓存总量」会额外计入缓存读。两个口径都不等同于供应商账单。程序按 Windows 本地自然日统计，近 7 天包含今天。

## 隐私和卸载

程序在本地解析记录，不上传提示词、密钥或用量。来源 SQLite 以只读方式打开，遇到占用时下轮重试。配置与用量缓存在 `%LOCALAPPDATA%\TokenPulse`。分享软件时请使用发布包，避免包含本机数据目录、诊断结果和个人截图。

升级前先从托盘退出。安装版可从 Windows 设置卸载，便携版关闭自启并退出后即可删除程序。两种方式都保留本地统计目录。

## 开发与打包

使用 Windows x64、Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。项目用 Rust、Win32、Direct2D 和 DirectWrite 实现，SQLite 和 Zstandard 随程序构建。

```powershell
cargo test --release --locked
cargo build --release --locked
.\target\release\TokenPulse.exe
```

制作发布包还需 PowerShell 7 和 NSIS 3，推荐 NSIS 3.13。确保 makensis.exe 位于 PATH，或通过 `-MakeNSIS` 指定路径。

```powershell
./package.ps1
```

脚本运行测试，静态链接 C 运行库，映射本机构建路径，收集第三方许可，并将程序、安装包、便携包和校验和写入 dist。项目未把任何个人历史记录编入程序。

## 开源协议

本项目采用 [GNU General Public License v3.0](LICENSE)（GPL-3.0）开源。
