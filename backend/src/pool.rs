//! Account-pool data comes from CPR's public, non-secret projections.
mod quota;
pub(crate) mod rotation;

use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::{
        data::{AccountFacts, QuotaFactsQuery, QuotaHistoryQuery},
        services::{Operation, settings},
    },
    client::HostClient,
};
use quota::{DAY_MS, HISTORY_DAYS, History, Quota, WEEKLY};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::task::JoinSet;

const CONCURRENCY: usize = 8;
#[path = "../../shared/accounts.rs"]
mod accounts;
use accounts::{MAX_ACCOUNTS, account_label, now_ms, scoped_accounts};
pub(crate) use accounts::{account_facts, client_keys};
const HISTORY_CACHE_MS: i64 = 2 * 60_000;
pub(crate) async fn refresh(
    state: &PoolState,
    host: &HostClient,
    request: accounts::RefreshRequest,
) -> Result<Value, PluginFault> {
    accounts::refresh(&state.refresh, host, request).await
}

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
