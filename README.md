# BrowserLite

Windows x64 无头浏览器与 MCP 服务，开发中。功能目标见 [开发计划](BrowserLite-MCP-Plan.txt)。开发和测试请遵守 [AGENTS.md](AGENTS.md)。

## 使用

将发布包解压到可写目录。双击 BrowserLite.exe 打开只读监视器，需要系统 Windows PowerShell 和 Windows Forms。客户端使用同一 EXE 加 `--mcp`，关闭监视器不关闭 MCP。运行数据位于 EXE 旁的 data 目录，操作日志和配置以明文保存，请勿公开该目录。

将 mcp.json 中的路径替换为实际绝对路径。Codex 配置示例

```toml
[mcp_servers.BrowserLite]
command = 'C:\工具\BrowserLite\BrowserLite.exe'
args = ["--mcp"]
```

从 [Fingerprint Chromium 150.0.7871.186](https://github.com/adryfish/fingerprint-chromium/releases/tag/150.0.7871.186) 下载 Windows x64 ZIP，使用 Get-FileHash 核对 SHA-256 为 `4d549c326e51ebbabf562fd365eb5380d9d4a81200da2c60f075c688d9a77e03`。只导入可信内核，文件格式检查无法验证来源。

依次向 `browserlite` 工具传入以下参数，替换 ZIP 路径。

```json
{"action":"kernel_import","version":"150.0.7871.186","path":"C:\\Downloads\\chromium.zip"}
```

```json
{"action":"create","config":{"name":"测试","kernel":"150.0.7871.186","mode":"random","language":"zh-CN"}}
```

首个环境自动设为默认。使用 agent_browser_open 导航，其他环境通过 session 传入六位编号字符串。使用 agent_browser_close 关闭。通过 list 查看配置，edit 修改配置，copy 复制配置到新编号，default 切换默认，log 获取操作序号，replay 的 steps 传入操作序号数组。回放会重复实际网页操作。export 与 import 仅传递配置，不包含浏览器数据。

## 验证范围

在 GitHub Actions 的 Windows x64 工作流选择分支运行。成功后下载 Artifacts，解压并核对 zip.sha256。未完成验收前请勿用于生产。当前沿用上游网络记录能力，尚未验证无上限双向正文流式存储、所有 DevTools 功能、低配设备长时间运行及计划中的完整验收。

## 实验性正文记录

在启动环境前设置 `config.capture=true`，已运行的环境需先关闭再启动。正文保存在 data/bodies，按环境读取。使用 `{"action":"bodies","url":"localhost","after":0}` 查询摘要，使用 `{"action":"body","seq":1,"offset":0,"limit":65536}` 获取 Base64 字节段，按 next 读取直到为空。仅当 complete 为 true 时才可视为已完成，核对 bytes 和 sha256。warning 表示累计字节数已达到 warningBytes。

此实现依赖 CDP 提供的响应数据与上传字段。上传内容可能缺失，未确认长度或缺少字节时会报告不完整。大文件上传和下载尚未通过 300 MiB 端到端验收。
