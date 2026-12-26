//! Optional instance-wide UTC daily aggregates. No raw requests or account / Key identifiers.
use crate::{
    accounts,
    economics::{self, Amounts},
    history::DAY,
    invalid, pricing,
    trends::{self, Traffic},
};
use gateway_plugin_sdk::{
    PluginFault,
    call::host::{self, StateGetRequest, StateGetResult, StatePutRequest, StatePutResult},
    client::{HostClient, SessionError},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize, Deserialize)]
struct Journal {
    enabled: bool,
    through: Option<i64>,
    days: BTreeMap<i64, Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    action: String,
    version: Option<u64>,
    days: Option<i64>,
}
#[derive(Default)]
struct Day {
    amounts: Amounts,
    traffic: Traffic,
    records: u64,
}
impl Journal {
    fn start(&self, today: i64) -> i64 {
        self.through.unwrap_or(today - 7).clamp(today - 30, today)
    }
    fn merge(&mut self, day: i64, value: Value) -> bool {
        // Never overwrite fuller saved history after CPR prunes records or prices.
        if let Some(old) = self.days.get(&day)
            && (["records", "priced", "known"]
                .iter()
                .any(|k| old[*k].as_u64() > value[*k].as_u64())
                || (!old["cost"].is_null() && value["cost"].is_null()))
        {
            return false;
        }
        self.days.insert(day, value);
        true
    }
    fn trim(&mut self, today: i64) {
        self.days
            .retain(|day, _| *day >= today - 180 && *day < today);
    }
}
async fn collect(
    host: &HostClient,
    data: &mut Journal,
    first: i64,
    today: i64,
) -> Result<usize, PluginFault> {
    let ids: Vec<_> = accounts::account_facts(host, Some("openai".into()))
        .await?
        .into_iter()
        .map(|a| a.account_id)
        .collect();
    if ids.len() > 1000 {
        return Err(invalid());
    }
    let profiles = economics::profiles(host, &ids).await?;
    if profiles.len() != ids.len() {
        return Err(invalid());
    }
    let paid: BTreeSet<_> = profiles
        .into_iter()
        .filter(|(_, v)| pricing::paid(v))
        .map(|(id, _)| id)
        .collect();
    let (_, monitor) = crate::monitor::read(host).await?;
    let (_, labels) = crate::archive::directory(host).await?;
    let (version, mut ledger) = pricing::read(host).await?;
    ledger.preview(host).await;
    // The billing ledger guarantees seven days. Never project newer prices over older records.
    let boundary = ledger.extend_preview(((today - 7).max(first)) * DAY);
    let mut days = BTreeMap::<i64, Day>::new();
    let mut observed = BTreeMap::<i64, BTreeSet<String>>::new();
    let partial = trends::scan(host, first * DAY, today * DAY, None, None, |r| {
        let d = &r.data;
        let Some(id) = d.account_ref.as_ref() else {
            return;
        };
        let t = d.started_at_ms;
        let cutoff = labels.get(id).and_then(|v| v["freeSince"].as_i64());
        let historical = cutoff.is_none_or(|stop| t < stop)
            && (ledger.has_member(d, id) || paid.contains(id) || cutoff.is_some());
        let eligible = monitor.was_paid(id, t, historical);
        if !eligible || !(r.usage_counted || r.request_counted) {
            return;
        }
        let slot = t.div_euclid(DAY);
        observed.entry(slot).or_default().insert(id.clone());
        let day = days.entry(slot).or_default();
        day.records += 1;
        if r.request_counted {
            day.traffic.record(d);
        }
        if r.usage_counted {
            day.amounts.add(d, ledger.quote(d).as_ref(), ledger.sale(d));
        }
    })
    .await?;
    if partial {
        return Err(invalid());
    }
    let mut updated = 0;
    for (day, d) in days {
        let start = day * DAY;
        let end = start + DAY;
        let mut members = ledger.members_between(start, end);
        let recorded = observed.remove(&day).unwrap_or_default();
        let covered = recorded.is_subset(&members) && ledger.covers_start(start);
        members.extend(recorded);
        let cost = covered.then(|| {
            members
                .iter()
                .map(|id| ledger.member_cost(id, start, end).0)
                .sum::<f64>()
        });
        let mut value = json!(d.amounts);
        value["cost"] = json!(cost);
        value["members"] = json!(members.len());
        value["traffic"] = d.traffic.finish();
        value["records"] = json!(d.records);
        value["estimated"] =
            json!(monitor.since() > start || boundary.is_some_and(|at| day * DAY < at));
        value["version"] = json!(version);
        if data.merge(day, value) {
            updated += 1;
        }
    }
    data.through = Some(today);
    Ok(updated)
}
pub async fn handle(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let namespace = "daily".to_owned();
    let key = "pool".to_owned();
    let reply = host
        .call(
            host::STATE_GET,
            json!(StateGetRequest {
                namespace: namespace.clone(),
                key: key.clone()
            }),
            vec![],
        )
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let result: StateGetResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
    let (mut version, mut data) = match result.record {
        Some(r) => (
            Some(r.version),
            serde_json::from_value(r.value).map_err(|_| invalid())?,
        ),
        None => (None, Journal::default()),
    };
    let today = accounts::now_ms().div_euclid(DAY);
    let mut updated = 0;
    let mut write = true;
    match req.action.as_str() {
        "read" => write = false,
        "sync" if !data.enabled || data.start(today) >= today => write = false,
        "sync" => {
            let first = data.start(today);
            updated = collect(host, &mut data, first, today).await?;
        }
        _ if req.version != version => return Err(invalid()),
        "enable" => {
            data.enabled = true;
            let first = data.start(today);
            if first < today {
                updated = collect(host, &mut data, first, today).await?;
            }
        }
        "pause" => data.enabled = false,
        "clear" => data = Journal::default(),
        "rebuild" => {
            let n = req
                .days
                .filter(|d| (1..=30).contains(d))
                .ok_or_else(invalid)?;
            updated = collect(host, &mut data, today - n, today).await?;
        }
        _ => return Err(invalid()),
    }
    if write {
        data.trim(today);
    }
    let value = json!(data);
    let bytes = if write || version.is_some() {
        serde_json::to_vec(&value).map_err(|_| invalid())?.len()
    } else {
        0
    };
    if write {
        if bytes > 245760 {
            return Err(invalid());
        }
        let req = StatePutRequest {
            namespace,
            key,
            expected_version: version,
            value: value.clone(),
        };
        let reply = host
            .call(host::STATE_PUT, json!(req), vec![])
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let result: StatePutResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
        version = Some(result.version);
    }
    Ok(json!({"version":version,"bytes":bytes,"updated":updated,"today":today,"data":value}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_backfill_and_retention() {
        let mut j = Journal::default();
        assert_eq!(j.start(500), 493);
        j.through = Some(400);
        assert_eq!(j.start(500), 470);
        for d in 300..501 {
            j.merge(d, json!({"records":12,"cost":6,"priced":9}));
        }
        j.trim(500);
        assert_eq!(j.days.len(), 180);
        assert!(!j.merge(499, json!({"records":11,"cost":6,"priced":9})));
        assert!(!j.merge(499, json!({"records":12,"cost":null,"priced":9})));
        assert!(j.merge(499, json!({"records":14,"cost":8,"priced":10})));
        assert_eq!(j.days[&499]["cost"], 8);
        let saved: Journal = serde_json::from_value(json!(j)).unwrap();
        assert_eq!(saved.days.len(), 180);
    }
}
