# 第三方声明

BrowserLite 的 cli、配置说明及测试夹具来自 [vercel-labs/agent-browser](https://github.com/vercel-labs/agent-browser/tree/335ab46ba904ae5f899f7024edbcd93d2464e705)，版本 0.45.1，Apache License 2.0，许可证见 LICENSE。此版本修改了程序入口、进程识别、MCP 分发、二进制目标及测试路径，新增环境管理、SQLite 持久化和只读界面。TLS 测试密钥为上游公开测试夹具。

依赖版本见 Cargo.lock。rusqlite 使用 MIT 许可，SQLite 为公有领域。Fingerprint Chromium 由用户独立导入，不包含在发布包中。
