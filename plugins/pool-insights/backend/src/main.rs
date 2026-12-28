#[path = "../../../../shared/accounts.rs"]
mod accounts;
mod archive;
mod background;
mod economics;
mod history;
mod journal;
mod lifespan;
mod monitor;
mod pricing;
mod research;
mod settlement;
mod sites;
mod trends;
mod usage;
mod views;

use accounts::{account_facts, account_label, client_keys, now_ms, scoped_accounts};
use gateway_plugin_sdk::{
    ErrorCode, Manifest, PluginFault,
    call::{
        data::{ClientKeyFactsQuery, QuotaFactsQuery},
        host::{self, AuthGetRequest, AuthRuntimeAccount},
        management::*,
    },
    client::{HostClient, PluginBuilder, PluginSession, SessionConfig, TypedCall, TypedReply},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;
const MANIFEST: &[u8] = include_bytes!("../../plugin.json");

fn registration() -> ManagementRegistration {
    ManagementRegistration {
        routes: [
            "snapshot",
            "maintenance",
            "history",
            "usage",
            "refresh",
            "views",
            "sites",
            "economics",
            "lifespan",
            "trends",
            "research",
            "rates",
            "journal",
            "operations",
            "purchases",
            "archive-note",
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
            id: "codex-pool-insights".into(),
            title: "账号池分析".into(),
            description: Some("额度、缓存与订阅成本".into()),
            entry: "web/index.html".into(),
            icon: None,
        }],
        callbacks: vec![],
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Query {
    client_key_id: Option<String>,
    end: Option<i64>,
    after: Option<String>,
    ids: Option<Vec<String>>,
    anomalies: Option<usage::Page>,
    days: Option<u8>,
    hours: Option<u8>,
    offset: Option<i64>,
    prefer_cache: Option<bool>,
    window: Option<String>,
    model: Option<String>,
    estimate: Option<bool>,
    current: Option<bool>,
}

fn invalid() -> PluginFault {
    PluginFault::new(ErrorCode::InvalidInput, "无效范围")
}
// The runtime projection has no credential material. Send only the auth kind, plan and state to the page.
async fn profile(client: &HostClient, id: &str) -> Option<Value> {
    let request = AuthGetRequest {
        account_id: id.into(),
    };
    let reply = client
        .call(
            host::AUTH_GET_RUNTIME,
            json!({}),
            serde_json::to_vec(&request).ok()?,
        )
        .await
        .ok()?;
    let account: AuthRuntimeAccount = serde_json::from_slice(&reply.payload).ok()?;
    (account.account_id == id && account.provider_id == "openai")
        .then(|| json!({"plan":account.plan_type,"state":account.credential_state,"auth":account.authentication_kind}))
}

async fn dispatch(
    call: &TypedCall<ManagementRequest>,
    lock: &Mutex<()>,
    cache: &background::Cache,
) -> Result<Value, PluginFault> {
    let host = &call.host;
    let path = call.request.path.as_str();
    if call.request.method != "POST"
        || call.payload.len()
            > if matches!(
                path,
                "api/views"
                    | "api/sites"
                    | "api/rates"
                    | "api/purchases"
                    | "api/economics"
                    | "api/trends"
                    | "api/research"
            ) {
                131072
            } else if path == "api/usage" {
                1_048_576
            } else {
                8192
            }
    {
        return Err(invalid());
    }
    if path == "api/maintenance" {
        return background::settings(host, &call.payload).await;
    }
    if path == "api/sites" {
        let _guard = lock.lock().await;
        return sites::handle(host, &call.payload).await;
    }
    if path == "api/operations" {
        return monitor::report(host, &call.payload).await;
    }
    if path == "api/journal" {
        return journal::handle(host, &call.payload).await;
    }
    if path == "api/views" {
        return views::handle(host, &call.payload).await;
    }
    if path == "api/archive-note" {
        return archive::save_note(host, &call.payload).await;
    }
    if path == "api/purchases" {
        let _guard = lock.lock().await;
        return archive::list(host, &call.payload).await;
    }
    if path == "api/rates" {
        let _guard = lock.lock().await;
        let reply = pricing::handle(host, &call.payload).await;
        if reply.is_ok() && !call.payload.eq(b"{}") {
            cache.clear().await;
        }
        return reply;
    }
    if path == "api/lifespan" {
        if serde_json::from_slice::<Value>(&call.payload)
            .map_err(|_| invalid())?
            .as_object()
            .is_some_and(|v| v.contains_key("purchase") || v.contains_key("expireFree"))
        {
            let _guard = lock.lock().await;
            let reply = lifespan::handle(host, &call.payload).await;
            cache.clear().await;
            return reply;
        }
        let result = lifespan::handle(host, &call.payload).await?;
        if result["recovery"] == "found" {
            cache.clear().await;
        }
        return Ok(result);
    }
    if path == "api/refresh" {
        let mut request: accounts::RefreshRequest =
            serde_json::from_slice(&call.payload).map_err(|_| invalid())?;
        request.verify = true;
        let reply = accounts::refresh(lock, host, request).await;
        cache.clear().await;
        return reply;
    }
    read_query(host, cache, path, &call.payload).await
}

async fn read_query(
    host: &HostClient,
    cache: &background::Cache,
    path: &str,
    payload: &[u8],
) -> Result<Value, PluginFault> {
    let q: Query = serde_json::from_slice(payload).map_err(|_| invalid())?;
    if q.hours.is_some() && path != "api/economics" {
        return Err(invalid());
    }

    let mut keys = client_keys(host).await?;
    keys.retain(|k| k.enabled);
    if q.client_key_id
        .as_ref()
        .is_some_and(|id| !keys.iter().any(|k| &k.id == id))
    {
        return Err(invalid());
    }
    let now = now_ms();
    let end = q.end.unwrap_or(now);
    let all_keys = q.client_key_id.is_none();
    let oldest = if path == "api/trends" {
        now - 180 * history::DAY
    } else {
        now - history::HOUR
    };
    if !(oldest..=now).contains(&end) {
        return Err(invalid());
    }
    let all = account_facts(host, Some("openai".into())).await?;
    let mut rows = scoped_accounts(host, all, q.client_key_id.clone()).await?;
    rows.sort_by(|a, b| a.account_id.cmp(&b.account_id));
    // Revalidate the entire visible pool before looking up any cached response.
    let eligible = all_keys
        && !rows.is_empty()
        && rows.len() <= 100
        && q.after.is_none()
        && match path {
            "api/snapshot" => q.end.is_none(),
            "api/history" => true,
            "api/economics" => {
                q.estimate == Some(true)
                    && q.current != Some(true)
                    && matches!(q.window.as_deref(), Some("summary" | "capacity"))
            }
            _ => false,
        };
    let ticket = if eligible {
        let scope = json!([
            keys,
            rows.iter()
                .map(|r| (&r.account_id, r.enabled, account_label(r), &r.group_ids))
                .collect::<Vec<_>>()
        ]);
        let mut body: Value = serde_json::from_slice(payload).map_err(|_| invalid())?;
        let fields = body.as_object_mut().ok_or_else(invalid)?;
        fields.remove("end");
        fields.remove("preferCache");
        let ticket = cache.ticket(scope, path, body, end).await;
        if q.prefer_cache == Some(true)
            && let Some(hit) = cache.get(&ticket).await
        {
            return Ok(hit);
        }
        Some(ticket)
    } else {
        None
    };
    let value = query(host, path, q, keys, rows, end).await?;
    if let Some(ticket) = ticket {
        cache.store(ticket, &value).await;
    }
    Ok(value)
}

async fn query(
    host: &HostClient,
    path: &str,
    q: Query,
    keys: Vec<host::ClientKey>,
    mut rows: Vec<gateway_plugin_sdk::call::data::AccountFacts>,
    end: i64,
) -> Result<Value, PluginFault> {
    let all_keys = q.client_key_id.is_none();
    let mut bindings = None;
    let mut next = None;
    match path {
        "api/economics" | "api/trends" | "api/research" => {
            let ids = q.ids.ok_or_else(invalid)?;
            let full = all_keys && ids.len() == rows.len();
            rows.retain(|a| ids.contains(&a.account_id));
            if rows.len() != ids.len() || ids.len() > 1000 {
                return Err(invalid());
            }
            if path == "api/research" {
                if q.client_key_id.is_some() || ids.is_empty() {
                    return Err(invalid());
                }
                return research::report(
                    host,
                    ids,
                    end,
                    q.days.unwrap_or(14),
                    q.window.as_deref().unwrap_or("week"),
                )
                .await;
            }
            if path == "api/trends" {
                return trends::report(
                    host,
                    ids,
                    q.client_key_id,
                    end,
                    q.days.unwrap_or(1),
                    q.window.as_deref().unwrap_or("week"),
                    q.model,
                )
                .await;
            }
            return economics::report(
                host,
                ids,
                q.client_key_id,
                end,
                (q.days.unwrap_or(1), q.hours),
                q.window.as_deref().unwrap_or("summary"),
                if q.current == Some(true) {
                    economics::Basis::Current
                } else if q.estimate == Some(true) {
                    economics::Basis::Estimate(full, q.offset.unwrap_or(0))
                } else {
                    economics::Basis::History
                },
            )
            .await;
        }
        "api/usage" => {
            return usage::analyze(
                host,
                q.client_key_id,
                rows.into_iter().map(|a| a.account_id).collect(),
                end,
                q.anomalies,
            )
            .await;
        }
        "api/snapshot" => {
            if q.after.is_none()
                && let Some(key) = q.client_key_id
            {
                bindings = host
                    .key_facts(ClientKeyFactsQuery {
                        client_key_id: key.clone(),
                    })
                    .await
                    .ok()
                    .filter(|f| f.client_key_id == key && f.enabled && f.schema_version == 1)
                    .map(|f| f.group_ids);
            }
            if let Some(ref after) = q.after {
                rows.retain(|a| a.account_id > *after)
            }
            if rows.len() > 100 {
                rows.truncate(100);
                next = rows.last().map(|a| a.account_id.clone())
            }
        }
        "api/history" => {
            let ids = q.ids.ok_or_else(invalid)?;
            if ids.is_empty() || ids.len() > 8 {
                return Err(invalid());
            }
            rows.retain(|a| ids.contains(&a.account_id));
            if rows.len() != ids.len() {
                return Err(PluginFault::new(ErrorCode::Conflict, "范围已变化"));
            }
        }
        _ => return Err(invalid()),
    }
    let mut values = vec![];
    for chunk in rows.chunks(8) {
        let mut tasks = tokio::task::JoinSet::new();
        for row in chunk {
            let host = host.clone();
            let id = row.account_id.clone();
            let name = account_label(row);
            let enabled = row.enabled;
            let groups = row.group_ids.clone();
            let history = path == "api/history";
            tasks.spawn(async move {
                if history {
                    let mut week = history::load(&host, &id, history::WEEK, end).await;
                    let mut short = history::load(&host, &id, history::SHORT, end).await;
                    history::aggregate(&mut week,&mut short,end);
                    return json!({"id":id,"week":week,"short":short});
                }
                let runtime=profile(&host,&id).await;
                let details = host.quota_details(QuotaFactsQuery { account_id: id.clone() })
                    .await.ok()
                    .filter(|d| d.account_id == id && d.schema_version == 1)
                    .map(|d| {
                        let windows: Vec<_> = d.windows.iter()
                            .filter(|w| matches!(w.key.as_str(), history::WEEK | history::SHORT))
                            .collect();
                        json!({"observed":d.observed_at_ms,"limited":d.limit_reached,"windows":windows})
                    });
                let observed=details.as_ref().and_then(|d|d["observed"].as_i64());
                let activity = if enabled && let (Some(at), Some(detail)) = (observed, details.as_ref())
                  && (end - 7 * history::DAY..=end).contains(&at) {
                    usage::since_observation(&host, &id, at, end, detail, all_keys).await
                } else { None };
                json!({"id":id,"name":name,"enabled":enabled,"groups":groups,"profile":runtime,"quota":details,"activity":activity,"checkedAt":end})
            });
        }
        while let Some(value) = tasks.join_next().await {
            values.push(value.map_err(|_| invalid())?)
        }
    }
    if path == "api/history" {
        Ok(json!({"rows":values}))
    } else {
        let monitor = if all_keys && next.is_none() && q.after.is_none() && q.end.is_none() {
            monitor::capture(host, &values, end)
                .await
                .unwrap_or_else(|_| json!({"error":true}))
        } else {
            Value::Null
        };
        let identity_warning = all_keys && archive::capture(host, &values).await.is_err();
        Ok(
            json!({"monitor":monitor,"bindings":bindings,"keys":keys,"rows":values,"next":next,"end":end,"identityWarning":identity_warning}),
        )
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
    if h.plugin_id != manifest.plugin_id()?
        || h.contributes != manifest.contributes
        || h.configuration != json!({})
    {
        return Err("插件握手不匹配".into());
    }
    let instance = h.instance_id.clone();
    let lock = Arc::new(Mutex::new(()));
    let cache = Arc::new(background::Cache::default());
    let worker = cache.clone();
    let maintenance_lock = lock.clone();
    let plugin = PluginBuilder::from_json(MANIFEST)?
        .on(
            gateway_plugin_sdk::client::methods::RECONCILE,
            move |call| {
                let cache = worker.clone();
                let lock = maintenance_lock.clone();
                async move {
                    cache.tick(&call.host, &lock).await;
                    Ok(TypedReply::new(gateway_plugin_sdk::client::Empty {}))
                }
            },
        )?
        .management(registration(), move |call| {
            let cache = cache.clone();
            let lock = lock.clone();
            let instance = instance.clone();
            async move {
                let (status, value) = match dispatch(&call, &lock, &cache).await {
                    Ok(mut v) => {
                        v["instance"] = json!(instance);
                        (200, v)
                    }
                    Err(e) => match e.code {
                        ErrorCode::Conflict
                        | ErrorCode::InvalidInput
                        | ErrorCode::PermissionDenied => {
                            (409, json!({"error":"账号范围或请求已变化，请重新读取"}))
                        }
                        _ => (502, json!({"error":"宿主读取失败，请稍后重试"})),
                    },
                };
                Ok(TypedReply::new(ManagementResponse {
                    status,
                    content_type: "application/json".into(),
                    headers: vec![],
                })
                .with_payload(serde_json::to_vec(&value).map_err(|_| invalid())?))
            }
        })?
        .build()?;
    session.run(plugin).await?;
    Ok(())
}
