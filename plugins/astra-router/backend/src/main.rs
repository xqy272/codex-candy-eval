use gateway_plugin_sdk::{
    ErrorCode, Manifest, PluginFault,
    call::{
        catalog::{ModelAlias, ModelCatalogRegistrationV2},
        middleware::MiddlewareMount,
        policy::{AccountScheduleDecision as Decision, AccountScheduleRequest},
    },
    client::{PluginBuilder, PluginSession, RequestCall, SessionConfig, TypedReply, methods},
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    sync::{Arc, Mutex},
};

const MANIFEST: &[u8] = include_bytes!("../../plugin.json");

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    alias: String,
    display_name: String,
    upstream_model: String,
    account_ids: HashSet<String>,
    client_key_ids: HashSet<String>,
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
        Ok(())
    }

    fn catalog(&self) -> ModelCatalogRegistrationV2 {
        ModelCatalogRegistrationV2 {
            aliases: vec![ModelAlias {
                id: self.alias.clone(),
                model: self.upstream_model.clone(),
                provider: "openai".into(),
            }],
            models: vec![],
        }
    }

    // Only annotate a host-visible alias. Never manufacture an entitlement or model capabilities.
    fn label(&self, bytes: &mut Vec<u8>, allowed: bool) -> Result<(), PluginFault> {
        let invalid = || PluginFault::new(ErrorCode::InvalidInput, "模型目录格式不正确");
        let mut doc: Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        let mut changed = false;
        for (list, id) in [("models", "slug"), ("data", "id")] {
            if let Some(items) = doc.get_mut(list).and_then(Value::as_array_mut) {
                items.retain_mut(|item| {
                    if item[id] != self.alias {
                        return true;
                    }
                    if !allowed {
                        changed = true;
                        return false;
                    }
                    if list == "models" {
                        item["display_name"] = Value::String(self.display_name.clone());
                        changed = true;
                    }
                    true
                });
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
struct Active(Mutex<HashMap<String, Pool>>);
struct Ticket<'a> {
    active: &'a Active,
    id: String,
}
impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.active.0.lock() {
            active.remove(&self.id);
        }
    }
}
fn denied() -> PluginFault {
    PluginFault::new(ErrorCode::Rejected, "公益模型请求与账号范围不匹配")
}
impl Active {
    fn enter(&self, id: &str, pool: Pool) -> Result<Ticket<'_>, PluginFault> {
        let mut active = self.0.lock().map_err(|_| denied())?;
        if id.is_empty() {
            return Err(denied());
        }
        match active.entry(id.to_owned()) {
            Entry::Vacant(slot) => {
                slot.insert(pool);
                Ok(Ticket {
                    active: self,
                    id: id.into(),
                })
            }
            Entry::Occupied(_) => Err(denied()),
        }
    }
    fn lookup(&self, id: &str) -> Option<Pool> {
        self.0.lock().ok()?.get(id).copied()
    }
}

struct Router {
    config: Arc<Config>,
    active: Active,
}

impl Router {
    fn pool(&self, id: &str, provider: &str, model: Option<&str>) -> Option<Pool> {
        let requested = self.active.lookup(id);
        if provider == "openai" && model == Some(&self.config.upstream_model) {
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
            .filter(|c| !self.matches(pool, &c.account_id))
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
        let RequestCall { request, next, .. } = call;
        let h = &request.head;
        let allowed = self.config.client_key_ids.contains(&h.client_key_id);
        let _ticket = match h.mount {
            MiddlewareMount::Request if h.endpoint == "/v1/models" && h.operation == "query" => {
                let mut response = next.run(request).await?;
                if response.status == 200 {
                    let cfg = Arc::clone(&self.config);
                    response.remove_header("content-length");
                    response.remove_header("etag");
                    response.body = response.body.map_frames(move |mut frame| {
                        cfg.label(&mut frame.payload, allowed)?;
                        Ok(vec![frame])
                    })?;
                }
                return Ok(response);
            }
            MiddlewareMount::Request => {
                let pool = if h.model.as_deref() == Some(&self.config.alias) {
                    if !allowed {
                        return Err(denied());
                    }
                    Pool::Charity
                } else {
                    Pool::Normal
                };
                Some(self.active.enter(&h.request_id, pool)?)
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
                None
            }
        };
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
    let config: Config =
        serde_json::from_value(h.configuration.clone()).map_err(|_| "分流配置无效")?;
    config.validate()?;
    let router = Arc::new(Router {
        config: Arc::new(config),
        active: Active::default(),
    });
    let scheduler = router.clone();
    let plugin = PluginBuilder::from_json(MANIFEST)?
        .model_catalog(router.config.catalog())?
        .middleware(move |call: RequestCall| {
            let router = router.clone();
            async move { router.handle(call).await }
        })?
        .on(methods::SCHEDULE_ACCOUNT, move |call| {
            let result = scheduler.schedule(&call.request);
            async move { Ok(TypedReply::new(result)) }
        })?
        .build()?;
    session.run(plugin).await?;
    Ok(())
}
