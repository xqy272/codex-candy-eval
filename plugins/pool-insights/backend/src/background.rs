//! Per-session, full-pool read cache. No stored bridge payloads or mutation queue.
use crate::{accounts, history::HOUR, invalid, now_ms, read_query};
use gateway_plugin_sdk::{
    PluginFault,
    call::host::{self, StateGetRequest, StateGetResult, StatePutRequest, StatePutResult},
    client::{HostClient, SessionError},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio::sync::Mutex;

const INTERVAL: i64 = 3 * 60_000;
#[derive(Default)]
pub struct Cache {
    data: Mutex<Batch>,
    running: Mutex<()>,
    last_poll: Mutex<i64>,
}
#[derive(Default)]
struct Batch {
    generation: u64,
    scope: Value,
    end: i64,
    snapshot: Value,
    replies: BTreeMap<(String, String), Value>,
    bytes: usize,
    attempted: i64,
}
pub struct Ticket {
    scope: Value,
    key: (String, String),
    end: i64,
    generation: u64,
}
impl Cache {
    pub async fn clear(&self) {
        let mut b = self.data.lock().await;
        *b = Batch {
            generation: b.generation + 1,
            ..Default::default()
        };
    }
    pub async fn ticket(&self, scope: Value, path: &str, body: Value, end: i64) -> Ticket {
        Ticket {
            scope,
            key: (path.to_owned(), body.to_string()),
            end,
            generation: self.data.lock().await.generation,
        }
    }
    pub async fn get(&self, t: &Ticket) -> Option<Value> {
        let b = self.data.lock().await;
        if b.scope != t.scope || b.generation != t.generation {
            return None;
        }
        if t.key.0 == "api/snapshot" {
            if !(0..2 * INTERVAL).contains(&(t.end - b.end)) {
                return None;
            }
            let mut result = b.snapshot.clone();
            result["cached"] = json!(true);
            return Some(result);
        }
        if b.end != t.end {
            return None;
        }
        b.replies.get(&t.key).cloned()
    }
    pub async fn store(&self, t: Ticket, value: &Value) {
        let mut b = self.data.lock().await;
        if b.generation != t.generation {
            return;
        }
        if t.key.0 == "api/snapshot" {
            if t.end >= b.end {
                *b = Batch {
                    generation: b.generation + 1,
                    scope: t.scope,
                    end: t.end,
                    snapshot: value.clone(),
                    ..Default::default()
                };
            }
        } else if b.scope == t.scope
            && b.end == t.end
            && b.replies.len() < 24
            && value["partial"] != true
        {
            let bytes = value.to_string().len();
            if b.bytes + bytes <= 12 * 1024 * 1024 {
                b.bytes += bytes;
                b.replies.insert(t.key, value.clone());
            }
        }
    }
    pub async fn tick(&self, host: &HostClient, lock: &Mutex<()>) {
        let Ok(_guard) = self.running.try_lock() else {
            return;
        };
        let now = now_ms();
        let due = {
            let mut last = self.last_poll.lock().await;
            let due = now - *last >= INTERVAL;
            if due {
                *last = now;
            }
            due
        };
        if due {
            let _ = crate::journal::handle(host, br#"{"action":"sync"}"#).await;
            if self.data.lock().await.end == 0 {
                let _ = crate::monitor::poll(host).await;
                return;
            }
        }
        let (generation, keys) = {
            let mut b = self.data.lock().await;
            if b.end == 0 || now - b.end.max(b.attempted) < INTERVAL {
                return;
            }
            b.attempted = now;
            (b.generation, b.replies.keys().cloned().collect::<Vec<_>>())
        };
        let staged = Cache::default();
        let Ok(snapshot) = read_query(host, &staged, "api/snapshot", b"{}").await else {
            return;
        };
        let Some(end) = snapshot["end"].as_i64() else {
            return;
        };
        if !snapshot["next"].is_null() {
            self.clear().await;
            return;
        }
        if supplement(host, lock, &snapshot, end)
            .await
            .unwrap_or(false)
        {
            self.clear().await;
            let _ = read_query(host, self, "api/snapshot", b"{}").await;
            return;
        }
        for (path, body) in keys {
            let Ok(mut q) = serde_json::from_str::<Value>(&body) else {
                continue;
            };
            q["end"] = json!(end);
            let _ = read_query(host, &staged, &path, q.to_string().as_bytes()).await;
        }
        let mut b = self.data.lock().await;
        if b.generation == generation {
            *b = staged.data.into_inner();
            b.generation = generation + 1;
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Policy {
    enabled: bool,
    // Observation and attempt timestamps. Never repeat an attempt against the same reading.
    attempted: BTreeMap<String, (i64, i64)>,
}
async fn policy(host: &HostClient) -> Result<(Option<u64>, Policy), PluginFault> {
    let get = StateGetRequest {
        namespace: "maintenance".into(),
        key: "quota".into(),
    };
    let reply = host
        .call(host::STATE_GET, json!(get), vec![])
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let result: StateGetResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
    match result.record {
        Some(r) => Ok((
            Some(r.version),
            serde_json::from_value(r.value).map_err(|_| invalid())?,
        )),
        None => Ok((None, Policy::default())),
    }
}
async fn save(
    host: &HostClient,
    version: Option<u64>,
    policy: &Policy,
) -> Result<u64, PluginFault> {
    let put = StatePutRequest {
        namespace: "maintenance".into(),
        key: "quota".into(),
        expected_version: version,
        value: json!(policy),
    };
    let reply = host
        .call(host::STATE_PUT, json!(put), vec![])
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let result: StatePutResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
    Ok(result.version)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setting {
    enabled: Option<bool>,
    version: Option<u64>,
}
pub async fn settings(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Setting = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let (mut version, mut p) = policy(host).await?;
    if let Some(enabled) = req.enabled {
        if req.version != version {
            return Err(invalid());
        }
        p.enabled = enabled;
        version = Some(save(host, version, &p).await?);
    }
    Ok(json!({"version":version,"enabled":p.enabled}))
}
fn candidates(p: &Policy, snapshot: &Value, end: i64) -> Vec<(i64, String)> {
    if !p.enabled {
        return vec![];
    }
    let mut rows: Vec<_> = snapshot["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id = r["id"].as_str()?;
            let at = r["quota"]["observed"].as_i64()?;
            let short = &r["activity"]["short"];
            if r["enabled"] != true
                || r["quota"]["limited"] == true
                || at <= 0
                || at > end - HOUR / 2
                || short["work"].as_object()?.is_empty()
                || short["unknown"] != true
                || p.attempted
                    .get(id)
                    .is_some_and(|&(prior, last)| at <= prior || end - last < HOUR / 2)
            {
                return None;
            }
            Some((at, id.to_owned()))
        })
        .collect();
    rows.sort();
    rows.truncate(2);
    rows
}
async fn supplement(
    host: &HostClient,
    lock: &Mutex<()>,
    snapshot: &Value,
    end: i64,
) -> Result<bool, PluginFault> {
    let (version, mut p) = policy(host).await?;
    let mut ids = vec![];
    for (at, id) in candidates(&p, snapshot, end) {
        let detail = host
            .quota_details(gateway_plugin_sdk::call::data::QuotaFactsQuery {
                account_id: id.clone(),
            })
            .await;
        if detail.is_ok_and(|d| {
            d.schema_version == 1
                && d.account_id == id
                && json!(d.observed_at_ms) == at
                && json!(d.limit_reached) != true
        }) {
            p.attempted.insert(id.clone(), (at, end));
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Ok(false);
    }
    // Reserve before the host call, including when a response is lost.
    save(host, version, &p).await?;
    let request = serde_json::from_value(json!({"accountIds":ids})).map_err(|_| invalid())?;
    let _ = accounts::refresh(lock, host, request).await;
    Ok(true)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_stale_active_ambiguous_readings_and_no_replays() {
        let row = |id: &str, at: i64| json!({"id":id,"enabled":true,"quota":{"observed":at},"activity":{"short":{"unknown":true,"work":{"demo":1}}}});
        let pool = json!({"rows":[row("a",1),row("b",2),row("c",3),row("fresh",HOUR)]});
        let mut p = Policy::default();
        assert!(candidates(&p, &pool, HOUR).is_empty());
        p.enabled = true;
        assert_eq!(candidates(&p, &pool, HOUR).len(), 2);
        p.attempted.insert("a".into(), (1, 1));
        p.attempted.insert("b".into(), (1, HOUR - 1));
        assert_eq!(candidates(&p, &pool, HOUR), vec![(3, "c".into())]);
    }
    #[tokio::test]
    async fn cache_checks_scope_age_and_generation() {
        let cache = Cache::default();
        let ticket = |id, end| cache.ticket(json!(id), "api/snapshot", json!({}), end);
        cache.store(ticket(1, 10).await, &json!({"end":10})).await;
        assert_eq!(cache.get(&ticket(1, 12).await).await.unwrap()["end"], 10);
        assert!(cache.get(&ticket(2, 12).await).await.is_none());
        assert!(
            cache
                .get(&ticket(1, 10 + 2 * INTERVAL).await)
                .await
                .is_none()
        );
        let prior = ticket(1, 15).await;
        cache.clear().await;
        cache.store(prior, &json!({"end":15})).await;
        assert!(cache.get(&ticket(1, 16).await).await.is_none());
    }
}
