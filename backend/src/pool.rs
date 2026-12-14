//! Account-pool data comes from CPR's public, non-secret projections.
mod quota;
pub(crate) mod rotation;

use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::{
        data::{AccessQuery, AccountFacts, AccountFactsQuery, QuotaFactsQuery, QuotaHistoryQuery},
        host::{ClientKey, KeyListRequest},
        services::{Operation, settings},
    },
    client::HostClient,
};
use quota::{DAY_MS, HISTORY_DAYS, History, Quota, WEEKLY};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::task::JoinSet;

const CONCURRENCY: usize = 8;
const MAX_ACCOUNTS: usize = 10_000;
const HISTORY_CACHE_MS: i64 = 2 * 60_000;
const REFRESH_BATCH_LIMIT: usize = 12;

#[derive(Default)]
pub(crate) struct PoolState {
    history: Mutex<HashMap<String, CachedHistory>>,
    refresh: tokio::sync::Mutex<()>,
    rotation: tokio::sync::Mutex<()>,
}

struct CachedHistory {
    at_ms: i64,
    observed_at_ms: Option<i64>,
    reset_at_ms: Option<i64>,
    summary: History,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PoolAccount {
    id: String,
    name: String,
    email: Option<String>,
    enabled: bool,
    quota: Quota,
    history: History,
}

#[derive(Deserialize, Serialize)]
struct WarmupSettings {
    #[serde(rename(deserialize = "account_warmup_enabled"))]
    enabled: bool,
    #[serde(rename(deserialize = "account_warmup_cron"))]
    cron: String,
    #[serde(rename(deserialize = "account_warmup_model"))]
    model: Option<String>,
}

struct LoadWarmupSettings;
impl Operation for LoadWarmupSettings {
    const NAME: &'static str = settings::Load::NAME;
    type Input = ();
    type Output = WarmupSettings;
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OverviewRequest {
    client_key_id: Option<String>,
    #[serde(default)]
    history: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RefreshRequest {
    client_key_id: Option<String>,
    account_ids: Vec<String>,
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

fn account_label(account: &AccountFacts) -> String {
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
        if page.next_cursor == cursor || keys.len() >= MAX_ACCOUNTS {
            return Err(crate::history::invalid());
        }
        cursor = page.next_cursor;
    }
}

async fn scoped_accounts(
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
            return Err(crate::history::invalid());
        }
        for (account, access) in page.iter().zip(checked.accounts) {
            if access.account_id != account.account_id {
                return Err(crate::history::invalid());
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
            return Ok(accounts);
        }
        if page.next_cursor <= cursor || accounts.len() >= MAX_ACCOUNTS {
            return Err(PluginFault::new(
                ErrorCode::Capacity,
                "账号目录过大或宿主分页无效",
            ));
        }
        cursor = page.next_cursor;
    }
}

async fn quota(host: &HostClient, account: &AccountFacts, now: i64) -> Quota {
    let details = host
        .quota_details(QuotaFactsQuery {
            account_id: account.account_id.clone(),
        })
        .await
        .ok()
        .filter(|details| details.account_id == account.account_id);
    Quota::from_details(account.enabled, details, now_ms().max(now))
}

async fn usage_history(host: &HostClient, id: &str, quota: &Quota, now: i64) -> History {
    let mut samples = Vec::new();
    let mut cursor = None;
    // The newest pages are enough for a short-horizon estimate on busy accounts.
    for _ in 0..4 {
        let result = host
            .quota_history(QuotaHistoryQuery {
                account_id: id.into(),
                window_key: WEEKLY.into(),
                start_ms: now - HISTORY_DAYS * DAY_MS,
                end_ms: now + 1,
                cursor: cursor.clone(),
            })
            .await;
        let Ok(page) = result else { break };
        samples.extend(page.samples);
        if page.next_cursor.is_none() {
            samples.extend(page.baseline);
            return quota::summarize_history(samples, quota, now, false);
        }
        if page.next_cursor == cursor {
            break;
        }
        cursor = page.next_cursor;
    }
    quota::summarize_history(samples, quota, now, true)
}

async fn observation(
    host: &HostClient,
    state: &PoolState,
    account: &AccountFacts,
    history: bool,
    now: i64,
) -> PoolAccount {
    let quota = quota(host, account, now).await;
    let mut usage = History::default();
    if history && quota.weekly.is_some() {
        let cached = state.history.lock().ok().and_then(|rows| {
            rows.get(&account.account_id)
                .filter(|entry| {
                    now - entry.at_ms < HISTORY_CACHE_MS
                        && entry.observed_at_ms == quota.observed_at_ms
                        && entry.reset_at_ms == quota.reset()
                })
                .map(|entry| entry.summary.clone())
        });
        usage = match cached {
            Some(summary) => summary,
            None => {
                let summary = usage_history(host, &account.account_id, &quota, now_ms()).await;
                if let Ok(mut rows) = state.history.lock() {
                    if rows.len() >= MAX_ACCOUNTS {
                        rows.retain(|_, row| now - row.at_ms < HISTORY_CACHE_MS);
                    }
                    rows.insert(
                        account.account_id.clone(),
                        CachedHistory {
                            at_ms: now,
                            observed_at_ms: quota.observed_at_ms,
                            reset_at_ms: quota.reset(),
                            summary: summary.clone(),
                        },
                    );
                }
                summary
            }
        };
    }
    PoolAccount {
        id: account.account_id.clone(),
        name: account_label(account),
        email: account.email.clone(),
        enabled: account.enabled,
        quota,
        history: usage,
    }
}

async fn observations(
    host: &HostClient,
    state: &Arc<PoolState>,
    accounts: Vec<AccountFacts>,
    history: bool,
) -> Result<Vec<PoolAccount>, PluginFault> {
    let now = now_ms();
    let mut rows = Vec::new();
    let mut accounts = accounts.into_iter();
    let mut pending = JoinSet::new();
    let mut fill = |pending: &mut JoinSet<_>| {
        if let Some(account) = accounts.next() {
            let host = host.clone();
            let state = Arc::clone(state);
            pending.spawn(async move { observation(&host, &state, &account, history, now).await });
        }
    };
    for _ in 0..CONCURRENCY {
        fill(&mut pending);
    }
    while let Some(row) = pending.join_next().await {
        rows.push(row.map_err(|_| crate::history::invalid())?);
        fill(&mut pending);
    }
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(rows)
}

pub(crate) async fn overview(
    state: &Arc<PoolState>,
    host: &HostClient,
    request: OverviewRequest,
) -> Result<Value, PluginFault> {
    let now = now_ms();
    let (accounts, keys, rotation, settings) = tokio::join!(
        account_facts(host, Some("openai".into())),
        client_keys(host),
        rotation::load(host),
        host.service::<LoadWarmupSettings>(()),
    );
    let accounts = accounts?;
    let rotation = rotation?;
    let keys = keys?;
    let client_key_id = request.client_key_id;
    if client_key_id
        .as_ref()
        .is_some_and(|id| !keys.iter().any(|key| key.id == *id && key.enabled))
    {
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            "所选 Key 已停用或删除，请切换账号范围",
        ));
    }
    let scopes: Vec<_> = keys.into_iter().filter(|key| key.enabled).collect();
    let directory: Vec<_> = accounts.iter().map(|account| {
        json!({"id":account.account_id,"name":account_label(account),"enabled":account.enabled})
    }).collect();
    let rows = observations(
        host,
        state,
        scoped_accounts(host, accounts, client_key_id).await?,
        request.history,
    )
    .await?;
    let warmup = settings.ok();
    Ok(
        json!({"nowMs":now,"scopes":scopes,"directory":directory,"accounts":rows,"rotation":rotation,
        "historyLoaded":request.history,"warmup":warmup}),
    )
}

pub(crate) async fn refresh(
    state: &PoolState,
    host: &HostClient,
    request: RefreshRequest,
) -> Result<Value, PluginFault> {
    if request.account_ids.is_empty() || request.account_ids.len() > REFRESH_BATCH_LIMIT {
        return Err(PluginFault::new(
            ErrorCode::InvalidInput,
            "每批请选择 1–12 个账号查询额度",
        ));
    }
    let _lock = state.refresh.try_lock().map_err(|_| {
        PluginFault::new(ErrorCode::Conflict, "已有额度查询正在运行，请稍后重新读取")
    })?;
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
    // This is the explicit upstream operation. Keep it distinct from reading the page.
    let mut pending = JoinSet::new();
    let mut fill = |pending: &mut JoinSet<_>| {
        if let Some(account) = members.pop_first() {
            let id = account.to_owned();
            let host = host.clone();
            pending.spawn(async move {
                let result = host
                    .refresh_account_quota(QuotaFactsQuery {
                        account_id: id.clone(),
                    })
                    .await;
                let status = match result {
                    Ok(value) if value.observed_at_ms.is_some() => "updated",
                    Ok(_) => "unobserved",
                    Err(err) if err.code == ErrorCode::Unsupported => "unsupported",
                    Err(_) => "failed",
                };
                (id, status)
            });
        }
    };
    for _ in 0..3 {
        fill(&mut pending);
    }
    while let Some(result) = pending.join_next().await {
        let (id, status) = result.map_err(|_| crate::history::invalid())?;
        results.insert(id, status);
        fill(&mut pending);
    }
    Ok(json!({"results":results}))
}
