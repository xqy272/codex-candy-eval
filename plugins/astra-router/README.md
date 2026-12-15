# Astra 公益分流 1.4.14

适用 CPR **3.65.0**，Linux x86_64，glibc 2.28+。使用 CPR 原生 OpenAI Responses 账号和现有网关地址。无需 CPA、独立 HTTP 服务或自定义客户端身份。

| 在 Codex 选择 | 请求的模型 ID | 允许使用的上游 |
| --- | --- | --- |
| 原有 Astra | `gpt-6.3-astra` | 自有池 |
| GPT-6.3 Astra · 公益 | `gpt-6.3-astra-free` | 公益池，上游收到 `gpt-6.3-astra` |
| 其他模型 | 原 ID | 排除配置内所有公益账号 |

## 安装与配置

1. 在 CPR 账号管理添加一个**初始停用**的 OpenAI API Key 账号。选择 Responses、HTTP 和实际的上游地址（含 `/v1`）。密钥只填在 CPR 的账号凭据中。将账号的模型白名单设成上游真实 ID `gpt-6.3-astra`，单独分组。遵循上游允许的使用范围。
2. 给自用 Client Key 授权原账号组和公益组。不要给原组屏蔽原名 Astra。未绑定分组的 Key 在 CPR 默认可访问所有账号，建议检查其他 Key 的范围。记录新增账号的 ID 和自用 Client Key 的 ID。如果页面未显示，登录管理端，在开发者工具的网络面板查看账号列表 `GET /api/admin/accounts` 和密钥列表 `GET /api/admin/client-keys` 返回的对应行 `id`。只复制 ID。
3. 进入 **插件管理 → 安装 → GitHub**，仓库填 `xqy272/codex-candy-eval`，选择 [分流安装包](https://github.com/xqy272/codex-candy-eval/releases/download/v1.4.14/cloudops.codex-astra-router-1.4.14-x86_64-unknown-linux-gnu.tar.gz)。也可以核对[摘要](https://github.com/xqy272/codex-candy-eval/releases/download/v1.4.14/cloudops.codex-astra-router-1.4.14-x86_64-unknown-linux-gnu.tar.gz.sha256)后上传。只需安装这一款。
4. 打开 **Astra 公益分流 → 设置**，按下表填写。ID 数组可填写多个，插件会把同一池内的可用账号交给 CPR 调度。下方示例中的两个 ID 需要替换。
5. 保持默认 `request`、`attempt`、`scheduling` 三项绑定，范围全部留空，失败策略均为 `reject`。不要把绑定限定在公益别名或个别 Key 上。先确认没有更早命中的调度器或冲突别名、全局映射。只运行一个分流实例。
6. 保存并确认实例正在运行，再启用公益账号、刷新模型目录。让 Codex 从原 CPR 的 `/v1/models` 读取目录。若本机固定使用静态模型清单，需要同步更新清单。新开对话选择公益模型，避免把之前的私密对话或代码发往第三方。

| 字段 | 用途 |
| --- | --- |
| `alias` | 独立的客户端 ID，建议只使用英文字母、数字、点、短横线和下划线。须避开已存在的模型及别名。 |
| `displayName` | Codex 模型列表中的显示名，可直接改为 `6.3 Astra-公益`。只显示 ID 的客户端会看到 `alias`。 |
| `upstreamModel` | 公益站实际支持的模型 ID |
| `accountIds` | 专用于该公益模型的 CPR 内部账号 ID 列表 |
| `clientKeyIds` | 获准调用该别名的 CPR 内部 Client Key ID 列表，仍受宿主账号授权约束 |

```json
{
  "alias": "gpt-6.3-astra-free",
  "displayName": "GPT-6.3 Astra · 公益",
  "upstreamModel": "gpt-6.3-astra",
  "accountIds": ["REPLACE_ACCOUNT_ID"],
  "clientKeyIds": ["REPLACE_CLIENT_KEY_ID"]
}
```

## 验收和停用

用无敏感信息的短提示分别请求原名和别名，核对 CPR 请求记录中的实际账号。停用公益账号后请求别名应失败，原名仍能使用。模型出现在目录只表示目录可见，无法证明额度或上游客户端兼容性。若上游限制交互式客户端，遵循其接入规则。插件不伪装客户端，不自动重放请求。

**停用、卸载或从配置移除账号前，先停用相应公益账号并等在途请求结束。** 分流依赖运行中的绑定，停用插件后 CPR 会按自身策略调度，未隔离的账号可能被选中。配置错误时保持账号停用，先核对 ID、宿主授权、运行状态和绑定。两个池之间切换建议新开会话，固定续接账号可能与目标池冲突。

## 工作方式与限制

插件通过公开 SDK 注册模型别名。CPR 在调度前已解析上游 ID，插件以宿主请求 ID 关联请求入口与调度，在 `next` 调用结束或取消时清理。调度仅排除候选，发送前再次检查账号。目标模型缺少请求关联时拒绝执行，因此绕过请求中间件的内部调用也可能被拒绝。插件只调整目录中已有条目的显示名和可见性，保留原模型能力。没有读取账号密钥的调用或插件私有数据库。

本版使用仓库固定的 gateway-plugin-sdk。宿主将中间件请求交给本地插件进程，分流逻辑只读取必要的模型与身份字段，不记录请求正文或头。全局绑定会参与其他请求的调度与中间件处理。仅验证了 CPR 3.65.0 及本地模拟的 Responses HTTP、SSE 和模型目录。WebSocket、其他调度插件组合、生产网关及实际第三方服务未验证。

[构建和发布](../../README.md) · [验收证据](../../docs/verification.md) · [CPR 官方工作台调度示例](https://github.com/zyycn/codex-proxy-plugins/blob/main/examples/workbench/backend/src/request/scheduler.rs)
