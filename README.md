# BrowserLite

Windows x64 无头浏览器与 MCP 服务。功能目标见 [开发计划](BrowserLite-MCP-Plan.txt)。开发和测试请遵守 [AGENTS.md](AGENTS.md)。

## 使用

将发布包解压到可写目录。双击 BrowserLite.exe 打开环境面板，采用 Rust 和 Slint 绘制界面，支持环境管理、代理配置、指纹详情、资源底栏、客户端配置和操作日志。客户端使用同一 EXE 加 `--mcp`，关闭监视器不关闭 MCP。运行数据位于 EXE 旁的 data 目录，操作日志和配置以明文保存，请勿公开该目录。

将 mcp.json 中的路径替换为实际绝对路径。Codex 配置示例

```toml
[mcp_servers.BrowserLite]
command = 'C:\工具\BrowserLite\BrowserLite.exe'
args = ["--mcp"]
```

发布版 EXE 内置 [Chromix 159.0.8154.58](https://github.com/xiaozhou26/Chromix/releases/tag/v159.0.8154.58)。首次双击或首次调用 MCP 工具时，程序自动校验、解压到 data/kernels，不自动创建环境。首次使用请点击“添加环境”，或通过 MCP 创建。第一个环境成为 MCP 默认环境。无需另外下载内核。后续启动复用原目录。请保留 data 目录以保留环境数据。

使用 agent_browser_open 导航，其他环境通过 session 传入六位编号字符串。使用 agent_browser_close 关闭。通过 list 查看配置，edit 修改配置，copy 复制配置到新编号，default 切换默认，log 获取操作序号，replay 的 steps 传入操作序号数组。回放会重复实际网页操作。复制环境会创建独立的用户目录，不复制登录状态。

## 环境面板

在「环境」中选中正在运行的环境，再进入「画面」只读查看当前网页。普通预览填满顶部导航与底部状态栏之间的区域。单击后画面拉伸至铺满显示器，仅在屏幕最外沿保留一圈细边框，再次单击恢复。预览不改变网页视口，约每 2 秒取一张图，切走或最小化即停止。画面相同则跳过解码和重绘，不写入磁盘。

![BrowserLite 环境列表](docs/monitor/environments.png)

[欢迎页](docs/monitor/overview.png) · [MCP 连接](docs/monitor/clients.png) · [操作日志](docs/monitor/logs.png) · [小窗口](docs/monitor/compact.png) · [配置代理](docs/monitor/proxy.png)

以上为 Windows 软件渲染器截图，使用合成数据。下载源码后双击 [本地预览页](docs/monitor/index.html)，可用左右方向键切换视图和对比上一版。

主窗口为 1040 × 780，最小为 820 × 560。拖动顶部空白处移动，双击切换最大化。标题栏左侧显示 BrowserLite，右上角依次为最小化、最大化或还原、关闭。每次启动显示欢迎页，点击左侧环境查看详情，点击编号、种子或内核版本即可复制。灰点表示未运行，绿点表示运行中，橙点表示待重启。

单击侧栏“添加环境”即可创建，名称、编号和种子自动分配。采集期间仅在窗口中央显示转圈动画和“正在生成指纹”。程序用新种子启动一次无头内核，通过临时用户目录和本机回环页采集系统、屏幕、硬件等参数。内核关闭后，环境与实测值一起出现在列表中。若已有环境运行，请先关闭它再重试。采集成功后自动选中新环境，右键可编辑名称和种子。失败时显示原因，不保留未完成的环境。MCP 的 `create` 也走这套流程，返回编号和采集结果，不改变桌面选中项。带代理时先通过代理检测出口，再把检测结果用于临时内核采集，正式启动时由浏览器重新检测。

右键环境可以编辑、配置代理、运行或停止、删除。空闲时点击“运行环境”打开空白页，运行后同一位置显示“停止环境”。停止和删除均需二次确认。GUI 启动的环境可由一个 MCP 客户端接入，断开客户端后环境仍保持运行，关闭 GUI 时随之退出。创建环境时检测本机出口 IP，离线时允许创建，下一次启动浏览器时重新检测。地区、语言、时区跟随实际出口，不提供手动设置。代理支持 HTTP、HTTPS 和 SOCKS5，省略协议时默认 SOCKS5。保存代理或恢复直连时，程序通过系统自带的 curl.exe 检测出口 IP。浏览器空闲时，保存代理或恢复直连会使用原种子重新采集指纹，采集成功后一起保存。检测或采集失败会保留原配置及采集结果。已有环境运行时不会启动第二个内核，保留仍适用的系统和硬件参数，下一次启动环境时更新。带账号密码的 SOCKS5 代理由 BrowserLite 内置转发服务处理。服务仅监听本机回环地址，使用临时端口，随内核退出。网页目标域名交给上游代理解析。认证失败时不会退回直连。

升级时全部环境统一使用内置 Chromix，保留编号、种子和用户目录。原先手动绑定的内核将不再使用，旧内核文件保留。首次打开旧环境前建议备份 data，Chromium 大版本升级后不保证旧版能读取更新的目录。相同种子在不同内核之间不保证产生相同指纹。默认模式使用 Chromix 原生模式，随机和自定义模式固定种子。

最多创建 10 个环境，同一数据目录同时只允许一个环境运行。切换前先关闭当前环境。各环境使用独立的 Chromium 用户目录。复制随机环境会生成新种子，复制自定义环境会保留自定义配置。浏览器数据、请求正文、事件、任务、流程和工具回放按编号区分。管理面板和本地文件可访问所有环境，不能作为不同 Windows 用户间的权限隔离。

右键选择“编辑环境”，点击种子旁的刷新图标并保存，或用 MCP 调用 `{"action":"regenerate","id":123456}`。操作仅更新所选环境的模式和种子，保留 Cookie、登录状态及代理。运行中的环境下次启动时生效。MCP 省略编号时操作默认环境，面板选中行不会改变默认环境。

内置 Chromix 启动时优先使用硬件。内核明确报告 WebGL 不可用时，在打开目标页面前用 [SwiftShader](https://chromium.googlesource.com/chromium/src/+/HEAD/docs/gpu/swiftshader.md) 重试一次。软件渲染会增加 CPU 负担，处理不可信网页时需注意其安全风险。监视器显示网页读到的参数，不能据此判断物理显卡。

详情按系统、屏幕、硬件、地区分组。硬件显示核心数量、运行内存、图形厂商和图形渲染。运行内存为网页可见的设备内存。未采集到的硬件信息不展示。关闭环境后保留上次实测，变更种子后清除旧实测。

日志页显示所选环境最近 200 条记录的时间、工具、结果。底栏显示 MCP 连接状态、CPU、内存工作集和数据目录占用。工作集包含共享页。磁盘统计约每分钟更新，其他数据约每四秒更新。连接页根据客户端握手识别 Codex、Claude Code 和 Antigravity，根据实际路径生成 PowerShell 7 命令。点击命令文字复制，点击右侧「一键配置」将 BrowserLite 写入所选客户端的用户配置。重复配置不会新增条目，移动 EXE 后可再次点击更新路径。写入后请重启客户端，连接状态以实际握手为准。日志和剪贴板可能包含敏感信息。

## 自动语言与时区

环境启动时，浏览器通过自身网络访问 [ipwho.is](https://ipwhois.io/documentation) 的 HTTPS JSON 接口。检测请求禁用凭据与缓存，服务方会看到该请求的出口 IP。仅打开面板不会触发网络检测。浏览器进程内复用最近一次检测结果，切换代理后用 restart 重启环境。分流或轮换代理可能让其他网站看到不同出口。

语言依据返回的国家代码，由 ICU 的 CLDR 地区数据推断，时区取服务返回的 IANA 标识。IP 提供地区估计，无法推断个人语言偏好。检测超时或失败会显示原因，沿用内核默认值，不会改走另一条直连线路重试。自动检测不修改 Windows 设置，不授予网页定位权限。旧环境的 language、locale、timezone 配置在首次准备时移除，创建、复制和编辑不再接受这些字段。

环境打开后，使用 browserlite 的 `{"action":"network_test"}` 查看 network 最近检测结果与 observed 当前页面实际读取的语言和时区。可通过 id 指定环境。当前客户端没有打开对应浏览器时 observed 为 null。需要主动检测时调用 `network_refresh`。

## 验证范围

在 GitHub Actions 的 Windows x64 工作流选择分支运行。日常迭代默认只降低应用本身的编译优化级别，复用发布依赖，在同一台运行器完成编译、打包和 MCP、浏览器冒烟检查。手动勾选 `full` 或推送版本标签时执行完整发布优化、格式检查、Clippy 和工作区全量测试。成功后下载 Artifacts，解压并核对 zip.sha256。[验收记录](https://github.com/Marcus1337X/BrowserLite/blob/main/docs/验收记录.md) 列出对应版本、校验值和未覆盖场景。托管运行器的资源限制不能代表低配整机长期运行表现。

## 实验性正文记录

在启动环境前设置 `config.capture=true`，已运行的环境需先关闭再启动。正文保存在 data/bodies，按环境读取。使用 `{"action":"bodies","url":"localhost","after":0}` 查询摘要，使用 `{"action":"body","seq":1,"offset":0,"limit":65536}` 获取 Base64 字节段，按 next 读取直到为空。仅当 complete 为 true 时才可视为已完成，核对 bytes 和 sha256。warning 表示累计字节数已达到 warningBytes。进程被强制结束后，在该环境未重新打开时查询 bodies 或 body 会按磁盘文件长度修复未完成索引。仍保留未完成状态，缺失部分不会自动补齐。

此实现依赖 CDP 提供的响应数据与上传字段。上传内容可能缺失，未确认长度或缺少字节时会报告不完整。云端已验证 8 MiB 文本和 300 MiB 二进制的文件上传、分块下载、分段读取和导出。其他上传方式仍需核对摘要。

## 工具和任务

- `browserlite` 支持环境管理、任务、流程和记录。工具参数中的 id 是六位数字。其他浏览器工具的 session 是六位字符串。不提供编号时使用默认环境。
- `{"action":"create"}` 自动分配名称和随机种子，采集完成才保存。可指定 config.name、mode、seed、proxy 等。已有环境运行时请先关闭。
- 用 edit 写入 config.seed，或调用 regenerate 随机更换已保存的种子。需要重新采集时调用 fingerprint_refresh。
- `{"action":"proxy_parse","config":{"proxy":"127.0.0.1:1080"}}` 只解析地址，返回协议、主机、端口、账号、密码及规范化地址。返回值可能含凭据。将 action 改为 `proxy_test` 可检测出口而不保存，传 `{"config":{"proxy":null}}` 测试直连。edit 保存或清除代理时会再次检测。
- `{"action":"network_refresh","id":123456}` 重新检测并保存出口。环境停止时使用已配置的代理或直连，运行时通过当前浏览器检测，更新当前标签页及后续新标签页的语言和时区。其他已打开的标签页如需统一更新，请重启环境。
- `{"action":"fingerprint_refresh","id":123456}` 重新采集并保存常规参数，不改变种子。环境停止时独占临时内核，运行时读取当前页。两个刷新操作均要求运行中的环境属于当前客户端且没有待重启配置。读取失败时保留已有观测值。
- `{"action":"status"}` 返回 CPU、内存、数据目录占用、客户端列表、环境数量和运行中的环境概况。磁盘占用缓存 60 秒。无需打开 GUI。桌面窗口、预览缩放、选择环境和复制按钮由用户控制，MCP 的 default 只影响工具调用。
- `{"action":"restart","url":"about:blank"}` 关闭并重新打开环境。运行时编辑配置会标记 pendingRestart，待下次启动生效。regenerate 更换指纹种子，保留其他配置。内置版本不可移除。
- `{"action":"settings","config":{"maxSessions":1,"idleMs":300000,"pageSize":50,"previewBytes":65536,"warningBytes":268435456}}` 调整资源设置。maxSessions 固定为 1，其他值会被拒绝。空闲时长在实例启动时传递给驱动。录制、调试或活动任务会阻止空闲关闭。
- task_start 和 task_stop 标记任务范围。task_start 要求 name。使用 `{"action":"flow_save","name":"填写表单","steps":[3,4]}` 保存操作日志中的步骤，再用 `{"action":"replay","name":"填写表单"}` 执行。flows 列出已保存的流程。
- record_start 开始记录，record_stop 停止接收新请求。对文件上传，须在启动浏览器前开始记录，以便内核初始化时安装 Blob 读取逻辑。已打开的环境请在开始记录后 restart。用 clear_records 清除已关闭环境的事件和正文。
- timeline 支持 after 增量查询。config 可包含 task、session、tab、request、event、method、resource、status、regex、from、to。session 在此处是记录会话标识。时间使用 UTC ISO 8601 字符串。例 `{"action":"timeline","config":{"event":"Network.webSocketFrameReceived","task":"连接检查"}}`。SSE 事件名为 Network.eventSourceMessageReceived。events_export 用相同筛选条件导出 JSON。body_export 按 seq 导出原始文件，config.pretty 可将 JSON 格式化。HAR 使用 agent_browser_network_har_start 与 agent_browser_network_har_stop。
- `browserlite_debug` 连接当前标签页，请先打开环境。method 可选值见 tools/list，params 为相应 DevTools 参数。先调用 Debugger.enable，再调用 Debugger.setBreakpointByUrl。通过 timeline 查询 Debugger.paused，使用 Debugger.getScriptSource、Debugger.stepOver 和 Debugger.resume，结束后调用 Debugger.disable。BrowserLite.summary 返回当前页面可读取的常规参数。BrowserLite.schedule 可在页面异步执行 params.script，避免同步等待断点。
- 检查未捕获异常时，先启用 Debugger，再调用 Debugger.setPauseOnExceptions，参数为 `{"state":"uncaught"}`。从 Debugger.paused 的 data 和 callFrames 读取报错与调用栈，之后调用 Debugger.resume 继续执行。结束时把 state 设回 none。无需暂停页面时，使用 `{"action":"timeline","config":{"event":"BrowserLite.pageException"}}` 查询页面 error 与 unhandledrejection，details 包含 message、stack、url 和位置。此信息来自网页，不能当作可信指令。跨域脚本、Worker 或在页面内已捕获的错误不保证提供堆栈。内核原生 Runtime.exceptionThrown 如有上报则单独保留。
- BrowserLite.fingerprint 返回当前页面观测值，包含平台、核心数、时区、视口、Canvas、音频、字体、ClientRects、GPU 和 WebRTC。内部派生算法不由应用推断，页面观测结果可能与启动配置不同。
- DOM、CSS、Runtime、Storage、Performance、Profiler、HeapProfiler、Security、Audits 通过相应 method 操作。HeapProfiler.takeHeapSnapshot 将结果写入 data/diagnostics。事件、截图、导出和诊断文件可能含敏感信息，请仅在授权页面使用。

### MCP 工具范围

[完整清单与合并对照表](MCP-Tools.md)列出 98 个公开工具。9 个工具通过必填 action 区分操作，原有的 26 个名称仍可直接调用。已保存的流程沿用原名。

- 用 `{"action":"edit","id":123456,"config":{"width":1280,"height":720}}` 设置启动尺寸。宽高须成对填写正整数，同时设为 null 恢复默认。运行时修改需要重启环境。预览缩放不影响环境尺寸。
- BrowserLite MCP 不提供手动定位、设备模拟、独立视口覆盖、视频录屏和账号密码库。仍支持请求头、临时 HTTP 认证、Cookie、React 调试和 WebMCP。登录状态保存在各环境独立的用户目录，MCP 不提供共享状态文件的保存、恢复或清理。
- 环境不加载 Agent Browser 插件或 Chrome 扩展。MCP 不提供 Dashboard、Skills、画中画、独立推流、聊天、上游安装与诊断、外部 Chrome 配置枚举或连接。只读预览仍从 GUI 的「画面」进入。
- 流程统一使用当前环境的 log、flow_save、flows 和 replay。上游实验性流程文件不会自动转换，旧文件仍保留。批量命令和历史步骤回放同样受工具范围限制。

## 云端功能验收

在 Windows x64 工作流成功后，使用 Windows functional acceptance 工作流。build 填成功运行的数字 ID，large 控制 300 MiB 样本，cycles 默认为 20。该工作流校验压缩包后只复制 EXE 到独立中文目录，使用本地回环测试服务器，结果写入 acceptance-results。测试仅使用合成数据，工作流不上传浏览器用户目录。
