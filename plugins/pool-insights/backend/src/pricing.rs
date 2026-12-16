//! Instance-local estimates. Prices are frozen on explicit save, never written to CPR pricing.
use crate::{accounts, history::DAY, invalid};
use gateway_plugin_sdk::{
    PluginFault,
    call::{
        host::{self, StateGetRequest, StateGetResult, StatePutRequest, StatePutResult},
        services::{Operation, settings::PricingOverrides, usage::UsageRecordData},
    },
    client::{HostClient, SessionError},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

type Rates = [f64; 4]; // USD / million, uncached input, cache read, output, cache write
type Book = BTreeMap<String, BTreeMap<String, Rates>>;

// CPR 3.65 adds supported_bands. Read only the two public, unmodified price sources.
struct CatalogQuery;
#[derive(Serialize, Deserialize)]
struct Catalog {
    defaults: PricingOverrides,
    synced: PricingOverrides,
}
impl Operation for CatalogQuery {
    const NAME: &'static str = "settings.pricing";
    type Input = ();
    type Output = Catalog;
}
async fn catalog(host: &HostClient) -> Option<Book> {
    let mut prices = host.service::<CatalogQuery>(()).await.ok()?;
    let mut result = Book::new();
    for source in [&mut prices.defaults, &mut prices.synced] {
        for (model, price) in source.remove("openai").unwrap_or_default() {
            for (name, p) in price.bands {
                if name == "image" {
                    continue;
                }
                let rates = [
                    p.input.parse().ok()?,
                    p.cache_read.parse().ok()?,
                    p.output.parse().ok()?,
                    p.cache_write.parse().ok()?,
                ];
                if !valid_rates(&rates) {
                    return None;
                }
                result.entry(model.clone()).or_default().insert(name, rates);
            }
        }
    }
    (!result.is_empty()).then_some(result)
}

#[derive(Deserialize, Serialize, Debug, Clone, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Purchase {
    price: f64,
    days: u16,
}
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Manual {
    model: String,
    standard: Rates,
    long: Option<Rates>,
}
#[derive(Deserialize, Serialize, Debug, Clone, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Config {
    purchase: Purchase,
    overrides: BTreeMap<String, Purchase>,
    fixed: f64,
    risk: f64,
    sale: f64,
    billed: Vec<String>,
    manual: Vec<Manual>,
}
#[derive(Serialize, Deserialize)]
struct Version {
    at: i64,
    saved: i64,
    config: Config,
    members: Vec<String>,
    book: usize,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Ledger {
    versions: Vec<Version>,
    books: Vec<Book>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: Option<u64>,
    config: Option<Config>,
    #[serde(default)]
    backfill: bool,
}

fn valid_rates(r: &Rates) -> bool {
    r.iter().all(|v| (0.0..=1_000_000.).contains(v))
}
fn valid(c: &Config) -> bool {
    let mut models = BTreeSet::new();
    (0.0..=100.).contains(&c.risk)
        && (0.0..=1_000_000.).contains(&c.fixed)
        && (0.0..=10_000.).contains(&c.sale)
        && std::iter::once(&c.purchase)
            .chain(c.overrides.values())
            .all(|p| (1..=3660).contains(&p.days) && (0.0..=1_000_000.).contains(&p.price))
        && c.billed.iter().collect::<BTreeSet<_>>().len() == c.billed.len()
        && c.manual.len() <= 100
        && c.manual.iter().all(|m| {
            !m.model.is_empty()
                && m.model.len() <= 256
                && !m.model.chars().any(char::is_whitespace)
                && models.insert(&m.model)
                && valid_rates(&m.standard)
                && m.long.as_ref().is_none_or(valid_rates)
        })
}
pub fn paid(profile: &Value) -> bool {
    profile["auth"] == "oauth"
        && profile["plan"]
            .as_str()
            .is_some_and(|v| !matches!(v.trim().to_lowercase().as_str(), "" | "free" | "unknown"))
}

pub async fn read(host: &HostClient) -> Result<(Option<u64>, Ledger), PluginFault> {
    let get = StateGetRequest {
        namespace: "economy".into(),
        key: "rates".into(),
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
        None => Ok((None, Ledger::default())),
    }
}
impl Ledger {
    fn append(
        &mut self,
        at: i64,
        saved: i64,
        config: Config,
        members: Vec<String>,
        mut book: Book,
    ) -> Result<(), PluginFault> {
        if self.versions.last().is_some_and(|v| v.at >= at) || !valid(&config) {
            return Err(invalid());
        }
        for m in &config.manual {
            let mut bands = BTreeMap::from([("standard".into(), m.standard)]);
            if let Some(long) = m.long {
                bands.insert("long_standard".into(), long);
            }
            book.insert(m.model.clone(), bands);
        }
        let index = self
            .books
            .iter()
            .position(|b| b == &book)
            .unwrap_or_else(|| {
                self.books.push(book);
                self.books.len() - 1
            });
        self.versions.push(Version {
            at,
            saved,
            config,
            members,
            book: index,
        });
        // Preserve every version that intersects the reporting period and its left boundary.
        let old = self
            .versions
            .partition_point(|v| v.at <= saved - 7 * DAY)
            .saturating_sub(1);
        if old > 0 {
            self.versions.drain(..old);
            let mut kept = Vec::new();
            let mut remap = BTreeMap::new();
            for v in &mut self.versions {
                v.book = *remap.entry(v.book).or_insert_with(|| {
                    kept.push(std::mem::take(&mut self.books[v.book]));
                    kept.len() - 1
                });
            }
            self.books = kept;
        }
        Ok(())
    }
    pub fn defaults(&self, id: &str) -> Option<(f64, u16)> {
        self.versions.last().map(|v| {
            let p = v.config.overrides.get(id).unwrap_or(&v.config.purchase);
            (p.price, p.days)
        })
    }
    pub async fn preview(&mut self, host: &HostClient) {
        if self.versions.is_empty() {
            self.books.push(catalog(host).await.unwrap_or_default());
        }
    }
    pub fn quote(&self, d: &UsageRecordData) -> Option<Quote> {
        let version = self.versions.iter().rev().find(|v| v.at <= d.started_at_ms);
        let book = if self.versions.is_empty() {
            self.books.first()?
        } else {
            self.books.get(version?.book)?
        };
        let model = d.model.as_deref()?;
        let bands = book.get(model)?;
        let tier = match d
            .service_tier
            .as_deref()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "default" | "standard" => "standard",
            "priority" | "fast" => "fast",
            "flex" => "flex",
            "ultrafast" => "ultrafast",
            _ => return None,
        };
        let t = &d.tokens;
        if t.image_input_tokens.is_some_and(|x| x.0 > 0)
            || t.image_output_tokens.is_some_and(|x| x.0 > 0)
        {
            return None;
        }
        let input = t.input_tokens?.0;
        let cache = t.cached_input_tokens?.0;
        let output = t.output_tokens?.0;
        let write = t.cache_write_input_tokens.unwrap_or_default().0;
        let uncached = input.checked_sub(cache)?.checked_sub(write)?;
        let amount = |r: &Rates| {
            (uncached as f64 * r[0]
                + cache as f64 * r[1]
                + output as f64 * r[2]
                + write as f64 * r[3])
                / 1e6
        };
        let base = amount(bands.get(tier)?);
        let long = input > 272_000;
        let reference = if long
            && (bands.contains_key("long_standard")
                || bands.contains_key(&format!("long_{tier}"))
                || matches!(model, "gpt-5.5-cyber" | "gpt-5.6-cyber"))
        {
            amount(bands.get(&format!("long_{tier}"))?)
        } else {
            base
        };
        let billed = version.is_some_and(|v| v.config.billed.contains(&d.client_key_ref));
        let revenue = version
            .filter(|_| billed)
            .map_or(0., |v| reference * v.config.sale);
        Some(Quote {
            reference,
            base,
            long,
            billed,
            revenue,
        })
    }
    pub fn costs(&self, ids: &[String], start: i64, end: i64) -> BTreeMap<String, Option<f64>> {
        ids.iter()
            .map(|id| {
                let mut amount = 0.;
                let mut covered = 0;
                for (i, v) in self.versions.iter().enumerate() {
                    let stop = self.versions.get(i + 1).map_or(end, |n| n.at.min(end));
                    let length = stop - v.at.max(start);
                    if length <= 0 || v.members.binary_search(id).is_err() {
                        continue;
                    }
                    let c = &v.config;
                    let p = c.overrides.get(id).unwrap_or(&c.purchase);
                    amount += (p.price / f64::from(p.days) * (1. + c.risk / 100.)
                        + c.fixed / 30. / v.members.len() as f64)
                        * length as f64
                        / DAY as f64;
                    covered += length;
                }
                (id.clone(), (covered == end - start).then_some(amount))
            })
            .collect()
    }
}
pub struct Quote {
    pub reference: f64,
    pub base: f64,
    pub long: bool,
    pub billed: bool,
    pub revenue: f64,
}

pub async fn handle(host: &HostClient, payload: &[u8]) -> Result<Value, PluginFault> {
    let req: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let (mut version, mut ledger) = read(host).await?;
    let book = catalog(host).await;
    if let Some(config) = req.config {
        if req.version != version || req.backfill && version.is_some() || !valid(&config) {
            return Err(invalid());
        }
        let keys = accounts::client_keys(host).await?;
        if config
            .billed
            .iter()
            .any(|id| !keys.iter().any(|k| k.enabled && k.id == *id))
        {
            return Err(invalid());
        }
        let ids: Vec<_> = accounts::account_facts(host, Some("openai".into()))
            .await?
            .into_iter()
            .map(|a| a.account_id)
            .collect();
        let profiles = crate::economics::profiles(host, &ids).await?;
        if profiles.len() != ids.len() {
            return Ok(
                json!({"blocked":"有账号的认证资料暂时不可用，无法确认固定开销的分摊人数。请重新读取账号后再保存。"}),
            );
        }
        let members: Vec<_> = profiles
            .keys()
            .filter(|id| paid(&profiles[*id]))
            .cloned()
            .collect();
        if config.overrides.keys().any(|id| !members.contains(id)) {
            return Err(invalid());
        }
        let now = accounts::now_ms();
        let at = if req.backfill { now - 7 * DAY } else { now };
        // Cost and manual prices can still be saved when the live catalog is unavailable.
        let snapshot = book.clone().unwrap_or_else(|| {
            let Some(last) = ledger.versions.last() else {
                return Book::default();
            };
            let mut prior = ledger.books[last.book].clone();
            for m in &last.config.manual {
                prior.remove(&m.model);
            }
            prior
        });
        ledger.append(at, now, config, members, snapshot)?;
        if serde_json::to_vec(&ledger).map_err(|_| invalid())?.len() > 230_000 {
            return Ok(json!({"full":true}));
        }
        let put = StatePutRequest {
            namespace: "economy".into(),
            key: "rates".into(),
            expected_version: version,
            value: json!(ledger),
        };
        let reply = host
            .call(host::STATE_PUT, json!(put), vec![])
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let result: StatePutResult = serde_json::from_value(reply.result).map_err(|_| invalid())?;
        version = Some(result.version);
    }
    Ok(json!({"version":version,"versions":ledger.versions,"books":ledger.books,"catalog":book}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gateway_plugin_sdk::call::services::usage::{
        UsageCost, UsageCount, UsageOutcome, UsageTokens,
    };
    fn config() -> Config {
        Config {
            purchase: Purchase {
                price: 60.,
                days: 30,
            },
            fixed: 30.,
            risk: 10.,
            sale: 0.15,
            billed: vec!["shared".into()],
            manual: vec![Manual {
                model: "test".into(),
                standard: [10., 1., 20., 15.],
                long: Some([20., 2., 30., 25.]),
            }],
            ..Default::default()
        }
    }
    fn request(at: i64) -> UsageRecordData {
        UsageRecordData {
            started_at_ms: at,
            completed_at_ms: Some(at + 1),
            client_key_ref: "shared".into(),
            model: Some("test".into()),
            requested_model: None,
            account_ref: Some("a".into()),
            provider: Some("openai".into()),
            protocol: String::new(),
            operation: String::new(),
            endpoint: String::new(),
            client_transport: String::new(),
            service_tier: None,
            outcome: UsageOutcome::Succeeded,
            cost: UsageCost::Unavailable,
            tokens: UsageTokens {
                input_tokens: Some(UsageCount(300000)),
                cached_input_tokens: Some(UsageCount(200000)),
                output_tokens: Some(UsageCount(10000)),
                ..Default::default()
            },
        }
    }
    #[test]
    fn split_cost_and_freeze_old_price() {
        let mut l = Ledger::default();
        let ids = vec!["a".into(), "b".into()];
        let mut c = config();
        c.overrides.insert(
            "b".into(),
            Purchase {
                price: 90.,
                days: 30,
            },
        );
        l.append(DAY, DAY, c.clone(), ids.clone(), Book::new())
            .unwrap();
        c.purchase.price = 120.;
        c.sale = 0.5;
        c.manual[0].long = None;
        l.append(2 * DAY, 2 * DAY, c, ids.clone(), Book::new())
            .unwrap();
        let old = l.quote(&request(2 * DAY - 1)).unwrap();
        let new = l.quote(&request(2 * DAY)).unwrap();
        assert!((old.reference - 2.7).abs() < 1e-8 && (old.base - 1.4).abs() < 1e-8);
        assert!((old.revenue - 0.405).abs() < 1e-8 && (new.revenue - 0.7).abs() < 1e-8);
        assert_eq!(l.costs(&ids, 0, DAY)["a"], None);
        let cost = l.costs(&ids, DAY, 3 * DAY);
        assert!((cost["a"].unwrap() - 7.6).abs() < 1e-8);
        assert!((cost["b"].unwrap() - 7.6).abs() < 1e-8);
        assert_eq!(l.costs(&ids[..1], DAY, 3 * DAY)["a"], cost["a"]);
        assert!(l.quote(&request(DAY - 1)).is_none());
    }
    #[test]
    fn cache_write_threshold_missing_data_and_self_use() {
        let mut l = Ledger::default();
        l.append(1, 1, config(), vec![], Book::new()).unwrap();
        let mut d = request(DAY);
        d.client_key_ref = "mine".into();
        d.tokens.input_tokens = Some(UsageCount(272000));
        d.tokens.cache_write_input_tokens = Some(UsageCount(2000));
        let q = l.quote(&d).unwrap();
        assert!(!q.billed && !q.long && q.revenue == 0.);
        assert!((q.reference - 1.13).abs() < 1e-8);
        d.tokens.input_tokens = Some(UsageCount(272001));
        assert!(l.quote(&d).unwrap().long);
        d.service_tier = Some("priority".into());
        assert!(l.quote(&d).is_none());
        d.service_tier = None;
        d.tokens.cached_input_tokens = Some(UsageCount(271000));
        assert!(l.quote(&d).is_none());
        d.tokens.cached_input_tokens = None;
        assert!(l.quote(&d).is_none());
    }
    #[test]
    fn retention_keeps_boundary_and_remaps_books() {
        let mut l = Ledger::default();
        let ids = vec!["a".into()];
        for day in [1, 2, 3, 10, 11] {
            let mut c = config();
            c.manual[0].standard[0] = day as f64;
            l.append(DAY * day, DAY * day, c, ids.clone(), Book::new())
                .unwrap();
        }
        assert_eq!(l.versions[0].at, 3 * DAY);
        assert_eq!(l.books.len(), 3);
        assert!((l.quote(&request(DAY * 5)).unwrap().base - 0.7).abs() < 1e-8);
        assert!(l.costs(&ids, 4 * DAY, 11 * DAY)["a"].is_some());
    }
    #[test]
    fn reject_invalid_and_non_subscription() {
        assert!(!paid(&json!({"auth":"api_key","plan":"plus"})));
        assert!(!paid(&json!({"auth":"oauth","plan":"free"})));
        assert!(!paid(&json!({"auth":"oauth","plan":null})));
        assert!(paid(&json!({"auth":"oauth","plan":"plus"})));
        let mut c = config();
        c.purchase.days = 0;
        assert!(!valid(&c));
        let mut c = config();
        c.manual.push(c.manual[0].clone());
        assert!(!valid(&c));
        let mut c = config();
        c.manual[0].standard[0] = -1.;
        assert!(!valid(&c));
    }
}
