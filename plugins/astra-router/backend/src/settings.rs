//! The settings page receives public account/key projections only.
use super::*;
use gateway_plugin_sdk::{
    call::{
        data::AccessQuery,
        host::{
            self, AuthListRequest, AuthListResult, KeyListRequest, StateGetRequest, StateGetResult,
            StatePutRequest, StatePutResult,
        },
        management::*,
    },
    client::{HostClient, SessionError, TypedCall},
};
use serde_json::json;
use tokio::sync::Mutex as AsyncMutex;

pub fn registration() -> ManagementRegistration {
    ManagementRegistration {
        routes: ["snapshot", "save"]
            .map(|path| ManagementRoute {
                method: "POST".into(),
                path: format!("api/{path}"),
                request_content_types: vec!["application/json".into()],
                response_content_types: vec!["application/json".into()],
            })
            .into(),
        resources: ["web/index.html", "web/app.js", "web/app.css"]
            .map(|path| ManagementResource {
                path: path.into(),
                public: false,
            })
            .into(),
        pages: vec![ManagementPage {
            id: "codex-astra-router".into(),
            title: "分流设置".into(),
            description: Some("公益账号、可用密钥与模型名称".into()),
            entry: "web/index.html".into(),
            icon: None,
        }],
        callbacks: vec![],
    }
}

fn bad(message: &str) -> PluginFault {
    PluginFault::new(ErrorCode::InvalidInput, message)
}
fn conflict() -> PluginFault {
    PluginFault::new(
        ErrorCode::Conflict,
        "设置已在其他页面更新，请重新读取后再保存。",
    )
}

// Preserve old IDs, including stale references, but never echo a misplaced credential.
pub(super) fn legacy(v: &Value) -> Config {
    let id = |name: &str, fallback: &str| {
        v[name]
            .as_str()
            .filter(|v| valid_id(v))
            .unwrap_or(fallback)
            .to_owned()
    };
    let list = |name: &str| {
        v[name]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|v| valid_id(v))
            .map(str::to_owned)
            .collect()
    };
    let mut config = Config {
        limits: Default::default(),
        alias: id("alias", "gpt-6.3-astra-free"),
        upstream_model: id("upstreamModel", "gpt-6.3-astra"),
        display_name: v["displayName"]
            .as_str()
            .filter(|s| {
                !s.contains("sk-")
                    && !s.contains("sk_")
                    && !s.trim().is_empty()
                    && s.chars().count() <= 80
            })
            .unwrap_or("GPT-6.3 Astra · 公益")
            .into(),
        account_ids: list("accountIds"),
        client_key_ids: list("clientKeyIds"),
    };
    if config.alias.eq_ignore_ascii_case(&config.upstream_model) {
        config.alias = "astra-community".into();
        if config.alias.eq_ignore_ascii_case(&config.upstream_model) {
            config.alias = "astra-community-alt".into();
        }
        config.client_key_ids.clear();
    }
    if config.account_ids.is_empty() {
        config.client_key_ids.clear();
    }
    config
}

#[derive(Serialize)]
struct Choice {
    id: String,
    name: String,
    enabled: bool,
}
fn choice(id: String, name: String, enabled: bool) -> Choice {
    let name = if name.trim().is_empty() || name.contains("sk-") || name.contains("sk_") {
        "未命名".into()
    } else {
        name
    };
    Choice { id, name, enabled }
}

async fn directory(client: &HostClient) -> Result<(Vec<Choice>, Vec<Choice>), PluginFault> {
    let mut accounts = vec![];
    let mut keys = vec![];
    for account in [true, false] {
        let mut cursor = None;
        let mut seen = HashSet::new();
        loop {
            let next = if account {
                let q = AuthListRequest {
                    provider_id: Some("openai".into()),
                    cursor,
                    limit: 200,
                };
                let result = client
                    .call(
                        host::AUTH_LIST,
                        json!({}),
                        serde_json::to_vec(&q).map_err(|_| denied())?,
                    )
                    .await
                    .map_err(SessionError::into_plugin_fault)?;
                let page: AuthListResult =
                    serde_json::from_slice(&result.payload).map_err(|_| denied())?;
                accounts.extend(
                    page.accounts
                        .into_iter()
                        .filter(|a| a.provider_id == "openai" && a.authentication_kind == "api_key")
                        .map(|a| choice(a.account_id, a.name, a.enabled)),
                );
                page.next_cursor
            } else {
                let page = client
                    .list_keys(KeyListRequest { cursor, limit: 200 })
                    .await?;
                keys.extend(
                    page.keys
                        .into_iter()
                        .map(|k| choice(k.id, k.name, k.enabled)),
                );
                page.next_cursor
            };
            let Some(next) = next else { break };
            if !seen.insert(next.clone()) || seen.len() > 100 {
                return Err(bad("目录分页异常，请刷新后重试。"));
            }
            cursor = Some(next);
        }
    }
    Ok((accounts, keys))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    version: Option<u64>,
    config: Config,
}

struct Snapshot {
    config: Arc<Config>,
    version: Option<u64>,
}
pub struct Settings {
    initial: Config,
    pub(super) active: Arc<Active>,
    cache: AsyncMutex<Option<Snapshot>>,
}

fn validate_selection(
    cfg: &Config,
    old: &Config,
    accounts: &[Choice],
    keys: &[Choice],
) -> Result<(), PluginFault> {
    cfg.validate().map_err(bad)?;
    if cfg.display_name.contains("sk-") || cfg.display_name.contains("sk_") {
        return Err(bad("显示名不能包含密钥。"));
    }
    if cfg
        .account_ids
        .iter()
        .any(|id| !accounts.iter().any(|a| &a.id == id))
    {
        return Err(bad(
            "账号已移除或类型不匹配。请刷新并重新选择 OpenAI API Key 账号。",
        ));
    }
    if cfg
        .client_key_ids
        .iter()
        .any(|id| !keys.iter().any(|k| &k.id == id && k.enabled))
    {
        return Err(bad("客户端密钥已停用或移除。请刷新后重新选择。"));
    }
    if accounts
        .iter()
        .any(|a| a.enabled && old.account_ids.contains(&a.id) && !cfg.account_ids.contains(&a.id))
    {
        return Err(bad(
            "请先在 CPR 账号管理中停用要移出的公益账号，以免它进入自有池。",
        ));
    }
    Ok(())
}

impl Settings {
    pub fn new(initial: &Value) -> Self {
        Self {
            initial: legacy(initial),
            active: Arc::default(),
            cache: AsyncMutex::new(None),
        }
    }
    async fn read(&self, client: &HostClient) -> Result<Snapshot, PluginFault> {
        let q = StateGetRequest {
            namespace: "routing".into(),
            key: "current".into(),
        };
        let reply = client
            .call(host::STATE_GET, json!(q), vec![])
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let result: StateGetResult = serde_json::from_value(reply.result).map_err(|_| denied())?;
        match result.record {
            Some(r) => {
                let cfg: Config = serde_json::from_value(r.value).map_err(|_| denied())?;
                cfg.validate().map_err(bad)?;
                Ok(Snapshot {
                    config: Arc::new(cfg),
                    version: Some(r.version),
                })
            }
            None => Ok(Snapshot {
                config: Arc::new(self.initial.clone()),
                version: None,
            }),
        }
    }
    pub async fn current(&self, client: &HostClient) -> Result<Arc<Config>, PluginFault> {
        let mut slot = self.cache.lock().await;
        if slot.is_none() {
            *slot = Some(self.read(client).await?);
        }
        Ok(slot.as_ref().ok_or_else(denied)?.config.clone())
    }
    pub async fn router(&self, client: &HostClient, id: &str) -> Result<Router, PluginFault> {
        let config = match self.active.frozen(id) {
            Some(frozen) => frozen,
            None => self.current(client).await?,
        };
        Ok(Router {
            config,
            active: self.active.clone(),
        })
    }
    async fn dispatch(&self, call: &TypedCall<ManagementRequest>) -> Result<Value, PluginFault> {
        if call.request.method != "POST"
            || !matches!(call.request.path.as_str(), "api/snapshot" | "api/save")
        {
            return Err(denied());
        }
        let client = &call.host;
        let (accounts, keys) = directory(client).await?;
        let update = if call.request.path == "api/save" {
            Some(
                serde_json::from_slice::<Update>(&call.payload)
                    .map_err(|_| bad("设置不完整，请检查模型、账号和密钥。"))?,
            )
        } else {
            None
        };
        let before = self.read(client).await?;
        if let Some(ref update) = update {
            if serde_json::to_vec(&update.config)
                .map_err(|_| denied())?
                .len()
                > 65536
            {
                return Err(bad("设置超过 64 KiB，请减少站点或账号。"));
            }
            if update.version != before.version {
                return Err(conflict());
            }
            let cfg = &update.config;
            validate_selection(cfg, &before.config, &accounts, &keys)?;
            for id in &cfg.client_key_ids {
                let result = client
                    .check_access(AccessQuery {
                        client_key_id: id.clone(),
                        account_ids: cfg.account_ids.iter().cloned().collect(),
                        upstream_model: Some(cfg.upstream_model.clone()),
                    })
                    .await
                    .map_err(|_| bad("无法核对密钥权限，请检查密钥是否启用及其账号分组。"))?;
                if result.client_key_id != *id
                    || !result
                        .accounts
                        .iter()
                        .any(|a| a.allowed && cfg.account_ids.contains(&a.account_id))
                {
                    return Err(bad(
                        "有密钥无权使用所选账号或上游模型。请检查 CPR 密钥的分组和模型白名单。",
                    ));
                }
            }
        }
        let mut slot = self.cache.lock().await;
        if slot.as_ref().is_some_and(|s| s.version > before.version) {
            return Err(conflict());
        }
        let snapshot = if let Some(Update { version, config }) = update {
            let q = StatePutRequest {
                namespace: "routing".into(),
                key: "current".into(),
                expected_version: version,
                value: json!(config),
            };
            // If the acknowledgement is lost, force the next call to read the committed record.
            *slot = None;
            let reply = client
                .call(host::STATE_PUT, json!(q), vec![])
                .await
                .map_err(SessionError::into_plugin_fault)?;
            let result: StatePutResult =
                serde_json::from_value(reply.result).map_err(|_| denied())?;
            Snapshot {
                config: Arc::new(config),
                version: Some(result.version),
            }
        } else {
            before
        };
        let value = json!({"config":&*snapshot.config,"version":snapshot.version,"accounts":accounts,"keys":keys,"activity":self.active.stations.view(&snapshot.config.limits)});
        *slot = Some(snapshot);
        Ok(value)
    }
    pub async fn manage(
        &self,
        call: TypedCall<ManagementRequest>,
    ) -> Result<TypedReply<ManagementResponse>, PluginFault> {
        let (status, body) = match self.dispatch(&call).await {
            Ok(data) => (200, data),
            Err(e) if e.code == ErrorCode::Conflict => (409, json!({"error":conflict().message})),
            Err(e) if e.code == ErrorCode::InvalidInput => (400, json!({"error":e.message})),
            Err(_) => (
                502,
                json!({"error":"无法确认宿主设置，请重新读取并核对保存结果。"}),
            ),
        };
        Ok(TypedReply::new(ManagementResponse {
            status,
            content_type: "application/json".into(),
            headers: vec![],
        })
        .with_payload(serde_json::to_vec(&body).map_err(|_| denied())?))
    }
}
