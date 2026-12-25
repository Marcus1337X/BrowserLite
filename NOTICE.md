# 第三方声明

BrowserLite 的 cli、配置说明及测试夹具来自 [vercel-labs/agent-browser](https://github.com/vercel-labs/agent-browser/tree/335ab46ba904ae5f899f7024edbcd93d2464e705)，版本 0.45.1，Apache License 2.0，许可证见 LICENSE。此版本修改了程序入口、进程识别、MCP 分发、二进制目标及测试路径，新增环境管理、SQLite 持久化和只读界面。TLS 测试密钥为上游公开测试夹具。

界面采用 [Slint](https://slint.dev/) 和软件渲染器，依赖版本见 Cargo.lock。rusqlite 使用 MIT 许可，SQLite 为公有领域。内置 [Fingerprint Chromium](https://github.com/adryfish/fingerprint-chromium/releases/tag/150.0.7871.186) Windows x64 发行包，版本 150.0.7871.186，保留原包内的许可证和声明。Chromium 及其依赖的致谢见 chrome://credits。
