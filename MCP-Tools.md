# BrowserLite MCP 工具清单

共 98 个公开工具。除 browserlite、browserlite_debug 外，表中名称省略 agent_browser_ 前缀。指定环境时，browserlite 用数字 id，浏览器操作用六位字符串 session。

## 会话与数据

- 浏览器工具只用 `session` 指定环境。`react_inspect.id` 是组件编号，`confirm.id` 和 `deny.id` 必须匹配当前待处理的确认编号。传错编号后可以用正确编号重试。
- 四个剪贴板工具使用当前环境的会话内文本缓冲区。复制前选中文本，粘贴前聚焦输入框。关闭环境后缓冲区清空，不读写 Windows 剪贴板。
- 下载先落到当前环境的下载目录，指定目标文件后再移动。请在删除环境前保存需要保留的文件。删除环境会清除该环境的日志、流程、抓包记录和会话文件，保留已用编号以避免复用。独立导出的文件由用户管理。
- 启动浏览器时加载 React 调试钩子。在 React 页面加载后调用 `react_tree` 获取组件编号。用同一标签页开始和结束 `react_renders`。
- 网络记录按每次跳转分别显示状态码。HAR 的 `bodySize` 记录传输正文长度，`content.size` 记录解码后的长度。缺少可核验长度的上传保留未验证标志。

## 9 个合并工具

每次调用必填 action。下表列出每个动作对应的旧名称，顺序一致。旧名可以直接调用，不再单独列入 tools/list。日志与回放继续使用原有名称，已有流程无需转换。

| 工具 | action | 参数与用途 | 兼容旧名 |
|---|---|---|---|
| `navigation` | `back`、`forward`、`reload` | 后退、前进、刷新当前标签页 | `back`、`forward`、`reload` |
| `page_info` | `url`、`title` | 读取当前网址或标题 | `get_url`、`get_title` |
| `element` | `text`、`html`、`value`、`count`、`box`、`styles`、`visible`、`enabled`、`checked` | 必填 selector。读取文本、HTML、值、数量、边界、样式、可见性、可用性或勾选状态。按名称查询属性仍用 get_attr | `get_text`、`get_html`、`get_value`、`get_count`、`get_box`、`get_styles`、`is_visible`、`is_enabled`、`is_checked` |
| `checkbox` | `check`、`uncheck` | 必填 selector。勾选或取消勾选 | `check`、`uncheck` |
| `key_event` | `down`、`up` | 必填 key。按住或松开按键。完整按键和组合键用 press | `keydown`、`keyup` |
| `keyboard_input` | `type`、`insert` | 必填 text。向焦点位置逐键输入或直接插入文本 | `keyboard_type`、`keyboard_insert_text` |
| `mouse_button` | `down`、`up` | 可选 button。按住或松开鼠标键 | `mouse_down`、`mouse_up` |
| `react_renders` | `start`、`stop` | 可选 json。开始或停止 React 渲染记录 | `react_renders_start`、`react_renders_stop` |
| `page_logs` | `console`、`errors` | 读取控制台消息或页面错误。clear=true 会清空所选日志 | `console`、`errors` |

用 `agent_browser_element` 读取输入框的值时，传入 `{"action":"value","selector":"#email","session":"123456"}`。动作缺失或不在枚举中时，调用会被拒绝。

## 89 个独立工具

| 用途 | 数量 | 工具 |
|---|---:|---|
| 环境管理与调试 | 2 | `browserlite`、`browserlite_debug` |
| 页面与会话 | 5 | `open`、`close`、`read`、`pushstate`、`session_info` |
| 标签页、窗口和框架 | 8 | `tab_new`、`tab_list`、`tab_switch`、`tab_keep`、`tab_close`、`window_new`、`frame_switch`、`frame_main` |
| 页面结构与定位 | 4 | `snapshot`、`get_attr`、`find`、`highlight` |
| 鼠标与触摸 | 10 | `click`、`dblclick`、`hover`、`drag`、`mouse_move`、`mouse_wheel`、`scroll`、`scroll_into_view`、`tap`、`swipe` |
| 输入与表单 | 5 | `focus`、`fill`、`type`、`press`、`select` |
| 等待 | 7 | `wait_ms`、`wait_for_selector`、`wait_for_text`、`wait_for_url`、`wait_for_load`、`wait_for_function`、`wait_for_download` |
| 剪贴板 | 4 | `clipboard_read`、`clipboard_write`、`clipboard_copy`、`clipboard_paste` |
| 弹窗与审批 | 5 | `dialog_status`、`dialog_accept`、`dialog_dismiss`、`confirm`、`deny` |
| 文件与页面对比 | 7 | `upload`、`download`、`screenshot`、`pdf`、`diff_snapshot`、`diff_screenshot`、`diff_url` |
| 网络与媒体 | 10 | `network_requests`、`network_request`、`network_route`、`network_unroute`、`network_har_start`、`network_har_stop`、`set_headers`、`set_credentials`、`set_offline`、`set_media` |
| Cookie 与网页存储 | 7 | `cookies_get`、`cookies_set`、`cookies_set_curl`、`cookies_clear`、`storage_get`、`storage_set`、`storage_clear` |
| 脚本与性能诊断 | 7 | `eval`、`trace_start`、`trace_stop`、`profiler_start`、`profiler_stop`、`vitals`、`a11y` |
| React 调试 | 3 | `react_tree`、`react_inspect`、`react_suspense` |
| WebMCP | 4 | `webmcp_list`、`webmcp_invoke`、`webmcp_result`、`webmcp_cancel` |
| 批量执行 | 1 | `batch` |
