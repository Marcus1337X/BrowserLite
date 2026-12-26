# BrowserLite MCP 实机验收与复测流程

2026-12-26 · Windows x64 · Chromix 159.0.8154.58 · [构建 5252b46](https://github.com/Marcus1337X/BrowserLite/actions/runs/51941236939) · [云端复测](https://github.com/Marcus1337X/BrowserLite/actions/runs/51946568356)

EXE SHA-256 `88653936C819B19467B991C53E5CE85C1D8D0C4666A7C492AC7CD04316550332`。未包含后续顶部黑色加粗调整。

## 结论

通过 MCP 分页枚举 98 个不同工具，逐项发起调用。本机现有连接调用 94 个，四个剪贴板工具使用同版成品在独立 Windows runner 上经 MCP stdio 调用。86 个在抽测场景返回成功且未观察到异常。12 个有功能异常、部分结果错误或前置条件限制。表中“调用成功”只覆盖所用参数，不能据此推断全部分支都可用。未做压力、大文件、全量回归或真实第三方账号测试。

## 网络结果

| 核对项 | 实测证据 | 判定 |
|---|---|---|
| POST 与明细 | 自定义头在服务端命中，按 POST 和 201 筛选得到 1 条。中文 JSON 请求、服务端实收和回显均为 22 字节，SHA-256 相同 | 内容一致 |
| 上传完成状态 | 请求正文 complete 为 false，提示 upload length not verified。额外请求头事件已提供 Content-Length 22，首个请求事件没有这个头 | 异常，完成判定未结合额外头事件 |
| 重定向 | /redirect 跳转 /final，原始 redirectResponse 和 HAR 保留 302，时间线给初始 URL 标了 200，按 302 筛选为空 | 异常，时间线按复用的 requestId 查到最后一跳状态 |
| HAR | 9 个条目，状态包括 201、302、200、503。回显文本匹配，bodySize 和 content.size 均为 212，实际 22。二进制样本记录为 4532，实际 4352 | 异常，当前代码把 loadingFinished 的 encodedDataLength 作为正文大小 |
| XHR 和错误 | 按资源类型 XHR、GET、200 命中。503 返回 15 字节 JSON，能取回正文 | 通过 |
| 分段与导出 | 4352 字节二进制，按 768 字节分 6 次读取，拼接值、文件导出、摘要与源样本一致。分块响应解码为 abcdef | 通过 |
| 中断 | 声明 8192 字节，仅发出 3584 字节。保留 3584 字节，complete 为 false，错误为 ERR_CONTENT_LENGTH_MISMATCH | 通过 |
| 实时消息 | 时间线导出 68 个不重复事件，含 WebSocket 发送 client、接收 hello 和 SSE 消息 green | 通过 |
| 路由与离线 | 拦截返回 mocked，取消后返回 route。离线触发 ERR_INTERNET_DISCONNECTED，恢复后成功。停止录制后恢复请求未写入新正文 | 通过 |
| 文件下载 | 普通链接和本地 Blob 下载返回取消。独立 runner 先等待再触发，仍返回取消 | 失败，具体取消原因待定位 |

**处理顺序**建议先修正会话选择和错误响应，再处理时间线、HAR 和上传状态。网络数据用于分析前，重定向请核对原始事件，正文长度以读取的字节和摘要为准。上传缺少长度证据时应保留未验证状态。

## 环境与工具边界

- A 运行时 B 启动被拒绝。B 无法查到 A 的时间线和正文，也不能通过 A 的正文序号读取或导出。A 重启后 Cookie 和 localStorage 仍在，B 同源为空，切回 A 原值仍在。
- react_inspect、confirm、deny 都有业务参数 id。当前 select 优先读取 id，覆盖 session。通过测试参数复现错误返回整个环境列表。未对真实待批准操作执行确认或拒绝。建议只用 session 选择浏览器环境，并让错误响应仅包含必要信息。
- 临时环境均已停止，通过 clear_records 和 delete 清理。环境列表为空，两个 profile 目录、网络正文和事件已清除。只读查询仍看到两条已删除编号、151 条工具日志、一条流程和一条 recording 设置。两个编号的 .lock 和 .target 文件仍在，文件存在本身不能证明锁被占用。未直接改写用户数据库。
- 本轮网络响应来自回环服务。真实认证代理转发和此前的浏览器出口检测超时不在本次通过范围。

## 复测流程

1. 记录成品摘要及版本。通过 tools/list 读取到 nextCursor 消失，按工具名去重。先用 browserlite list 确认没有运行中的环境，记录原有环境，不修改其数据。
2. 在项目根目录运行 `python scripts/mcp_fixture.py`，使用打印的回环地址。服务只绑定 127.0.0.1，按回车结束。新建临时 A，复制为 B，所有调用显式传对应的六位环境编号。不要把代理账号、真实 Cookie、完整 HAR 或正文提交到仓库。
3. 对 A 启动 task_start 和 record_start，通过 agent_browser_open 打开测试页。先调用 network_requests 开启跟踪，再 network_har_start。用 browserlite_debug 的 Runtime.evaluate 执行 `exercise()`，参数 awaitPromise、returnByValue 均为 true。等待响应完成，停止 HAR，核对 /stats 的 post 长度及摘要。
4. 查询 network_requests 和 network_request。按任务、URL、方法、状态、事件类型查 timeline，通过 after 取完分页并和 events_export 交叉验证。用 bodies 找到正文，按 body.next 分段读取，解码后对照 body_export 和已知样本。逐项按上表判断，任何不一致都保留为失败。
5. 对 /route 配置模拟响应并撤销，测试离线后务必恢复。停止录制再发请求，检查没有新正文。保持 A 打开，确认 B 无法同时启动和跨环境读取。关闭 A 后按 B、A 顺序验证同源存储隔离。
6. 复测其他工具时按下表逐项记录。只对测试页和测试文件操作。剪贴板测试放在独立 runner。结束时关闭测试环境，按编号清除记录并删除测试环境，复查列表及残留，不清空其他环境。
7. 自动复跑重点项目可在 GitHub Actions 选择 **MCP desktop probes**，输入 Windows x64 的构建运行编号。该工作流复用已有产物，校验包摘要，运行 `scripts/mcp-desktop.py`，通过 MCP 测试网络、剪贴板和下载。有失败时工作流会标红。其余工具按表手动复核。

### browserlite 子操作

本机已调用 29 项。包括 `list`、`create`、`copy`、`task_start`、`record_start`、`timeline`、`bodies`、`events_export`、`body_export`、`body`、`record_stop`、`task_stop`、`log`、`status`、`default`、`settings`、`network_test`、`network_refresh`、`fingerprint_refresh`、`proxy_parse`、`proxy_test`、`edit`、`regenerate`、`flow_save`、`flows`、`replay`、`restart`、`clear_records`、`delete`。settings 仅写入已有并发值 1。proxy_parse 使用测试地址，proxy_test 使用直连。

## 逐工具记录

| 序号 | MCP 工具 | 位置 | 结果 | 核对内容或限制 |
|---|---|---|---|---|
| 1 | `browserlite` | 本机及云端 | 部分异常 | 29 个子操作均已调用。重定向筛选、上传完成标志和删除残留见报告 |
| 2 | `browserlite_debug` | 本机 | 调用成功 | Runtime.evaluate 读取受控页面状态，未遍历所有调试方法 |
| 3 | `agent_browser_open` | 本机 | 调用成功 | 工具返回成功 |
| 4 | `agent_browser_webmcp_list` | 本机 | 调用成功 | 工具返回成功 |
| 5 | `agent_browser_webmcp_invoke` | 本机 | 调用成功 | 工具返回成功 |
| 6 | `agent_browser_webmcp_result` | 本机 | 调用成功 | 异步返回 completed 和预期值 |
| 7 | `agent_browser_webmcp_cancel` | 本机 | 调用成功 | 取消挂起工具并返回 canceled |
| 8 | `agent_browser_read` | 本机 | 调用成功 | 工具返回成功 |
| 9 | `agent_browser_snapshot` | 本机 | 调用成功 | 工具返回成功 |
| 10 | `agent_browser_click` | 本机 | 调用成功 | 工具返回成功 |
| 11 | `agent_browser_fill` | 本机 | 调用成功 | 工具返回成功 |
| 12 | `agent_browser_type` | 本机 | 调用成功 | 工具返回成功 |
| 13 | `agent_browser_press` | 本机 | 调用成功 | 工具返回成功 |
| 14 | `agent_browser_hover` | 本机 | 调用成功 | 工具返回成功 |
| 15 | `agent_browser_focus` | 本机 | 调用成功 | 工具返回成功 |
| 16 | `agent_browser_checkbox` | 本机 | 调用成功 | 工具返回成功 |
| 17 | `agent_browser_select` | 本机 | 调用成功 | 工具返回成功 |
| 18 | `agent_browser_scroll` | 本机 | 调用成功 | 工具返回成功 |
| 19 | `agent_browser_scroll_into_view` | 本机 | 调用成功 | 工具返回成功 |
| 20 | `agent_browser_wait_ms` | 本机 | 调用成功 | 工具返回成功 |
| 21 | `agent_browser_wait_for_selector` | 本机 | 调用成功 | 工具返回成功 |
| 22 | `agent_browser_wait_for_text` | 本机 | 调用成功 | 工具返回成功 |
| 23 | `agent_browser_wait_for_url` | 本机 | 调用成功 | 工具返回成功 |
| 24 | `agent_browser_wait_for_load` | 本机 | 调用成功 | 工具返回成功 |
| 25 | `agent_browser_wait_for_function` | 本机 | 调用成功 | 工具返回成功 |
| 26 | `agent_browser_screenshot` | 本机 | 调用成功 | 生成 PNG |
| 27 | `agent_browser_element` | 本机 | 调用成功 | 工具返回成功 |
| 28 | `agent_browser_page_info` | 本机 | 调用成功 | 工具返回成功 |
| 29 | `agent_browser_eval` | 本机 | 调用成功 | 工具返回成功 |
| 30 | `agent_browser_close` | 本机 | 调用成功 | 工具返回成功 |
| 31 | `agent_browser_navigation` | 本机 | 调用成功 | 工具返回成功 |
| 32 | `agent_browser_dblclick` | 本机 | 调用成功 | 工具返回成功 |
| 33 | `agent_browser_drag` | 本机 | 调用成功 | 目标元素变为 Dropped |
| 34 | `agent_browser_upload` | 本机 | 调用成功 | 本机小文件成功选入网页 |
| 35 | `agent_browser_download` | 本机及云端 | 失败 | 文件下载被取消，本机与云端复现 |
| 36 | `agent_browser_key_event` | 本机 | 调用成功 | 工具返回成功 |
| 37 | `agent_browser_keyboard_input` | 本机 | 调用成功 | 工具返回成功 |
| 38 | `agent_browser_wait_for_download` | 本机及云端 | 失败 | 等待下载返回已取消，本机与云端复现 |
| 39 | `agent_browser_pdf` | 本机 | 调用成功 | 生成 PDF |
| 40 | `agent_browser_get_attr` | 本机 | 调用成功 | 工具返回成功 |
| 41 | `agent_browser_find` | 本机 | 调用成功 | 工具返回成功 |
| 42 | `agent_browser_mouse_move` | 本机 | 调用成功 | 工具返回成功 |
| 43 | `agent_browser_mouse_button` | 本机 | 调用成功 | 工具返回成功 |
| 44 | `agent_browser_mouse_wheel` | 本机 | 调用成功 | 工具返回成功 |
| 45 | `agent_browser_set_offline` | 本机 | 调用成功 | 断网出现 ERR_INTERNET_DISCONNECTED，恢复后正常 |
| 46 | `agent_browser_set_headers` | 本机 | 调用成功 | 服务器收到测试头 |
| 47 | `agent_browser_set_credentials` | 本机 | 调用成功 | 只检验合成参数被接受，未验证登录 |
| 48 | `agent_browser_set_media` | 本机 | 调用成功 | 工具返回成功 |
| 49 | `agent_browser_network_route` | 本机 | 调用成功 | 命中路由，正文为 mocked |
| 50 | `agent_browser_network_unroute` | 本机 | 调用成功 | 撤销后恢复服务器正文 route |
| 51 | `agent_browser_network_requests` | 本机 | 调用成功 | 按路径、POST、201 筛选命中 |
| 52 | `agent_browser_network_request` | 本机 | 调用成功 | 按实际 requestId 查询明细 |
| 53 | `agent_browser_network_har_start` | 本机 | 调用成功 | 启动并记录本地请求 |
| 54 | `agent_browser_network_har_stop` | 本机及云端 | 部分异常 | 可导出，响应长度字段偏大 |
| 55 | `agent_browser_storage_get` | 本机 | 调用成功 | 读取到 only-A |
| 56 | `agent_browser_storage_set` | 本机 | 调用成功 | 工具返回成功 |
| 57 | `agent_browser_storage_clear` | 本机 | 调用成功 | 工具返回成功 |
| 58 | `agent_browser_cookies_get` | 本机 | 调用成功 | 工具返回成功 |
| 59 | `agent_browser_cookies_set` | 本机 | 调用成功 | 工具返回成功 |
| 60 | `agent_browser_cookies_set_curl` | 本机 | 调用成功 | cURL 命令文件导入成功，Netscape 格式不被识别 |
| 61 | `agent_browser_cookies_clear` | 本机 | 调用成功 | 工具返回成功 |
| 62 | `agent_browser_tab_new` | 本机 | 调用成功 | 工具返回成功 |
| 63 | `agent_browser_tab_list` | 本机 | 调用成功 | 工具返回成功 |
| 64 | `agent_browser_tab_switch` | 本机 | 调用成功 | 切回原标签页 |
| 65 | `agent_browser_tab_close` | 本机 | 调用成功 | 工具返回成功 |
| 66 | `agent_browser_tab_keep` | 本机 | 调用成功 | 工具返回成功 |
| 67 | `agent_browser_window_new` | 本机 | 调用成功 | 工具返回成功 |
| 68 | `agent_browser_frame_switch` | 本机 | 调用成功 | 读取到子框架标题 Inside |
| 69 | `agent_browser_frame_main` | 本机 | 调用成功 | 工具返回成功 |
| 70 | `agent_browser_dialog_status` | 本机 | 调用成功 | 工具返回成功 |
| 71 | `agent_browser_dialog_accept` | 本机 | 调用成功 | 工具返回成功 |
| 72 | `agent_browser_dialog_dismiss` | 本机 | 调用成功 | 工具返回成功 |
| 73 | `agent_browser_trace_start` | 本机 | 调用成功 | 工具返回成功 |
| 74 | `agent_browser_trace_stop` | 本机 | 调用成功 | 输出非空跟踪文件 |
| 75 | `agent_browser_profiler_start` | 本机 | 调用成功 | 工具返回成功 |
| 76 | `agent_browser_profiler_stop` | 本机 | 调用成功 | 输出非空性能文件 |
| 77 | `agent_browser_page_logs` | 本机 | 调用成功 | 工具返回成功 |
| 78 | `agent_browser_highlight` | 本机 | 调用成功 | 工具返回成功 |
| 79 | `agent_browser_clipboard_read` | 云端 | 权限拒绝 | 云端页面读取剪贴板被拒绝 |
| 80 | `agent_browser_clipboard_write` | 云端 | 权限拒绝 | 云端页面写入剪贴板被拒绝 |
| 81 | `agent_browser_clipboard_copy` | 云端 | 调用成功 | 结合粘贴验证 lab-copy |
| 82 | `agent_browser_clipboard_paste` | 云端 | 调用成功 | 粘贴到输入框后读取值一致 |
| 83 | `agent_browser_tap` | 本机 | 调用成功 | 工具返回成功 |
| 84 | `agent_browser_swipe` | 本机 | 调用成功 | 工具返回成功 |
| 85 | `agent_browser_diff_snapshot` | 本机 | 调用成功 | 工具返回成功 |
| 86 | `agent_browser_diff_screenshot` | 本机 | 调用成功 | 工具返回成功 |
| 87 | `agent_browser_diff_url` | 本机 | 调用成功 | 工具返回成功 |
| 88 | `agent_browser_batch` | 本机 | 调用成功 | 工具返回成功 |
| 89 | `agent_browser_react_tree` | 本机 | 前置条件缺失 | 实际 React 18.3.1 页面，未加载 React DevTools hook |
| 90 | `agent_browser_react_inspect` | 本机 | 路由异常 | 业务 id 被当作环境编号，返回环境列表 |
| 91 | `agent_browser_react_renders` | 本机 | 部分异常 | 开始返回成功，停止提示未开启录制 |
| 92 | `agent_browser_react_suspense` | 本机 | 前置条件缺失 | 未加载 React DevTools hook |
| 93 | `agent_browser_vitals` | 本机 | 调用成功 | 工具返回成功 |
| 94 | `agent_browser_a11y` | 本机 | 调用成功 | 工具返回成功 |
| 95 | `agent_browser_pushstate` | 本机 | 调用成功 | 工具返回成功 |
| 96 | `agent_browser_confirm` | 本机 | 路由异常 | 无待确认操作时传测试 ID，返回了环境列表 |
| 97 | `agent_browser_deny` | 本机 | 路由异常 | 无待确认操作时传测试 ID，返回了环境列表 |
| 98 | `agent_browser_session_info` | 本机 | 调用成功 | 会话查询成功 |
