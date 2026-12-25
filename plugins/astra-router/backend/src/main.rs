use gateway_plugin_sdk::{
    ErrorCode, Manifest, PluginFault,
    call::{
        middleware::MiddlewareMount,
        policy::{AccountScheduleDecision as Decision, AccountScheduleRequest},
    },
    client::{
        MiddlewareCall, MiddlewareResult, PluginBuilder, PluginSession, RequestCall, SessionConfig,
        TypedReply, methods,
    },
};
use serde::{Deserialize, Serialize};
mod catalog;
mod policy;
mod settings;
mod transport;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    sync::{Arc, Mutex},
};

const MANIFEST: &[u8] = include_bytes!("../../plugin.json");

#[cfg(test)]
mod tests;

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExtraModel {
    alias: String,
    display_name: String,
    upstream_model: String,
    account_ids: HashSet<String>,
}

#[derive(Clone, Copy)]
struct Route<'a> {
    alias: &'a str,
    display: &'a str,
    upstream: &'a str,
    accounts: &'a HashSet<String>,
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    extra_models: Vec<ExtraModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    primary_account_ids: Option<HashSet<String>>,
    alias: String,
    display_name: String,
    upstream_model: String,
    account_ids: HashSet<String>,
    client_key_ids: HashSet<String>,
    #[serde(default, skip_serializing_if = "policy::Limits::empty")]
    limits: policy::Limits,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with("__")
        && !id.starts_with("sk-")
        && !id.starts_with("sk_")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl Config {
    fn routes(&self) -> impl Iterator<Item = Route<'_>> {
        std::iter::once(Route {
            alias: &self.alias,
            display: &self.display_name,
            upstream: &self.upstream_model,
            accounts: self
                .primary_account_ids
                .as_ref()
                .unwrap_or(&self.account_ids),
        })
        .chain(self.extra_models.iter().map(|m| Route {
            alias: &m.alias,
            display: &m.display_name,
            upstream: &m.upstream_model,
            accounts: &m.account_ids,
        }))
    }
    fn route_index(&self, alias: &str) -> Option<usize> {
        self.routes().position(|r| r.alias == alias)
    }
    fn validate(&self) -> Result<(), &'static str> {
        if self.extra_models.len() > 7
            || (!self.extra_models.is_empty() && self.primary_account_ids.is_none())
        {
            return Err("最多配置 8 个公益模型，多模型需明确主模型的账号范围");
        }
        let mut aliases = HashSet::new();
        for route in self.routes() {
            if !valid_id(route.alias)
                || !valid_id(route.upstream)
                || !aliases.insert(route.alias.to_ascii_lowercase())
                || self
                    .routes()
                    .any(|other| other.upstream.eq_ignore_ascii_case(route.alias))
            {
                return Err("公益别名不能重复或与任一上游模型 ID 相同");
            }
            if route.display.trim().is_empty()
                || route.display.chars().count() > 80
                || route.display.chars().any(char::is_control)
                || route.display.contains("sk-")
                || route.display.contains("sk_")
            {
                return Err("请填写有效的模型显示名称，不要填写密钥");
            }
            if route.accounts.is_empty() || !route.accounts.is_subset(&self.account_ids) {
                return Err("请为每个模型指定已勾选的公益账号");
            }
        }
        for ids in [&self.account_ids, &self.client_key_ids] {
            if !(1..=128).contains(&ids.len()) || !ids.iter().all(|s| valid_id(s)) {
                return Err("请填写 CPR 账号和 Client Key 的 ID，禁止填写密钥");
            }
        }
        self.limits.validate(&self.account_ids)
    }

    // Derive the alias from a visible upstream entry, preserving its capability metadata.
    fn label(&self, bytes: &mut Vec<u8>, allowed: bool) -> Result<(), PluginFault> {
        let invalid = || PluginFault::new(ErrorCode::InvalidInput, "模型目录格式不正确");
        let mut doc: Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        let mut changed = false;
        for (list, id) in [("models", "slug"), ("data", "id")] {
            if let Some(items) = doc.get_mut(list).and_then(Value::as_array_mut) {
                for route in self.routes() {
                    if !allowed || items.iter().any(|x| x[id] == route.alias) {
                        continue;
                    }
                    if let Some(mut item) = items.iter().find(|x| x[id] == route.upstream).cloned()
                    {
                        item[id] = Value::String(route.alias.into());
                        if list == "models" {
                            item["display_name"] = Value::String(route.display.into());
                        }
                        items.push(item);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            *bytes = serde_json::to_vec(&doc).map_err(|_| invalid())?;
        }
        Ok(())
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Pool {
    Normal,
    Charity(usize),
}

// CPR 3.65 passes the resolved model to schedule/attempt. Keep the original choice
// only while the request's next() is live. No headers, bodies or credentials are kept.
#[derive(Default)]
struct Active {
    requests: Mutex<HashMap<String, (Pool, Arc<Config>)>>,
    attempts: policy::Attempts,
    stations: policy::Stations,
}
struct Ticket<'a> {
    active: &'a Active,
    id: String,
}
impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.active.requests.lock() {
            self.active.attempts.clear(&self.id);
            active.remove(&self.id);
        }
    }
}
fn denied() -> PluginFault {
    PluginFault::new(ErrorCode::Rejected, "公益模型请求与账号范围不匹配")
}
impl Active {
    fn enter(&self, id: &str, pool: Pool, config: Arc<Config>) -> Result<Ticket<'_>, PluginFault> {
        let mut active = self.requests.lock().map_err(|_| denied())?;
        if id.is_empty() {
            return Err(denied());
        }
        match active.entry(id.to_owned()) {
            Entry::Vacant(slot) => {
                slot.insert((pool, config));
                Ok(Ticket {
                    active: self,
                    id: id.into(),
                })
            }
            Entry::Occupied(_) => Err(denied()),
        }
    }
    fn lookup(&self, id: &str) -> Option<Pool> {
        self.requests.lock().ok()?.get(id).map(|v| v.0)
    }
    fn frozen(&self, id: &str) -> Option<Arc<Config>> {
        self.requests.lock().ok()?.get(id).map(|v| v.1.clone())
    }
}

struct Router {
    config: Arc<Config>,
    active: Arc<Active>,
}

impl Router {
    fn pool(&self, id: &str, provider: &str, model: Option<&str>) -> Option<Pool> {
        let requested = self.active.lookup(id);
        if let Some(Pool::Charity(index)) = requested {
            let route = self.config.routes().nth(index)?;
            return (provider == "openai" && model == Some(route.upstream))
                .then_some(Pool::Charity(index));
        }
        if model.is_some_and(|id| self.config.route_index(id).is_some()) {
            return None;
        }
        if provider == "openai"
            && !self.config.account_ids.is_empty()
            && self.config.routes().any(|r| Some(r.upstream) == model)
        {
            return requested;
        }
        Some(Pool::Normal)
    }
    fn matches(&self, pool: Pool, account: &str) -> bool {
        match pool {
            Pool::Normal => !self.config.account_ids.contains(account),
            Pool::Charity(i) => self
                .config
                .routes()
                .nth(i)
                .is_some_and(|r| r.accounts.contains(account)),
        }
    }
    fn schedule(&self, req: &AccountScheduleRequest) -> Decision {
        let Some(pool) = self.pool(&req.request_id, &req.provider, req.model.as_deref()) else {
            return Decision::Reject;
        };
        let exclude_account_ids: Vec<_> = req
            .candidates
            .iter()
            .filter(|c| {
                !self.matches(pool, &c.account_id)
                    || (matches!(pool, Pool::Charity(_))
                        && !self.permitted(&req.request_id, &c.account_id, false))
            })
            .map(|c| c.account_id.clone())
            .collect();
        if exclude_account_ids.len() == req.candidates.len() {
            Decision::Reject
        } else if exclude_account_ids.is_empty() {
            Decision::Delegate
        } else {
            Decision::DelegateFiltered {
                exclude_account_ids,
            }
        }
    }

    async fn handle(
        &self,
        call: RequestCall,
    ) -> Result<gateway_plugin_sdk::client::MiddlewareResponse, PluginFault> {
        let RequestCall {
            mut request, next, ..
        } = call;
        let h = &mut request.head;
        let allowed = self.config.client_key_ids.contains(&h.client_key_id);
        let route_index = h
            .model
            .as_deref()
            .and_then(|id| self.config.route_index(id));
        if self.config.account_ids.is_empty() && route_index.is_none() {
            return next.run(request).await;
        }
        let _ticket = match h.mount {
            MiddlewareMount::Request => {
                let pool = if let Some(index) = route_index {
                    if !allowed {
                        return Err(denied());
                    }
                    self.config.apply(&mut h.settings, Some(index))?;
                    if let Some(block) = self.active.stations.blocked_for(&self.config, index) {
                        use gateway_plugin_sdk::{
                            call::middleware::{
                                MiddlewareBodyFrame, MiddlewareBodyFraming, MiddlewareTransport,
                            },
                            client::{MiddlewareBody, MiddlewareResponse},
                        };
                        let (status, payload): (u16, &[u8]) = if block == policy::Block::Paused {
                            (403, br#"{"error":{"message":"All community sites are paused.","type":"permission_error","code":"community_sites_paused"}}"#)
                        } else {
                            (429, br#"{"error":{"message":"All active community sites are rate limited.","type":"rate_limit_error","code":"community_rate_limited"}}"#)
                        };
                        // CPR 3.65 requires RawBytes for non-2xx HTTP responses,
                        // even when the payload is JSON and the request uses SSE.
                        let framing = match h.transport {
                            MiddlewareTransport::WebSocket => MiddlewareBodyFraming::JsonDocument,
                            _ => MiddlewareBodyFraming::RawBytes,
                        };
                        let body = MiddlewareBody::from_frames(
                            framing,
                            vec![MiddlewareBodyFrame::new(payload.to_vec(), true)],
                        );
                        let mut response =
                            MiddlewareResponse::direct(h.protocol.clone(), status, vec![], body);
                        if let policy::Block::Wait(seconds) = block {
                            response.append_header("retry-after", seconds.to_string().into_bytes());
                        }
                        response.append_header("content-type", b"application/json".to_vec());
                        return Ok(response);
                    }
                    Pool::Charity(index)
                } else {
                    Pool::Normal
                };
                Some(
                    self.active
                        .enter(&h.request_id, pool, self.config.clone())?,
                )
            }
            MiddlewareMount::Attempt => {
                let pool = self
                    .pool(
                        &h.request_id,
                        h.provider.as_deref().ok_or_else(denied)?,
                        h.model.as_deref(),
                    )
                    .ok_or_else(denied)?;
                if (matches!(pool, Pool::Charity(_)) && !allowed)
                    || !self.matches(pool, h.account_id.as_deref().ok_or_else(denied)?)
                {
                    return Err(denied());
                }
                if matches!(pool, Pool::Charity(_)) {
                    let account = h.account_id.as_deref().ok_or_else(denied)?;
                    let index = h.attempt_index.ok_or_else(denied)?;
                    if !self.permitted(&h.request_id, account, true) {
                        return Err(denied());
                    }
                    if !self.config.limits.sites.is_empty()
                        || self.config.limits.recovery_seconds.is_some()
                    {
                        self.active.attempts.mark(&h.request_id, account, index)?;
                    }
                }
                None
            }
        };
        // Attempt middleware returns a stream handle. Its initial 200 does not
        // imply an upstream success. Only the retry callback supplies error facts.
        next.run(request).await
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let session = PluginSession::accept(
        tokio::io::stdin(),
        tokio::io::stdout(),
        SessionConfig::default(),
    )
    .await?;
    let manifest = Manifest::from_author_slice(MANIFEST)?;
    let h = session.handshake();
    if h.plugin_id != manifest.plugin_id()? || h.contributes != manifest.contributes {
        return Err("插件握手不匹配".into());
    }
    let settings = Arc::new(settings::Settings::new(&h.configuration));
    let admin = settings.clone();
    let scheduler = settings.clone();
    let retries = settings.clone();
    let catalogs = Arc::new(catalog::Catalogs::default());
    let plugin = PluginBuilder::from_json(MANIFEST)?
        .management(settings::registration(), move |call| {
            let admin = admin.clone();
            async move { admin.manage(call).await }
        })?
        .middleware(move |call: MiddlewareCall| {
            let settings = settings.clone();
            let catalogs = catalogs.clone();
            async move {
                match call {
                    MiddlewareCall::Http(http) => transport::http(*http, &catalogs, &settings)
                        .await
                        .map(MiddlewareResult::Http),
                    MiddlewareCall::Request(mut request) => {
                        let h = &mut request.request.head;
                        let router = settings.router(&request.host, &h.request_id).await?;
                        if h.mount == MiddlewareMount::Request
                            && h.endpoint == "/v1/models"
                            && h.operation == "query"
                        {
                            if !catalogs.authorize(&h.headers, &h.client_key_id, &router.config)?
                                && router.config.client_key_ids.contains(&h.client_key_id)
                                && !router.config.account_ids.is_empty()
                            {
                                router.config.apply(&mut h.settings, None)?;
                            }
                            return request
                                .next
                                .run(request.request)
                                .await
                                .map(MiddlewareResult::Request);
                        }
                        router.handle(*request).await.map(MiddlewareResult::Request)
                    }
                    other => other.forward().await,
                }
            }
        })?
        .on(methods::RETRY_DECISION, move |call| {
            let active = retries.active.clone();
            async move {
                let decision = if let Some(config) = active.frozen(&call.request.request_id) {
                    Router { active, config }.retry(&call.request)
                } else {
                    gateway_plugin_sdk::call::policy::RetryDecision::Delegate
                };
                Ok(TypedReply::new(decision))
            }
        })?
        .on(methods::SCHEDULE_ACCOUNT, move |call| {
            let settings = scheduler.clone();
            async move {
                let router = settings
                    .router(&call.host, &call.request.request_id)
                    .await?;
                Ok(TypedReply::new(router.schedule(&call.request)))
            }
        })?
        .build()?;
    session.run(plugin).await?;
    Ok(())
}
