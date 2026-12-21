//! Instance-wide purchase register. Only IDs previously observed by this instance
//! or explicit manual entries can be reopened after the host drops an account.
use crate::{
    accounts,
    history::DAY,
    invalid,
    lifespan::{self, Purchase},
    pricing,
};
use gateway_plugin_sdk::{
    PluginFault,
    call::host::{self, StateGetRequest, StateGetResult, StatePutRequest},
    client::{HostClient, SessionError},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

async fn get(host: &HostClient, key: String) -> Result<(Option<u64>, Value), PluginFault> {
    let result = host
        .call(
            host::STATE_GET,
            json!(StateGetRequest {
                namespace: "purchases".into(),
                key
            }),
            vec![],
        )
        .await
        .map_err(SessionError::into_plugin_fault)?;
    let record: StateGetResult = serde_json::from_value(result.result).map_err(|_| invalid())?;
    Ok(record
        .record
        .map(|r| (Some(r.version), r.value))
        .unwrap_or_default())
}
async fn put(
    host: &HostClient,
    key: String,
    expected_version: Option<u64>,
    value: Value,
) -> Result<(), PluginFault> {
    host.call(
        host::STATE_PUT,
        json!(StatePutRequest {
            namespace: "purchases".into(),
            key,
            expected_version,
            value
        }),
        vec![],
    )
    .await
    .map_err(SessionError::into_plugin_fault)?;
    Ok(())
}
async fn index(host: &HostClient) -> Result<(Option<u64>, BTreeSet<String>), PluginFault> {
    let (version, v) = get(host, "members".into()).await?;
    Ok((
        version,
        if version.is_some() {
            serde_json::from_value(v["ids"].clone()).map_err(|_| invalid())?
        } else {
            BTreeSet::new()
        },
    ))
}
pub async fn remember(host: &HostClient, more: BTreeSet<String>) -> Result<(), PluginFault> {
    let (version, mut ids) = index(host).await?;
    if !more.is_subset(&ids) {
        ids.extend(more);
        put(host, "members".into(), version, json!({"ids":ids})).await?;
    }
    Ok(())
}
pub async fn ids(host: &HostClient) -> Result<BTreeSet<String>, PluginFault> {
    let mut result = index(host).await?.1;
    result.extend(pricing::read(host).await?.1.historical_ids());
    Ok(result)
}
pub fn manual(id: &str) -> bool {
    id.strip_prefix("manual-")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}
type Links = BTreeMap<String, (Option<i64>, i64, Option<String>)>;
fn valid_links(links: &Links) -> bool {
    let mut replaced = BTreeSet::new();
    for (id, (_, start, previous)) in links {
        if let Some(prev) = previous {
            if !replaced.insert(prev)
                || !links
                    .get(prev)
                    .is_some_and(|(last, _, _)| last.is_some_and(|day| day <= *start))
            {
                return false;
            }
            let mut current = Some(prev);
            for _ in 0..links.len() {
                let Some(v) = current else {
                    break;
                };
                if v == id {
                    return false;
                }
                current = links.get(v).and_then(|t| t.2.as_ref());
            }
        }
    }
    true
}
pub async fn check_link(host: &HostClient, id: &str, p: &Purchase) -> Result<(), PluginFault> {
    let known = index(host).await?.1;
    if p.replaces.is_none()
        && (!known.contains(id)
            || lifespan::registration(host, id)
                .await?
                .1
                .is_none_or(|old| old.last == p.last && old.replaces.is_none()))
    {
        return Ok(());
    }
    let mut links = Links::new();
    for other in known {
        if other != id
            && let (_, Some(q)) = lifespan::registration(host, &other).await?
        {
            links.insert(other, (q.last, q.start, q.replaces));
        }
    }
    links.insert(id.into(), (p.last, p.start, p.replaces.clone()));
    if !valid_links(&links) {
        return Err(invalid());
    }
    Ok(())
}
// Store only totals and window evidence, never request bodies, names, keys or credentials.
pub async fn snapshot(host: &HostClient, id: &str, row: &Value) -> Result<(), PluginFault> {
    let key = format!("d-{id}");
    let (version, old) = get(host, key.clone()).await?;
    let mut v = row.clone();
    let map = v.as_object_mut().ok_or_else(invalid)?;
    map.remove("purchase");
    for transient in [
        "periods",
        "daily",
        "loss",
        "asOf",
        "scanStart",
        "cacheError",
    ] {
        map.remove(transient);
    }
    // A fast usage read must never erase separately measured quota evidence.
    let same = old["start"] == v["start"] && old["end"].as_i64() <= v["end"].as_i64();
    if same && (v["quotaDeferred"] == true || v["quotaPartial"] == true) && old["cycles"].is_array()
    {
        for k in [
            "cycles",
            "finished",
            "gaps",
            "early",
            "rollbacks",
            "resets",
            "quotaAsOf",
        ] {
            v[k] = old[k].clone();
        }
        v["quotaPartial"] = json!(true);
    } else if v["quotaDeferred"] != true && v["quotaPartial"] != true {
        v["quotaAsOf"] = v["end"].clone();
    }
    if v["quotaDeferred"] == true {
        v["quotaPartial"] = json!(true);
        if same && old["end"] == v["end"] && old["quotaPartial"] == false {
            v["quotaPartial"] = json!(false);
            v["quotaDeferred"] = json!(false);
        }
    }
    if old["start"] == v["start"]
        && old["end"].as_i64() <= v["end"].as_i64()
        && (["success", "usage", "active"]
            .iter()
            .any(|k| old[*k].as_i64() > v[*k].as_i64())
            || points(&old) > points(&v) + 0.000001)
    {
        return Ok(());
    }
    if old["version"].as_u64() > v["version"].as_u64()
        || (old["version"] == v["version"] && old["end"].as_i64() > v["end"].as_i64())
    {
        return Ok(());
    }
    if old != v {
        put(host, key, version, v).await?;
    }
    Ok(())
}
fn points(r: &Value) -> f64 {
    r["cycles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["points"].as_f64())
        .sum()
}
pub(super) fn costs(row: &mut Value, p: &Purchase, now: i64) -> Result<(), PluginFault> {
    let a = p.allocation(now)?;
    row["loss"] = json!(a.loss);
    // Rolling 24-hour buckets, with the very same cutoff as the totals.
    row["daily"] = json!(
        (1..=30)
            .rev()
            .map(|i| {
                let start = now - i * DAY;
                let regular = a.amount(start, start + DAY, false);
                [regular, a.amount(start, start + DAY, true) - regular]
            })
            .collect::<Vec<_>>()
    );
    row["asOf"] = json!(now);
    row["periods"] = json!([
        a.amount(now - DAY, now, true),
        a.amount(now - 7 * DAY, now, true),
        a.amount(now - 30 * DAY, now, true)
    ]);
    Ok(())
}
pub async fn entry(
    host: &HostClient,
    id: &str,
    offset: i64,
    now: i64,
) -> Result<Value, PluginFault> {
    let (version, p) = lifespan::registration(host, id).await?;

    let offset = p.as_ref().map_or(offset, |p| p.offset);
    let today = lifespan::day(now, offset);
    let mut row = get(host, format!("d-{id}")).await?.1;
    if row.is_null() {
        row = json!({"cycles":[],"active":0,"success":0,"first":null,"last":null,"usage":0,"requests":0,"known":0,"tokens":0,"early":0,"rollbacks":0,"partial":true,"quotaPartial":true});
    }
    if let Some(p) = &p {
        costs(&mut row, p, now)?;
        let a = p.allocation(now)?;
        // Narrowing an auto-observed interval to the first successful day
        // need not discard a snapshot entirely contained in the new period.
        let aligned = row["start"] == a.start
            || (row["first"].as_i64().is_some_and(|t| t >= a.start)
                && row["start"].as_i64().is_some_and(|t| t < a.start)
                && row["firstRecord"].as_i64().is_some_and(|t| t >= a.start));
        if row["start"] != a.start {
            row["quotaPartial"] = json!(true);
        }
        if !aligned
            || row["end"]
                .as_i64()
                .is_some_and(|end| end > a.end || end < now.min(a.end) - DAY)
        {
            row["partial"] = json!(true);
            row["quotaPartial"] = json!(true);
        }
    }
    if p.is_none()
        && let Some(saved_offset) = row["offset"].as_i64()
    {
        row["today"] = json!(lifespan::day(now, saved_offset));
    } else {
        row["offset"] = json!(offset);
        row["today"] = json!(today);
    }
    row["id"] = json!(id);
    row["archived"] = json!(true);
    row["version"] = json!(version);

    row["purchase"] = json!(p);
    Ok(row)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    offset: i64,
    #[serde(default)]
    exclude: BTreeSet<String>,
}
pub async fn list(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    if !(-720..=840).contains(&req.offset) {
        return Err(invalid());
    }
    let now = accounts::now_ms();
    let mut known = ids(host).await?;
    // Earlier versions allowed purchases without saving a price book. Recover those
    // registrations from the host's current stable IDs, never from caller-supplied IDs.
    let mut candidates = known.clone();
    for account in accounts::account_facts(host, Some("openai".into())).await? {
        candidates.insert(account.account_id);
    }
    // Old registrations may predate the first rate book. Only trust live
    // host profiles for newly indexed IDs, never the request alone.
    let unseen = candidates
        .intersection(&req.exclude)
        .filter(|id| !known.contains(*id))
        .cloned()
        .collect::<Vec<_>>();
    for chunk in unseen.chunks(8) {
        let profiles = crate::economics::profiles(host, chunk).await?;
        for (id, profile) in profiles {
            if pricing::paid(&profile) && lifespan::registration(host, &id).await?.1.is_some() {
                known.insert(id);
            }
        }
    }
    candidates.retain(|id| !req.exclude.contains(id));
    let mut rows = Vec::new();
    for chunk in candidates.into_iter().collect::<Vec<_>>().chunks(8) {
        let mut jobs = tokio::task::JoinSet::new();
        for id in chunk {
            let id = id.clone();
            let host = host.clone();
            jobs.spawn(async move { entry(&host, &id, req.offset, now).await });
        }
        while let Some(result) = jobs.join_next().await {
            let v = result.map_err(|_| invalid())??;
            let id = v["id"].as_str().ok_or_else(invalid)?;
            if v["purchase"].is_object() || known.contains(id) && !manual(id) {
                known.insert(id.to_owned());
                rows.push(v);
            }
        }
    }
    remember(host, known).await?;
    rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Ok(json!({"rows":rows}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replacements_are_linear_and_cannot_reopen_the_original() {
        let mut l = Links::from([
            ("a".into(), (Some(5), 1, None)),
            ("b".into(), (None, 5, Some("a".into()))),
        ]);
        assert!(valid_links(&l));
        l.get_mut("a").unwrap().0 = None;
        assert!(!valid_links(&l));
        l.insert("a".into(), (Some(5), 5, Some("b".into())));
        l.get_mut("b").unwrap().0 = Some(5);
        assert!(!valid_links(&l));
        l.insert("a".into(), (Some(5), 1, None));
        l.insert("c".into(), (None, 6, Some("a".into())));
        assert!(!valid_links(&l));
    }
}
