# Codex 官方模型目录

`GET /codex/models` 返回随 Aether 发布的固定 Codex 模型目录。该入口使用现有 Aether API Key 鉴权及 `openai:responses` 格式权限，响应为 `application/json`。

目录直接来自仓库中的 `apps/aether-gateway/src/handlers/public/support/models/codex_models.json`。请求不依赖上游账号在线状态或候选模型查询，也不按 Aether 模型映射裁剪或改写元数据。实际推理请求仍执行原有模型权限与路由规则。

## 客户端版本

`client_version` 是可选参数，不用于选择或过滤这份目录。以下请求返回相同 JSON：

```text
GET /codex/models
GET /codex/models?client_version=0.177.3
GET /codex/models?client_version=1.0.0
GET /codex/models?client_version=preview
```

官方卡片中的 `minimal_client_version` 等能力字段原样保留；客户端仍可自行判断其功能兼容性。更新快照不需要修改请求版本白名单。

## 配置 Codex

在已有的 provider 表中设置完整目录 URL，并保留原有推理地址与鉴权配置：

```toml
[model_providers.aether]
name = "OpenAI"
base_url = "https://aether.fawney.fun/v1"
model_catalog_url = "https://aether.fawney.fun/codex/models"
wire_api = "responses"
requires_openai_auth = false
env_key = "AETHER_API_KEY"

[features]
api_key_model_discovery = true
```

示例中的 `AETHER_API_KEY` 应由启动 Codex 的环境提供；已有其他鉴权方式时继续使用原配置。移除有效的 `model_catalog_json` 配置，否则本地目录文件会优先于远程 URL。修改客户端配置后重启客户端。

## 拉取与开通 GPT-6.3 Astra

| 入口 | 如何取得 `gpt-6.3-astra` |
| --- | --- |
| 管理端拉取上游模型 | Codex 原生目录按 `models[].slug` 或 `id` 解析，OpenAI 兼容目录按 `data[].id` 解析。账号有权限、上游已返回时即可拉到。Codex 模型卡标注最低客户端版本为 `0.177.0`。若页面提示动态目录不可用，列表来自内置回退，无法据此确认账号权限。 |
| `/v1/models` | 返回当前密钥可用的全局模型。刷新上游后仍需创建或关联全局模型、配置提供商映射和价格，并检查账号、密钥和路由组权限。 |
| `/v1/models?client_version=0.177.3` | 动态目录只投影已授权的 Codex 路由。保留上游模型卡和服务档位，模型名按映射返回。普通 OpenAI 兼容来源不会生成 Codex 卡。 |
| `/codex/models` | 固定目录含 6.3。能在客户端选择不代表已开通推理权限。 |

### 推理和速度

- [GPT-6.3 Astra](https://developers.openai.com/api/docs/models/gpt-6.3-astra) 的固定档位有 `low`、`medium`、`high`、`xhigh`、`max`。Chat 使用 `reasoning_effort`，Responses 使用 `reasoning.effort`。模型指令开启后支持相应后缀，如 `gpt-6.3-astra-max-fast`。
- Codex 选择 `persistent` 时使用客户端的持续执行能力，线上字段是 `reasoning.effort="disabled"`。Aether 在 6.3 上按 `persistent` 匹配模型映射并记录用量。Codex 选择 `ultra` 时，普通推理请求按模型卡的 `multi_agent_reasoning_effort` 执行，6.3 当前为 `xhigh`。网关不负责启动客户端多代理或执行循环。详见 [Codex 源码](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/protocol/src/openai_models/reasoning_effort.rs)。
- [公开 Responses API 的持续推理](https://developers.openai.com/api/docs/guides/persistent-reasoning) 使用 `reasoning.experimental.persistent.deadline="24h"` 和 `tools` 中的 `{"type":"clock"}`，省略固定 effort。长任务可能消耗较多额度。显式发送 `reasoning.effort="persistent"` 或启用模型指令后使用 `gpt-6.3-astra-persistent`，网关会按最终 Responses 上游展开预设。Codex 上游使用 `disabled`，常规 Responses 上游补齐 deadline 和 clock，保留已有工具，不自动开启后台任务。直接发送 `disabled` 不会启动公开 API 长任务。
- [Ultrafast](https://developers.openai.com/api/docs/guides/ultrafast-mode) 是单独的 `service_tier="ultrafast"`。启用模型指令后也可以使用 `gpt-6.2-sol-max-ultrafast`。Fast 对应 `priority`。6.3 仅提供 Fast 加速，不能使用 `-ultrafast`。显式传入的服务档位由上游裁定，网关不自动降档。
- 管理端可独立设置 `processing_tiers.ultrafast` 的价格或倍率。倍率逐档应用到 Standard 价格，未配置时沿用 Standard 回退规则。用量和结算以发往上游的请求档位为准，不根据响应补推。已保存的后缀白名单需单独勾选新增后缀。

会话内切换档位时，客户端可能继续发送初始的顶层强度。当前路由和用量记录对更新项的处理见[会话内推理强度切换](codex-cli-alignment.md#会话内推理强度切换)。

### 与其他网关的兼容性

- [CPA 的目录适配提案](https://github.com/router-for-me/CLIProxyAPI/pull/9018)保留客户端选项，[服务档位转换](https://github.com/router-for-me/CLIProxyAPI/commit/c5e4a6d61331dc9f5fde088a11f76b75a49db96b)单独处理 Codex 的 `ultrafast`。Aether 依据最终上游协议转换预设，保留客户端显式指定的服务档位。
- [Sub2API 的 6.2 账号权限处理](https://github.com/Wei-Shaw/sub2api/commit/2d20707f16dcd5d2d692a9535370dbbdb9b8b6f0)区分不同 Pro 方案。Aether 动态目录直接使用账号返回的模型卡，不根据套餐名称推断权限。
- Magpie 分别处理 [Ultra 推理预设](https://github.com/yetone/magpie/commit/344253c4e2d3bb0dc7900196a91bb7e03f47e944)和[按上游模型 ID 识别 Ultrafast 权限](https://github.com/yetone/magpie/commit/8b2d651d2ce31718b2a18559812f5be48f00000e)。Aether 保持现有账号路由顺序，混合账号池需要确保目标账号具备相应权限。网关不会在账号缺少 Ultrafast 时改发 Fast。

## 快照来源与更新

2026-12-12 的固定目录包含 13 个模型。原有 12 张卡来自 2026-11-18 的官方端点。

```text
https://chatgpt.com/backend-api/codex/models?client_version=0.169.0
```

新卡来自 [OpenAI Codex #67276](https://github.com/openai/codex/commit/219674a394f68f29af6b2a10225c5bd176c9b74c) 的 `codex-rs/models-manager/models.json`，包含持续推理说明。原有卡片的优先级顺延。固定目录按公开 API 支持范围为 `gpt-6-astra`、`gpt-6.1-sol`、`gpt-6.2-astra`、`gpt-6.2-sol` 补充 Ultrafast 选项。实际可用性仍受账号、地区和上游限制。动态目录没有这项补充。

更新时从已授权的上游或公开 Codex 仓库获取模型卡，核对服务档位、版本和优先级，只保留 `{"models": [...]}`，再构建和发布 Aether。不要复制本地缓存里的身份信息、令牌或请求头。离线能力文件 `crates/aether-ai/formats/src/formats/openai/responses/codex_model_capabilities.json` 取自同一公开提交的 `models` 数组，排除 `model_messages` 和 `available_in_plans`。经核对，15 张离线能力卡与 [0.177.3 的目录](https://github.com/openai/codex/blob/rust-v0.177.3/codex-rs/models-manager/models.json)按相同规则投影后逐项相同。账号远端目录优先。

协议依据：[官方模型目录实现说明](https://learn.chatgpt.com/docs/enterprise/roll-out-a-gateway#implement-the-catalog-endpoint)。
