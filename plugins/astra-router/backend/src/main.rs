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
struct Config {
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
    fn validate(&self) -> Result<(), &'static str> {
        if !valid_id(&self.alias)
            || !valid_id(&self.upstream_model)
            || self.alias.eq_ignore_ascii_case(&self.upstream_model)
            || self.display_name.trim().is_empty()
            || self.display_name.chars().count() > 80
            || self.display_name.chars().any(char::is_control)
        {
            return Err("请填写不同的公益和上游模型 ID，并设置有效显示名");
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
                if !allowed || items.iter().any(|x| x[id] == self.alias) {
                    continue;
                }
                if let Some(mut item) = items.iter().find(|x| x[id] == self.upstream_model).cloned()
                {
                    item[id] = Value::String(self.alias.clone());
                    if list == "models" {
                        item["display_name"] = Value::String(self.display_name.clone());
                    }
                    items.push(item);
                    changed = true;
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
    Charity,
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
        if provider == "openai" && model == Some(&self.config.upstream_model) {
            if self.config.account_ids.is_empty() {
                return Some(Pool::Normal);
            }
            return requested;
        }
        if requested == Some(Pool::Charity) || model == Some(&self.config.alias) {
            return None;
        }
        Some(Pool::Normal)
    }
    fn matches(&self, pool: Pool, account: &str) -> bool {
        self.config.account_ids.contains(account) == (pool == Pool::Charity)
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
                    || (pool == Pool::Charity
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
        if self.config.account_ids.is_empty() && h.model.as_deref() != Some(&self.config.alias) {
            return next.run(request).await;
        }
        let _ticket = match h.mount {
            MiddlewareMount::Request => {
                let pool = if h.model.as_deref() == Some(&self.config.alias) {
                    if !allowed {
                        return Err(denied());
                    }
                    self.config.apply(&mut h.settings, false)?;
                    if let Some(block) = self.active.stations.blocked_for(&self.config) {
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
                    Pool::Charity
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
                if (pool == Pool::Charity && !allowed)
                    || !self.matches(pool, h.account_id.as_deref().ok_or_else(denied)?)
                {
                    return Err(denied());
                }
                if pool == Pool::Charity {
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
                                router.config.apply(&mut h.settings, true)?;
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
