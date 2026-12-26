# 第三方声明

BrowserLite 的 cli、配置说明及测试夹具来自 [vercel-labs/agent-browser](https://github.com/vercel-labs/agent-browser/tree/335ab46ba904ae5f899f7024edbcd93d2464e705)，版本 0.45.1，Apache License 2.0，许可证见 LICENSE。此版本修改了程序入口、进程识别、MCP 分发、二进制目标及测试路径，新增环境管理、SQLite 持久化和只读界面。TLS 测试密钥为上游公开测试夹具。

界面采用 [Slint](https://slint.dev/) 和软件渲染器，依赖版本见 Cargo.lock。rusqlite 使用 MIT 许可，SQLite 为公有领域。内置 [Chromix](https://github.com/xiaozhou26/Chromix/releases/tag/v159.0.8154.58) Windows x64 发行包，版本 159.0.8154.58，保留原包内的许可证和声明。Chromium 及其依赖的致谢见 chrome://credits。

## Country flag sprite

[International Telephone Input 18.5.3](https://github.com/jackocnr/intl-tel-input/tree/v18.5.3)

The MIT License (MIT)

Copyright (c) 2014-2016 Jack O'Connor

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
