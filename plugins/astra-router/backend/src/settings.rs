//! 管理公益分流设置、非敏感账号目录和实例启停
mod checkins;
mod lifecycle;
use super::*;
use gateway_plugin_sdk::{
    call::{
        data::{AccessQuery, QuotaDetails, QuotaFactsQuery},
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
        routes: [
            "snapshot", "save", "switch", "quota", "outcomes", "checkins",
        ]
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
            title: "公益站管理".into(),
            description: Some("账号、签到提醒、额度、模型分流与站点保护".into()),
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
        extra_models: vec![],
        primary_account_ids: None,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    credential: Option<&'static str>,
}
fn choice(id: String, name: String, enabled: bool) -> Choice {
    let name = if name.trim().is_empty() || name.contains("sk-") || name.contains("sk_") {
        "未命名".into()
    } else {
        name
    };
    Choice {
        id,
        name,
        enabled,
        credential: None,
    }
}
fn public_credential(state: &str) -> &'static str {
    match state {
        "ready" => "ready",
        "invalid" => "invalid",
        "expired" => "expired",
        "banned" => "banned",
        _ => "unknown",
    }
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
                        .map(|a| Choice {
                            credential: Some(public_credential(&a.credential_state)),
                            ..choice(a.account_id, a.name, a.enabled)
                        }),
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AccountQuery {
    account_id: String,
}

fn quota_view(id: &str, details: QuotaDetails) -> Result<Value, PluginFault> {
    if details.account_id != id || details.schema_version != 1 {
        return Err(denied());
    }
    let Some(observed) = details.observed_at_ms else {
        return Ok(json!({"observed":null}));
    };
    let windows:Vec<_>=details.windows.iter().take(12).map(|w|json!({
        "seconds":w.window_seconds,"used":w.used_percent,"reset":w.reset_at_ms,"limited":w.limit_reached
    })).collect();
    Ok(
        json!({"observed":observed,"limited":details.limit_reached,"windows":windows,
        "balance":details.credits.as_ref().and_then(|c|c.balance.as_deref()).filter(|x| !x.is_empty() && x.len()<=48 && x.bytes().all(|b| b.is_ascii_digit() || b==b'.' || b==b'-')),
        "unlimited":details.credits.is_some_and(|c|c.unlimited)}),
    )
}

// 只在管理页主动查询时读取单账号窄事实，避免在请求链上扫描账本
async fn outcomes(host: &HostClient, account: &str) -> Result<Value, PluginFault> {
    use gateway_plugin_sdk::call::services::usage::{
        ScanUsageRecords, UsageOutcome, UsageReadFilter, UsageReadItem, UsageRecordFilter,
    };
    use std::time::{SystemTime, UNIX_EPOCH};
    let end = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| denied())?
            .as_millis(),
    )
    .map_err(|_| denied())?;
    let range = end - 3_600_000..end;
    let filter = UsageReadFilter {
        routing_group_ref: None,
        records: UsageRecordFilter {
            start_ms: range.start,
            end_ms: end,
            provider: Some("openai".into()),
            account_ref: Some(account.to_owned()),
            model: None,
            client_key_ref: None,
        },
    };
    let mut reader = host
        .scan_usage_records(ScanUsageRecords {
            filter,
            batch_size: Some(128),
        })
        .await?;
    let mut counts = [0u32; 5];
    let mut complete = false;
    let mut last_issue = None;
    let result = async {
        for _ in 0..16 {
            let Some(batch) = reader.next_batch().await? else {
                complete = true;
                break;
            };
            for item in batch.items {
                let UsageReadItem::Record(r) = item else {
                    return Err(denied());
                };
                let d = &r.data;
                if d.account_ref.as_deref() != Some(account)
                    || d.provider.as_deref() != Some("openai")
                    || !range.contains(&d.started_at_ms)
                {
                    return Err(denied());
                }
                let index = match d.outcome {
                    UsageOutcome::Succeeded => 0,
                    UsageOutcome::Failed => 1,
                    UsageOutcome::Incomplete => 2,
                    UsageOutcome::Cancelled => 3,
                    UsageOutcome::Running => 4,
                };
                counts[index] += 1;
                if matches!(index, 1..=3) {
                    last_issue = Some(d.started_at_ms);
                }
            }
        }
        Ok(())
    }
    .await;
    reader.close().await?;
    result?;
    let [success, failed, incomplete, cancelled, running] = counts;
    Ok(
        json!({"end":end,"complete":complete,"success":success,"failed":failed,"incomplete":incomplete,"cancelled":cancelled,"running":running,"lastIssue":last_issue}),
    )
}

struct Snapshot {
    retired: Option<lifecycle::Backup>,
    config: Arc<Config>,
    version: Option<u64>,
}
pub struct Settings {
    initial: Config,
    pub(super) active: Arc<Active>,
    edits: AsyncMutex<()>,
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
            edits: AsyncMutex::new(()),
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
            Some(mut r) => {
                let retired = r
                    .value
                    .as_object_mut()
                    .and_then(|v| v.remove("retired"))
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|_| denied())?;
                let cfg: Config = serde_json::from_value(r.value).map_err(|_| denied())?;
                cfg.validate().map_err(bad)?;
                Ok(Snapshot {
                    config: Arc::new(cfg),
                    version: Some(r.version),
                    retired,
                })
            }
            None => Ok(Snapshot {
                config: Arc::new(self.initial.clone()),
                version: None,
                retired: None,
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
        if call.request.method == "POST" && call.request.path == "api/checkins" {
            let config = self.read(&call.host).await?.config;
            return checkins::handle(&call.host, &call.payload, &config.account_ids).await;
        }
        if call.request.method == "POST"
            && matches!(call.request.path.as_str(), "api/quota" | "api/outcomes")
        {
            let q: AccountQuery = serde_json::from_slice(&call.payload)
                .map_err(|_| bad("请选择已保存的公益账号。"))?;
            let config = self.read(&call.host).await?.config;
            if !config.account_ids.contains(&q.account_id) {
                return Err(bad("只能查询已保存的公益账号。"));
            }
            if call.request.path == "api/outcomes" {
                return outcomes(&call.host, &q.account_id).await;
            }
            let result = call
                .host
                .quota_details(QuotaFactsQuery {
                    account_id: q.account_id.clone(),
                })
                .await?;
            return quota_view(&q.account_id, result);
        }
        if call.request.method != "POST"
            || !matches!(
                call.request.path.as_str(),
                "api/snapshot" | "api/save" | "api/switch"
            )
        {
            return Err(denied());
        }
        let _edit = self.edits.lock().await;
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
        if call.request.path == "api/switch" {
            return self.switch(call, before, &accounts).await;
        }
        if let Some(ref update) = update {
            if before.retired.is_some() {
                return Err(bad("请先恢复请求绑定再编辑分流设置"));
            }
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
            for route in cfg.routes() {
                for id in &cfg.client_key_ids {
                    let result = client
                        .check_access(AccessQuery {
                            client_key_id: id.clone(),
                            account_ids: route.accounts.iter().cloned().collect(),
                            upstream_model: Some(route.upstream.into()),
                        })
                        .await
                        .map_err(|_| bad("无法核对密钥权限，请检查密钥是否启用及其账号分组。"))?;
                    if result.client_key_id != *id
                        || !result
                            .accounts
                            .iter()
                            .any(|a| a.allowed && route.accounts.contains(&a.account_id))
                    {
                        return Err(bad(
                            "有密钥无权使用所选账号或上游模型。请检查 CPR 密钥的分组和模型白名单。",
                        ));
                    }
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
                retired: None,
            }
        } else {
            before
        };
        let lifecycle = lifecycle::status(call, &snapshot, &accounts).await?;
        let value = json!({"lifecycle":lifecycle,"config":&*snapshot.config,"version":snapshot.version,"accounts":accounts,"keys":keys,"activity":self.active.stations.view(&snapshot.config.limits)});
        *slot = Some(snapshot);
        Ok(value)
    }
    pub async fn manage(
        &self,
        call: TypedCall<ManagementRequest>,
    ) -> Result<TypedReply<ManagementResponse>, PluginFault> {
        let (status, body) = match self.dispatch(&call).await {
            Ok(data) => (200, data),
            Err(e) if e.code == ErrorCode::Conflict && call.request.path == "api/checkins" => (
                409,
                json!({"error":"日期或签到记录已更新，请刷新签到记录。"}),
            ),
            Err(e) if e.code == ErrorCode::Conflict => (409, json!({"error":conflict().message})),
            Err(e) if e.code == ErrorCode::InvalidInput => (400, json!({"error":e.message})),
            Err(_) if call.request.path == "api/switch" => (
                502,
                json!({"error":"切换结果未确认，请刷新列表核对账号和绑定"}),
            ),
            Err(_) if call.request.path == "api/checkins" => (
                502,
                json!({"error":"无法确认签到记录，请刷新签到记录后核对。"}),
            ),
            Err(_) if call.request.path == "api/outcomes" => {
                (502, json!({"error":"暂时无法读取 CPR 请求记录。"}))
            }
            Err(_) if call.request.path == "api/quota" => {
                (502, json!({"error":"无法读取 CPR 额度快照，请稍后再试。"}))
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_public_credential_labels_are_exposed() {
        for label in ["ready", "expired", "invalid", "banned"] {
            assert_eq!(public_credential(label), label);
        }
        assert_eq!(public_credential("unexpected host detail"), "unknown");
        assert!(
            json!(choice("id".into(), "key".into(), true))
                .get("credential")
                .is_none()
        );
    }
    #[test]
    fn quota_requires_matching_observation_and_preserves_decimal_text() {
        let mut facts:QuotaDetails=serde_json::from_value(json!({"schema_version":1,"account_id":"x","observed_at_ms":null,"limit_reached":false,"windows":[],"credits":{"has_credits":true,"unlimited":false,"balance":"0.000001"}})).unwrap();
        assert!(quota_view("other", facts.clone()).is_err());
        assert_eq!(
            quota_view("x", facts.clone()).unwrap(),
            json!({"observed":null})
        );
        facts.observed_at_ms = Some(1000);
        assert_eq!(quota_view("x", facts).unwrap()["balance"], "0.000001");
    }
}
