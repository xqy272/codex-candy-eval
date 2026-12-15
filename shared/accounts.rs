//! Shared host projections. Only explicit refresh calls may contact quota providers.
use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::{
        data::{AccessQuery, AccountFacts, AccountFactsQuery, QuotaFactsQuery},
        host::{ClientKey, KeyListRequest},
    },
    client::HostClient,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::task::JoinSet;
pub(crate) const MAX_ACCOUNTS: usize = 10_000;
const REFRESH_BATCH_LIMIT: usize = 12;
fn invalid() -> PluginFault {
    PluginFault::new(ErrorCode::Conflict, "宿主返回的目录或范围无效")
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RefreshRequest {
    client_key_id: Option<String>,
    account_ids: Vec<String>,
    // Only Pool Insights needs the receipt. Preserve the legacy Candy response.
    #[serde(skip)]
    pub(crate) verify: bool,
}

pub(super) fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(i64::MAX)
}

pub(crate) fn account_label(account: &AccountFacts) -> String {
    [Some(account.name.as_str()), account.email.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty())
        .unwrap_or(&account.account_id)
        .to_owned()
}

pub(crate) async fn client_keys(host: &HostClient) -> Result<Vec<ClientKey>, PluginFault> {
    let mut keys = Vec::new();
    let mut seen = BTreeSet::new();
    let mut cursor = None;
    loop {
        let page = host
            .list_keys(KeyListRequest {
                cursor: cursor.clone(),
                limit: 200,
            })
            .await?;
        keys.extend(page.keys);
        if page.next_cursor.is_none() {
            return Ok(keys);
        }
        if !seen.insert(page.next_cursor.clone())
            || seen.len() > MAX_ACCOUNTS
            || keys.len() >= MAX_ACCOUNTS
        {
            return Err(invalid());
        }
        cursor = page.next_cursor;
    }
}

pub(crate) async fn scoped_accounts(
    host: &HostClient,
    accounts: Vec<AccountFacts>,
    client_key_id: Option<String>,
) -> Result<Vec<AccountFacts>, PluginFault> {
    let Some(client_key_id) = client_key_id else {
        return Ok(accounts);
    };
    let mut scoped = Vec::new();
    for page in accounts.chunks(200) {
        let checked = host
            .check_access(AccessQuery {
                client_key_id: client_key_id.clone(),
                account_ids: page
                    .iter()
                    .map(|account| account.account_id.clone())
                    .collect(),
                upstream_model: None,
            })
            .await?;
        if checked.client_key_id != client_key_id || page.len() != checked.accounts.len() {
            return Err(invalid());
        }
        for (account, access) in page.iter().zip(checked.accounts) {
            if access.account_id != account.account_id {
                return Err(invalid());
            }
            if access.allowed {
                scoped.push(account.clone());
            }
        }
    }
    Ok(scoped)
}

pub(crate) async fn account_facts(
    host: &HostClient,
    provider_id: Option<String>,
) -> Result<Vec<AccountFacts>, PluginFault> {
    let mut accounts = Vec::new();
    let mut seen = BTreeSet::new();
    let mut cursor = None;
    loop {
        let page = host
            .account_facts(AccountFactsQuery {
                provider_id: provider_id.clone(),
                cursor: cursor.clone(),
                limit: 200,
            })
            .await?;
        accounts.extend(page.accounts);
        if page.next_cursor.is_none() {
            if accounts.len() > MAX_ACCOUNTS {
                return Err(invalid());
            }
            let mut ids = BTreeSet::new();
            accounts.retain(|a| ids.insert(a.account_id.clone()));
            return Ok(accounts);
        }
        if !seen.insert(page.next_cursor.clone())
            || seen.len() > MAX_ACCOUNTS
            || accounts.len() >= MAX_ACCOUNTS
        {
            return Err(PluginFault::new(
                ErrorCode::Capacity,
                "账号目录过大或宿主分页无效",
            ));
        }
        cursor = page.next_cursor;
    }
}

pub(crate) async fn refresh(
    lock: &tokio::sync::Mutex<()>,
    host: &HostClient,
    request: RefreshRequest,
) -> Result<Value, PluginFault> {
    if request.account_ids.is_empty() || request.account_ids.len() > REFRESH_BATCH_LIMIT {
        return Err(PluginFault::new(
            ErrorCode::InvalidInput,
            "每批请选择 1–12 个账号查询额度",
        ));
    }
    let _lock = lock.try_lock().map_err(|_| {
        PluginFault::new(ErrorCode::Conflict, "已有额度查询正在运行，请稍后重新读取")
    })?;
    if let Some(key) = &request.client_key_id
        && !client_keys(host)
            .await?
            .iter()
            .any(|k| k.enabled && k.id == *key)
    {
        return Err(invalid());
    }
    let selected: BTreeSet<_> = request.account_ids.iter().map(String::as_str).collect();
    let accounts = account_facts(host, Some("openai".into()))
        .await?
        .into_iter()
        .filter(|account| account.enabled && selected.contains(account.account_id.as_str()))
        .collect();
    let accounts = scoped_accounts(host, accounts, request.client_key_id).await?;
    let mut members: BTreeSet<_> = accounts
        .iter()
        .map(|account| account.account_id.as_str())
        .collect();
    if members != selected {
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            "账号范围或启停状态已变化，请重新读取",
        ));
    }
    let mut results = BTreeMap::new();
    let mut receipts = BTreeMap::new();
    let verify = request.verify;
    // This is the explicit upstream operation. Keep it distinct from reading the page.
    let mut pending = JoinSet::new();
    let mut fill = |pending: &mut JoinSet<_>| {
        if let Some(account) = members.pop_first() {
            let id = account.to_owned();
            let host = host.clone();
            pending.spawn(async move {
                let before = if verify {
                    host.quota_facts(QuotaFactsQuery {
                        account_id: id.clone(),
                    })
                    .await
                    .ok()
                    .filter(|v| v.account_id == id && v.schema_version == 1)
                } else {
                    None
                };
                let started = now_ms();
                let result = host
                    .refresh_account_quota(QuotaFactsQuery {
                        account_id: id.clone(),
                    })
                    .await;
                let at = result
                    .as_ref()
                    .ok()
                    .filter(|v| v.account_id == id && v.schema_version == 1)
                    .and_then(|v| v.observed_at_ms);
                let was = before.as_ref().and_then(|v| v.observed_at_ms);
                let status = match result {
                    Ok(v) if v.account_id != id || v.schema_version != 1 => "failed",
                    Ok(_) if verify => observation_status(was, at, started, now_ms()),
                    Ok(value) if value.observed_at_ms.is_some() => "updated",
                    Ok(_) => "unobserved",
                    Err(err) if err.code == ErrorCode::Unsupported => "unsupported",
                    Err(_) => "failed",
                };
                (id, status, was, at)
            });
        }
    };
    for _ in 0..3 {
        fill(&mut pending);
    }
    while let Some(result) = pending.join_next().await {
        let (id, status, was, at) = result.map_err(|_| invalid())?;
        if verify {
            receipts.insert(id.clone(), json!({"before":was,"observed":at}));
        }
        results.insert(id, status);
        fill(&mut pending);
    }
    if verify {
        Ok(json!({"results":results,"receipts":receipts}))
    } else {
        Ok(json!({"results":results}))
    }
}

// A non-null timestamp alone can still refer to a previously cached observation.
fn observation_status(
    before: Option<i64>,
    after: Option<i64>,
    started: i64,
    finished: i64,
) -> &'static str {
    match after {
        None => "unobserved",
        Some(t) if t <= 0 || t > finished => "invalid",
        Some(t) if t < started || before.is_some_and(|old| t <= old) => "unchanged",
        Some(_) => "updated",
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::*;
    #[test]
    fn require_a_new_observation_for_this_call() {
        assert_eq!(observation_status(Some(5), Some(5), 10, 15), "unchanged");
        assert_eq!(observation_status(Some(12), Some(11), 10, 15), "unchanged");
        assert_eq!(observation_status(None, Some(7), 10, 15), "unchanged");
        assert_eq!(observation_status(None, None, 10, 15), "unobserved");
        assert_eq!(observation_status(Some(5), Some(16), 10, 15), "invalid");
        assert_eq!(observation_status(Some(5), Some(10), 10, 15), "updated");
    }
}
