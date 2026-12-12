# Codex CLI 通用协议对齐

运行时版本刷新、每节点缓存同步及固定版本配置见[统一客户端画像](provider-client-profiles.md)。
独立的 `/codex/models` 官方完整快照入口及不限定请求版本的客户端配置见[Codex 官方模型目录](codex-model-catalog.md)。下文的能力快照与动态上游目录仍按原协议处理。
当前默认客户端版本为 [0.177.3](https://github.com/openai/codex/releases/tag/rust-v0.177.3)。GPT-6.3 Astra 的目录来源、Persistent、Ultra 与 Ultrafast 的处理见[模型目录说明](codex-model-catalog.md#推理和速度)。当客户端显式发送 `ultra` 时，网关只对发往 Codex 的请求做转换，且要求模型卡声明该档位并给出有效的 `multi_agent_reasoning_effort`。

## 官方 Codex CLI 0.177.3

对照 [CLI 请求构建](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/core/src/client.rs) 和[工具回放测试](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/core/tests/suite/guardian_review.rs)，分别验收官方客户端和 OMP。

- 官方客户端可以使用标准 Responses 或 Lite。Lite 保留已有的 `additional_tools` 在历史中的位置、增量工具声明和空输入预热。Guardian 为解密历史调用提供的顶层延迟加载命名空间保持在原处，避免覆盖当前可执行工具。
- 普通 Responses 和 WebSocket 请求按轮携带 [`prompt_cache_options.ttl`](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/core/tests/suite/turn_input_submission.rs#L419-L448)。支持该能力的模型保留 `30m` 和 `12h`，分别按 30 和 720 分钟记录。未声明时不把上一轮的 TTL 注入请求。独立 `/responses/compact` 沿用原字段范围。
- WebSocket 升级成功后返回网关的 `x-codex-websocket-max-message-bytes`，客户端可以据此控制消息大小。
- [WebSocket 主动中断](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/codex-api/src/endpoint/responses_websocket.rs#L1120-L1137)使用 `response.interrupt` 和 `mode=discard_partial_items`。只转发当前上游 `response.created` 确认的 ID，每轮一次。确认事件与响应终态可以按不同顺序到达。中断不另建请求，不触发透明重试，结算沿用本轮终态。

2026-12-12 使用校验过发行包摘要的官方 0.177.3 客户端、临时配置和本地 Aether 测试网关，分别用 `/codex/models` 目录、名为 `Aether` 的自定义提供商和关闭 Lite 的模型卡跑了五轮 HTTP/SSE 请求，三组共 15 轮均完成。另用临时 PostgreSQL 验证 WebSocket 增量续传。四轮请求的顶层值均为 `low`，第一、三轮分别更新为 `high`、`max`，记录中两种强度各出现两次。上游由本机模拟，未使用生产账号。

## OMP 经 Aether 调用 Codex

升级 Codex 时，先按 OMP 发给 `/v1/responses` 的请求验收。官方 CLI 源码用于核对 Codex 的协议和能力开关。网关还要保留调用方选择的工具执行方式和返回字段。

| OMP 请求 | Aether 转发和返回的要求 |
| --- | --- |
| 主对话声明 `type=function, name=web_search` | 交给 OMP 执行，保留 `function_call` 和下一轮同一 `call_id` 的 `function_call_output`。仅凭函数名不能改成托管搜索。 |
| [OpenAI 搜索适配器](https://github.com/can1357/oh-my-pi/blob/v19.4.5/packages/coding-agent/src/web/search/providers/openai.ts#L35-L116)发送非流式请求 | 保留顶层 `tools` 中的 `type=web_search`、`tool_choice` 和请求的 `web_search_call.action.sources`。把上游 SSE 合并为 JSON 时，`output[]` 要保留已完成的 `web_search_call` 及其来源。只有回答文本会导致 OMP 判定搜索失败。 |
| [Codex 搜索适配器](https://github.com/can1357/oh-my-pi/blob/v19.4.5/packages/coding-agent/src/web/search/providers/codex.ts#L368-L450)请求 SSE | 保留搜索事件和带来源的 `response.output_item.done`。只在 `response.completed` 给出搜索结果不足以让该版 OMP 确认调用。 |

集成分支 2026-10-13 的修复应随上游合并保留。模型卡的 `use_responses_lite` 仅表示能力。只有客户端通过 HTTP 头 `x-openai-internal-codex-responses-lite` 或 WS 的 `client_metadata.ws_request_header_x_openai_internal_codex_responses_lite` 显式请求、模型卡未禁用且请求兼容时才使用 Lite。不能从模型、User-Agent 或 `originator` 推断。顶层托管工具要求标准 Responses，正文和请求头必须一起回退。[官方 CLI 的 Lite 测试](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/core/tests/suite/responses_lite.rs#L385-L396)使用客户端工具 `web.run`。把该路径直接套到 OMP 会丢掉托管工具，留下无对应声明的 `tool_choice`。

历史 `web_search_call` 回放时的补声明是单独的兼容逻辑。保留 `external_web_access=false`、无工具时防止自动搜索的约束和 compact、WebSocket 续传的例外。不要仅凭同名 `function_call` 触发补声明。

排查时先核对搜索子请求实际使用的模型。[OMP 的 `web/hosted` 选择逻辑](https://github.com/can1357/oh-my-pi/blob/v19.4.5/packages/coding-agent/src/web/search/index.ts#L213-L230)可能优先使用同一提供商的 `webSearchModel`，与主对话选择的模型不同。

2026-12-12 用本机 OMP 19.4.5 的 `omp q`、隔离的 `openai-responses` 配置和本地 Aether 测试网关验证了 `gpt-6.3-astra`。模拟 Codex 仅在 `response.output_item.done` 给出来源，最终事件的 `output` 为空，正文没有引用。OMP 收到 JSON 并显示一条来源。另用模拟响应直接验证，移除搜索条目、保留 HTTP 200 和回答时，OMP 报 `no web_search_call`。这次测试未访问线上 Codex。

以下回归命令使用本机模拟执行端，无需真实 Codex 凭据。

```bash
RUST_MIN_STACK=16777216 cargo test --locked -p aether-gateway --lib omp_web_search
RUST_MIN_STACK=16777216 cargo test --locked -p aether-ai-formats --lib -- web_search responses_lite
```

## 会话内推理强度切换

官方 [Responses 推理配置](https://developers.openai.com/api/docs/guides/reasoning#change-reasoning-mid-conversation)要求保留原有请求级强度和输入前缀。模型映射按本轮有效档位选择，用量分别从客户端请求和最终上游请求提取。原始历史中的更新项按顺序保留，客户端显式填写预设时继续按目标协议转换。

- 每次请求取最近一次有效的 `input[].type=configuration_update` 中的 `reasoning.effort`。只更新 `text.format` 时不改变档位。无有效更新时沿用请求级字段。6.3 上的 `disabled` 继续按 `persistent` 展示，切回普通档位后按新值记录。
- WebSocket 增量帧按校验过的 `previous_response_id` 继承客户端和上游各自的更新值。仅用同一会话的响应绑定和原有持久化条件。失败或新链不接续旧档位，完成压缩后重置。单独的 `compaction_trigger` 不会提前清除当前轮状态。
- HTTP 完整回放依靠请求中携带的历史项。Codex HTTP 仍使用无状态转发，不根据客户端身份或会话名推断省略的历史。
- 隔离的官方 0.177.3 客户端选择 `low → high → high → persistent → max` 时，提供商名为 `OpenAI` 且模型卡允许 `supports_reasoning_effort_updates` 的五轮顶层值都为 `low`，各轮最新更新值为 `low → high → high → disabled → max`。关闭该能力或使用名为 `Aether` 的自定义提供商时，测试客户端直接改变顶层值。是否使用 Lite 可独立选择。

```bash
RUST_MIN_STACK=16777216 cargo test --locked -p aether-gateway --lib -- configuration_update codex responses_lite
RUST_MIN_STACK=16777216 cargo test --locked -p aether-integration-tests --test responses_websocket_e2e -- --test-threads=1
```

## 0.159.3 历史对齐与验证

以下记录以官方 `openai/codex` 稳定标签 `rust-v0.159.3` 为依据。稳定标签提交为 `01fc69f4026735edfdf6789820549727a4867b11`，当时核查的 main 提交为 `444da310e108da16aaeb18fd790b0ac464f08aca`。

网关承接的是客户端与上游之间的协议，不复制 CLI 的本地工具执行、终端界面或个人账户状态。

| 对象 | 当前行为 |
| --- | --- |
| 客户端画像 | 默认版本更新为 0.159.3，现有后台 npm 稳定版本刷新继续生效；UA 按官方格式使用网关公开 OS、版本和架构，无终端时采用官方 `unknown` 标识 |
| OAuth | Codex 模板共享六项官方 scope，包含连接器读取及调用权限，并携带 `originator=codex_cli_rs`；其他 OAuth 类型保持独立模板 |
| 模型目录发现 | UA 与查询参数 `client_version` 使用同一版本；拒绝非法版本，保留现有保护头和运行时账户鉴权 |
| 模型能力 | 从官方公开模型目录提取能力快照，涵盖 `gpt-6-astra`、`gpt-6.1-sol`、六档推理强度及其他模型；账户返回的模型目录继续优先 |
| WebSocket 元数据 | 仅公开模型目录 ETag、轮次状态、实际模型与安全缓冲头；保留公开事件及未知公开字段、事件顺序 |
| 上游账户配额 | `codex.rate_limits` 继续进入账户级熔断与持久化路径，不当作网关用户自己的配额公开 |
| 原生记忆接口 | `POST /v1/memories/trace_summarize` 复用 Responses 权限及调度，执行原生同步操作，保留 traces、output 数组和未来字段，不注入 Responses 的 input/store/include 或流式默认值 |

公开快照来源为 `codex-rs/models-manager/models.json`。未复制提示词或账户套餐可见性；保留官方公开的 `comp_hash` 压缩兼容性标记，以支持 CLI Guardian 的压缩上下文复用；没有引入个人用户标识、已有会话 UUID、Cookie、访问令牌或账户凭据。运行时鉴权和账户字段仍由提供商密钥配置产生。

新增模型能力快照不等于授权访问该模型。可用模型应通过正式管理界面的上游模型查询、全局模型和提供商模型配置，以及密钥模型限制来设置。远端目录及实际账户权限决定上游是否支持模型，不能通过修改 `/models` 列表绕过。

六档推理强度描述 CLI 的选择项。`ultra` 是 CLI 的本地多代理模式：官方 `ModelInfo::resolve_reasoning_effort` 会把普通推理请求转换为有效的 `multi_agent_reasoning_effort`，否则依次采用 `max`、最高非 `ultra` 档位或 `medium`；本地模式仍保持 `ultra`。网关保留模型卡片的相关公开能力，由 CLI 完成该转换，不在原始 Responses 请求中擅自把 `ultra` 等同于 `max`，也不实现客户端的多代理编排。直接发送 `reasoning.effort=ultra` 与 CLI 选择 `ultra` 的请求不同，上游可能拒绝前者。

现场使用校验过发行资产摘要的官方 `0.159.3` CLI，分别对 `gpt-6-astra` 和 `gpt-6.1-sol` 选择 `ultra`，均成功完成；网关使用记录确认请求档位为模型指定的 `xhigh`。两模型的原始 Responses `low`、`medium`、`high`、`xhigh`、`max` 调用也均完成。直接发送原始 `ultra` 时，现场上游候选返回 HTTP 400，按现有重试策略最终返回 503；该结果不作为 CLI 的 `ultra` 模式验收失败。

同一现场的 WebSocket 验收对两模型分别完成两轮 `generate=false` 预热和 `previous_response_id` 续接，接收到了公开完成事件与 Codex metadata；这项检查覆盖连接、元数据和续接，不等同于完整生成、工具调用或所有重连场景。验证使用正式提供商开关，完成后恢复原配置。

记忆接口是 CLI 可选功能对应的协议。是否启动记忆任务仍由 CLI 自己的 feature/config 决定。它要求提供商支持该原生端点；Kiro、Grok、Antigravity 和 Gemini CLI 等私有适配器不能通过格式标签冒充支持。配置自定义路径时须使用 `/memories/{operation}` 等模板；仅描述 Responses 的固定路径会被拒绝。

Apps 文件上传属于 CLI 的 ChatGPT Apps 专用路径，普通自定义 API 提供商不会启动该流程；本次不将其伪装成通用 Responses 路由。`aether-vscodex` 的 app-server UI 协议版本属于独立客户端，不覆盖成 CLI 版本。

验证命令：

```bash
cargo fmt --all -- --check
RUST_MIN_STACK=16777216 cargo test --locked -p aether-ai-formats -p aether-oauth -p aether-model-fetch -p aether-provider-transport -p aether-usage-runtime --lib -- --test-threads=1
RUST_MIN_STACK=16777216 cargo test --locked -p aether-gateway --lib -- --test-threads=1
RUST_MIN_STACK=16777216 cargo test --locked -p aether-gateway --bins
RUST_MIN_STACK=16777216 cargo test --locked -p aether-gateway --test admin_unsigned_identity_headers --test architecture_guard
```

完整网关测试需要可执行的临时 PostgreSQL 工具（`AETHER_INITDB_BIN`、`AETHER_POSTGRES_BIN`、`AETHER_PG_CTL_BIN`）、权限受控的临时目录，以及不允许组写入的测试运行目录。Unix socket、更新元数据与私有运行文件测试会主动拒绝不安全的路径；测试目录应以 `umask 022` 或更严格的权限创建。

原生记忆端到端测试覆盖真实网关的权限、候选调度、执行计划、模型指令、原生 JSON、成功候选状态与明确停止重试策略下的上游错误响应；执行端使用本地测试服务器，实际账户网络可用性须在部署现场单独验证。
