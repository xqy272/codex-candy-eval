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
#[derive(Clone, Serialize, Deserialize)]
struct Version {
    at: i64,
    saved: i64,
    config: Config,
    members: Vec<String>,
    book: usize,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Ledger {
    versions: Vec<Version>,
    books: Vec<Book>,
    // Request-local actual purchases. Never persist them in the rate book.
    #[serde(skip)]
    registered: BTreeMap<String, crate::lifespan::Allocation>,
    #[serde(skip)]
    frozen: BTreeMap<String, Value>,
    #[serde(skip)]
    pub(super) inferred: BTreeSet<String>,
    #[serde(skip)]
    pub(super) unknown: BTreeMap<String, Option<i64>>,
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
pub fn free(profile: &Value) -> bool {
    profile["auth"] == "oauth"
        && profile["plan"]
            .as_str()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("free"))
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
    // Independent of membership, purchase price and sharing changes. A cache
    // miss only causes a rescan, it never changes the stored purchase.
    pub fn catalog_version(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_vec(self.books.get(self.versions.last()?.book)?)
            .ok()?
            .hash(&mut hash);
        Some(hash.finish() & ((1 << 53) - 1))
    }
    pub async fn load_prices(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        let (_, saved) = crate::archive::get(host, "prices".into()).await?;
        if !saved.is_null() {
            self.frozen = serde_json::from_value(saved).map_err(|_| invalid())?;
        }
        Ok(())
    }
    // Preserve the last named rate before the next save can prune the version
    // that held it. Only archive already committed rates.
    async fn freeze(&mut self, host: &HostClient) -> Result<(), PluginFault> {
        let (version, old) = crate::archive::get(host, "prices".into()).await?;
        if !old.is_null() {
            self.frozen = serde_json::from_value(old.clone()).map_err(|_| invalid())?;
        }
        for id in self.historical_ids() {
            if let Some(rate) = self.former_price(&id) {
                self.frozen.insert(id, rate);
            }
        }
        let value = json!(self.frozen);
        if !self.frozen.is_empty() && value != old {
            crate::archive::put(host, "prices".into(), version, value).await?;
        }
        Ok(())
    }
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
        self.retain_since(saved - 30 * DAY);
        // Older capacity comparisons can use a fixed price. Never evict the
        // seven-day billing window just to fit a new rate book.
        if serde_json::to_vec(&self).map_err(|_| invalid())?.len() > 230_000 {
            self.retain_since(saved - 7 * DAY);
        }
        Ok(())
    }
    fn retain_since(&mut self, boundary: i64) {
        let old = self
            .versions
            .partition_point(|v| v.at <= boundary)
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
    }
    pub fn historical_ids(&self) -> BTreeSet<String> {
        self.versions
            .iter()
            .flat_map(|v| v.members.iter().cloned())
            .collect()
    }
    // Use the last version which actually named this account. Neither the
    // membership date nor the configured price is proof of a purchase.
    pub fn former_price(&self, id: &str) -> Option<Value> {
        let mut versions = self
            .versions
            .iter()
            .filter(|v| v.members.binary_search_by(|m| m.as_str().cmp(id)).is_ok());
        let prior = self.frozen.get(id);
        let Some(first) = versions.clone().next() else {
            return prior.cloned();
        };
        let last = versions.next_back()?;
        let special = last.config.overrides.get(id);
        let price = special.unwrap_or_else(|| {
            self.versions
                .iter()
                .find(|v| {
                    v.config.purchase.price > 0.
                        && v.members.binary_search_by(|m| m.as_str().cmp(id)).is_ok()
                })
                .map_or(&first.config.purchase, |v| &v.config.purchase)
        });
        let use_prior = special.is_none()
            && prior.is_some_and(|p| {
                p["individual"] == false && p["price"].as_f64().is_some_and(|n| n > 0.)
            });
        let amount = if use_prior {
            prior?["price"].as_f64()?
        } else {
            price.price
        };
        let days = if use_prior {
            prior?["days"].as_u64()?
        } else {
            price.days.into()
        };
        Some(
            json!({"first":prior.and_then(|r|r["first"].as_i64()).unwrap_or(first.saved),"last":last.saved,"price":amount,"days":days,"individual":special.is_some()}),
        )
    }
    pub fn defaults(&self, id: &str) -> Option<(f64, u16)> {
        if let Some(rate) = self.former_price(id) {
            return Some((
                rate["price"].as_f64()?,
                u16::try_from(rate["days"].as_u64()?).ok()?,
            ));
        }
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
    // Operate only on the transient report ledger. Never save an inferred start.
    pub fn extend_preview(&mut self, start: i64) -> Option<i64> {
        let v = self.versions.first_mut().filter(|v| v.at > start)?;
        Some(std::mem::replace(&mut v.at, start))
    }
    pub fn current_preview(&mut self, start: i64) -> Result<(), PluginFault> {
        let mut latest = self.versions.pop().ok_or_else(invalid)?;
        self.versions.clear();
        latest.at = start;
        self.versions.push(latest);
        Ok(())
    }
    fn version(&self, d: &UsageRecordData) -> Option<&Version> {
        self.versions.iter().rev().find(|v| v.at <= d.started_at_ms)
    }
    pub fn sale(&self, d: &UsageRecordData) -> Option<f64> {
        let v = self.version(d)?;
        Some(if v.config.billed.contains(&d.client_key_ref) {
            v.config.sale
        } else {
            0.
        })
    }
    pub fn quote(&self, d: &UsageRecordData) -> Option<Quote> {
        self.calculate(d).ok()
    }
    pub fn calculate(&self, d: &UsageRecordData) -> Result<Quote, &'static str> {
        let book = if self.versions.is_empty() {
            self.books.first()
        } else {
            self.books.get(self.version(d).ok_or("history")?.book)
        }
        .filter(|b| !b.is_empty())
        .ok_or("catalog")?;
        let raw = d.model.as_deref().ok_or("model")?.trim();
        let normalized = raw.to_ascii_lowercase();
        let name = normalized.strip_prefix("openai/").unwrap_or(&normalized);
        // CPR 3.65.0 verified aliases. Prefer a price saved for the exact model.
        let alias = match name {
            "gpt-daybreak-blue-latest" => "gpt-5.6-sol",
            "gpt-daybreak-red-latest" => "gpt-5.6-cyber",
            "gpt-5.5-2026-04-23" => "gpt-5.5",
            "gpt-5.5-pro-2026-04-23" => "gpt-5.5-pro",
            "gpt-5.4-2026-03-05" => "gpt-5.4",
            "gpt-5.4-mini-2026-03-17" => "gpt-5.4-mini",
            "gpt-5.4-nano-2026-03-17" => "gpt-5.4-nano",
            "gpt-5.4-pro-2026-03-05" => "gpt-5.4-pro",
            _ => name,
        };
        let bands = book
            .get(raw)
            .or_else(|| book.get(name))
            .or_else(|| book.get(alias))
            .ok_or("model")?;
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
            _ => return Err("tier"),
        };
        let t = &d.tokens;
        if t.image_input_tokens.is_some_and(|x| x.0 > 0)
            || t.image_output_tokens.is_some_and(|x| x.0 > 0)
        {
            return Err("image");
        }
        let input = t.input_tokens.ok_or("tokens")?.0;
        let cache = t.cached_input_tokens.ok_or("tokens")?.0;
        let output = t.output_tokens.ok_or("tokens")?.0;
        let write = t.cache_write_input_tokens.unwrap_or_default().0;
        let uncached = input
            .checked_sub(cache)
            .and_then(|n| n.checked_sub(write))
            .ok_or("tokens")?;
        let amount = |r: &Rates| {
            (uncached as f64 * r[0]
                + cache as f64 * r[1]
                + output as f64 * r[2]
                + write as f64 * r[3])
                / 1e6
        };
        let base = amount(bands.get(tier).ok_or("tier")?);
        let long = input > 272_000;
        let reference = if long
            && (bands.contains_key("long_standard")
                || bands.contains_key(&format!("long_{tier}"))
                || matches!(alias, "gpt-5.5-cyber" | "gpt-5.6-cyber"))
        {
            amount(bands.get(&format!("long_{tier}")).ok_or("tier")?)
        } else {
            base
        };
        let billed = self
            .version(d)
            .is_some_and(|v| v.config.billed.contains(&d.client_key_ref));
        let revenue = self.sale(d).unwrap_or_default() * reference;
        Ok(Quote {
            reference,
            base,
            long,
            billed,
            revenue,
        })
    }
    pub(super) fn add_purchase(&mut self, id: String, p: crate::lifespan::Allocation) {
        self.registered.insert(id, p);
    }
    // Requested accounts only. Reuse the terms already loaded for this
    // report, without returning any purchase notes or historical IDs.
    pub(super) fn purchase_summary(&self, members: &[String]) -> BTreeMap<&str, Value> {
        self.registered
            .iter()
            .filter(|(id, _)| members.binary_search(id).is_ok())
            .filter_map(|(id, p)| {
                let (_, last, _) = p.terms.last()?;
                let days = (p.end - p.start) / DAY;
                if days <= 0 {
                    return None;
                }
                let gross: f64 = p
                    .terms
                    .iter()
                    .map(|(a, b, rate)| ((b - a) / DAY) as f64 * rate)
                    .sum();
                // Early settlement is a transfer of prepaid cost into the last
                // day, not an additional payment.
                let net = gross + p.events.iter().map(|(_, value)| value).sum::<f64>() - p.loss;
                let mut summary = json!({"amount":(net*100.).round().max(0.)/100.,"elapsed":days,
                    "term":(last-p.start)/DAY,"estimated":self.inferred.contains(id)});
                if let Some(paid) = p.replacement_price {
                    summary["replacement"] = json!(if paid == 0. { "free" } else { "paid" });
                }
                if p.closed {
                    summary["closed"] = json!(true);
                }
                Some((id.as_str(), summary))
            })
            .collect()
    }
    pub(super) fn clip_service(&mut self, id: &str, at: i64) {
        // A downgrade stops service. Refunds and already confirmed adjustments
        // keep their own dates, even outside the service interval.
        if let Some(p) = self.registered.get_mut(id) {
            p.end = p.end.min(at);
        }
        if let Some(end) = self.unknown.get_mut(id) {
            *end = Some(end.map_or(at, |t| t.min(at)));
        }
    }
    pub(super) fn service(&self, id: &str) -> Option<(i64, i64)> {
        self.registered.get(id).map(|p| (p.start, p.end))
    }
    pub(super) fn shared(&self, start: i64, end: i64) -> bool {
        self.versions.iter().enumerate().any(|(i, v)| {
            v.at < end
                && self.versions.get(i + 1).is_none_or(|n| n.at > start)
                && v.config.sale > 0.
                && !v.config.billed.is_empty()
        })
    }
    pub(super) fn fixed(&self, start: i64, end: i64) -> f64 {
        self.versions
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let stop = self.versions.get(i + 1).map_or(end, |n| end.min(n.at));
                v.config.fixed / 30. * (stop - start.max(v.at)).max(0) as f64 / DAY as f64
            })
            .sum()
    }
    pub(super) fn purchases(&self, start: i64, end: i64) -> f64 {
        self.registered
            .values()
            .map(|p| p.amount(start, end, true))
            .sum()
    }
    pub fn registered(&self, id: &str) -> bool {
        self.registered.contains_key(id)
    }
    pub fn members_between(&self, start: i64, end: i64) -> BTreeSet<String> {
        self.versions
            .iter()
            .enumerate()
            .filter(|(i, v)| v.at < end && self.versions.get(i + 1).is_none_or(|n| n.at > start))
            .flat_map(|(_, v)| v.members.iter().cloned())
            .collect()
    }
    pub fn has_member(&self, d: &UsageRecordData, id: &String) -> bool {
        if let Some(p) = self.registered.get(id) {
            return (p.start..p.end).contains(&d.started_at_ms);
        }
        self.version(d)
            .is_some_and(|v| v.members.binary_search(id).is_ok())
    }
    #[cfg(test)]
    pub fn costs(&self, ids: &[String], start: i64, end: i64) -> BTreeMap<String, Option<f64>> {
        self.participation(ids, start, end)
            .into_iter()
            .map(|(id, (amount, covered))| (id, (covered == end - start).then_some(amount)))
            .collect()
    }
    pub fn covers_start(&self, start: i64) -> bool {
        self.versions.first().is_some_and(|v| v.at <= start)
    }
    pub fn participation(
        &self,
        ids: &[String],
        start: i64,
        end: i64,
    ) -> BTreeMap<String, (f64, i64)> {
        ids.iter()
            .map(|id| (id.clone(), self.member_cost(id, start, end)))
            .collect()
    }
    pub fn member_cost(&self, id: &str, start: i64, end: i64) -> (f64, i64) {
        let purchase = self.registered.get(id);
        let unknown = self.unknown.get(id);
        let end = unknown.and_then(|v| *v).map_or(end, |stop| end.min(stop));
        let mut amount = purchase.map_or(0., |p| p.amount(start, end, true));
        let (start, end) = purchase.map_or((start, end), |p| (start.max(p.start), end.min(p.end)));
        if end <= start {
            return (amount, 0);
        }

        let mut covered = 0;
        for (i, v) in self.versions.iter().enumerate() {
            let stop = self.versions.get(i + 1).map_or(end, |n| n.at.min(end));
            let length = stop - v.at.max(start);
            if length <= 0 || v.members.binary_search_by(|m| m.as_str().cmp(id)).is_err() {
                continue;
            }
            let c = &v.config;
            let p = c.overrides.get(id).unwrap_or(&c.purchase);
            let estimate = if purchase.is_some() || unknown.is_some() {
                0.
            } else {
                p.price / f64::from(p.days) * (1. + c.risk / 100.)
            };
            amount +=
                (estimate + c.fixed / 30. / v.members.len() as f64) * length as f64 / DAY as f64;
            covered += length;
        }
        (
            amount,
            if purchase.is_some() {
                end - start
            } else {
                covered
            },
        )
    }
    // Only the membership overlap contributes to the daily rate, including at price changes.
    pub fn adjustments(&self, start: i64, end: i64) -> f64 {
        self.registered
            .values()
            .map(|p| p.amount(start, end, true) - p.amount(start, end, false))
            .sum()
    }
    pub fn weekly_rate(&self, id: &str, start: i64, end: i64) -> Option<f64> {
        let (amount, covered) = self.member_cost(id, start, end);
        let recurring = self.registered.get(id).map_or(amount, |p| {
            amount - p.amount(start, end, true) + p.amount(start, end, false)
        });
        (covered > 0).then(|| recurring * (7 * DAY) as f64 / covered as f64)
    }
}
#[derive(Clone)]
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
        let mut ids = ledger.historical_ids();
        ids.extend(members.iter().cloned());
        crate::archive::remember(host, ids).await?;
        ledger.freeze(host).await?;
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
pub(crate) mod tests {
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
    pub(crate) fn request(at: i64) -> UsageRecordData {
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
    fn removed_member_keeps_last_named_rate() {
        let mut l = Ledger::default();
        let mut c = config();
        c.overrides.insert(
            "gone".into(),
            Purchase {
                price: 35.,
                days: 28,
            },
        );
        l.append(DAY, 2 * DAY, c, vec!["gone".into()], Book::new())
            .unwrap();
        l.append(
            3 * DAY,
            3 * DAY,
            config(),
            vec!["other".into()],
            Book::new(),
        )
        .unwrap();
        let rate = l.former_price("gone").unwrap();
        assert_eq!(rate["price"], 35.);
        assert_eq!(rate["days"], 28);
        assert_eq!(rate["first"], 2 * DAY);
        assert!(l.former_price("unknown").is_none());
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
        assert_eq!(l.weekly_rate("a", 0, DAY), None);
        assert_eq!(
            l.weekly_rate("a", 0, 2 * DAY),
            l.weekly_rate("a", DAY, 2 * DAY)
        );
        assert!((l.weekly_rate("a", 0, 3 * DAY).unwrap() - 3.8 * 7.).abs() < 1e-8);
        assert!(l.weekly_rate("a", 2 * DAY, 3 * DAY) > l.weekly_rate("a", DAY, 2 * DAY));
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
    fn simulate_current_shared_keys_for_the_whole_period() {
        let mut l = Ledger::default();
        assert!(l.current_preview(0).is_err());
        let mut initial = config();
        initial.billed.clear();
        l.append(DAY, DAY, initial, vec!["a".into()], Book::new())
            .unwrap();
        l.append(
            DAY + 13000,
            DAY + 13000,
            config(),
            vec!["a".into()],
            Book::new(),
        )
        .unwrap();
        l.extend_preview(0);
        assert_eq!(l.quote(&request(1)).unwrap().revenue, 0.);
        l.current_preview(0).unwrap();
        assert!(l.quote(&request(1)).unwrap().revenue > 0.);
    }
    #[test]
    fn saved_membership_splits_cost_by_time() {
        let mut l = Ledger::default();
        l.append(DAY, DAY, config(), vec!["a".into()], Book::new())
            .unwrap();
        l.append(2 * DAY, 2 * DAY, config(), vec!["b".into()], Book::new())
            .unwrap();
        let parts = l.participation(&["a".into(), "b".into(), "c".into()], DAY, 3 * DAY);
        assert_eq!(parts["a"], (3.2, DAY));
        assert_eq!(parts["b"], (3.2, DAY));
        assert_eq!(parts["c"], (0., 0));
        assert!(!l.covers_start(0));
    }
    #[test]
    fn preview_is_local_and_preserves_prices_and_members() {
        let mut l = Ledger::default();
        let mut c = config();
        c.manual[0].model = "gpt-5.6-sol".into();
        l.append(DAY, DAY, c, vec!["a".into()], Book::new())
            .unwrap();
        let mut r = request(1);
        r.model = Some("OpenAI/GPT-Daybreak-Blue-latest".into());
        assert_eq!(l.calculate(&r).err(), Some("history"));
        assert_eq!(l.extend_preview(0), Some(DAY));
        assert!(l.quote(&r).unwrap().long);
        assert_eq!(l.extend_preview(0), None);
        let costs = l.costs(&["a".into(), "b".into()], 0, DAY);
        assert_eq!(costs["a"], Some(3.2));
        assert_eq!(costs["b"], None);
        r.tokens.input_tokens = None;
        assert_eq!(l.calculate(&r).err(), Some("tokens"));
        r.model = Some("gpt-5.6-sol-future".into());
        assert_eq!(l.calculate(&r).err(), Some("model"));
    }
    #[test]
    fn retention_keeps_boundary_and_remaps_books() {
        let mut l = Ledger::default();
        let ids = vec!["a".into()];
        for day in [1, 2, 3, 10, 33] {
            let mut c = config();
            c.manual[0].standard[0] = day as f64;
            l.append(DAY * day, DAY * day, c, ids.clone(), Book::new())
                .unwrap();
        }
        assert_eq!(l.versions[0].at, 3 * DAY);
        assert_eq!(l.books.len(), 3);
        assert!((l.quote(&request(DAY * 5)).unwrap().base - 0.7).abs() < 1e-8);
        assert!(l.costs(&ids, 4 * DAY, 11 * DAY)["a"].is_some());
        l.retain_since(26 * DAY);
        assert_eq!(l.versions[0].at, 10 * DAY);
        assert_eq!(l.books.len(), 2);
    }
    #[test]
    fn actual_purchase_replaces_theoretical_cost_and_stops_at_closure() {
        let mut l = Ledger::default();
        l.registered.insert(
            "a".into(),
            crate::lifespan::Allocation {
                start: DAY,
                end: 11 * DAY,
                terms: vec![(DAY, 11 * DAY, 6.)],
                ..Default::default()
            },
        );
        assert_eq!(l.member_cost("a", 0, 15 * DAY), (60., 10 * DAY));
        assert_eq!(l.member_cost("a", 11 * DAY, 12 * DAY), (0., 0));
        assert_eq!(l.weekly_rate("a", DAY, DAY + 1), Some(42.));
        let mut c = config();
        c.risk = 50.;
        c.fixed = 30.;
        l.append(DAY, DAY, c, vec!["a".into(), "b".into()], Book::new())
            .unwrap();
        assert_eq!(l.member_cost("a", 0, 2 * DAY), (6.5, DAY));
        assert_eq!(l.member_cost("b", DAY, 2 * DAY), (3.5, DAY));
        assert!(!l.has_member(&request(12 * DAY), &"a".into()));
        assert!(serde_json::to_value(l).unwrap().get("registered").is_none());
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

    #[test]
    fn automatic_purchase_stops_after_term_and_common_cost_is_conserved() {
        let mut l = Ledger::default();
        let mut c = config();
        c.risk = 0.;
        c.fixed = 30.;
        l.append(DAY, DAY, c, vec!["a".into(), "b".into()], Book::new())
            .unwrap();
        let end = 38 * DAY;
        for (id, last) in [("a", Some(4)), ("b", None)] {
            l.add_purchase(
                id.into(),
                crate::lifespan::estimate(DAY, 0, last, 60., 30, end).unwrap(),
            );
        }
        assert_eq!(l.purchases(DAY, end), 120.);
        assert_eq!(l.purchases(37 * DAY, end), 0.);
        assert_eq!(l.fixed(37 * DAY, end), 1.);
        let assigned = l.member_cost("a", 37 * DAY, end).0 + l.member_cost("b", 37 * DAY, end).0;
        assert_eq!(assigned, 0.5);
        assert_eq!(l.fixed(37 * DAY, end) - assigned, 0.5);
    }
    #[test]
    fn frozen_rate_survives_pruning_without_invalidating_delivery_for_purchase_edits() {
        let mut l = Ledger::default();
        let mut c = config();
        c.overrides.insert(
            "old".into(),
            Purchase {
                price: 32.,
                days: 24,
            },
        );
        l.append(DAY, DAY, c, vec!["a".into(), "old".into()], Book::new())
            .unwrap();
        let fingerprint = l.catalog_version();
        for id in ["a", "old"] {
            l.frozen.insert(id.into(), l.former_price(id).unwrap());
        }
        let mut change = config();
        change.purchase.price = 80.;
        l.append(2 * DAY, 2 * DAY, change, vec!["a".into()], Book::new())
            .unwrap();
        l.retain_since(3 * DAY);
        assert_eq!(l.defaults("a"), Some((60., 30)));
        assert_eq!(l.defaults("old"), Some((32., 24)));
        assert_eq!(l.catalog_version(), fingerprint);
        let mut changed = config();
        changed.manual[0].standard[0] += 1.;
        l.append(4 * DAY, 4 * DAY, changed, vec!["a".into()], Book::new())
            .unwrap();
        assert_ne!(l.catalog_version(), fingerprint);
    }
    #[test]
    fn replacement_links_are_independent_of_historical_credit_coverage() {
        let mut ledger = Ledger::default();
        let id = "former-4c53b4";
        let mut own = config();
        own.billed.clear();
        ledger
            .append(DAY, DAY, own, vec![id.into()], Book::new())
            .unwrap();
        ledger
            .append(3 * DAY, 3 * DAY, config(), vec![id.into()], Book::new())
            .unwrap();
        ledger.add_purchase(
            id.into(),
            crate::lifespan::estimate(DAY, 0, Some(4), 32., 24, 10 * DAY).unwrap(),
        );
        let mut h = crate::settlement::Historical::default();
        h.linked.insert(id.into());
        h.rows.insert(
            id.into(),
            json!({"partial":false,"start":DAY,"end":5*DAY,"usage":1414,"lastUsage":3*DAY-1}),
        );
        h.settle(&ledger, DAY, 8 * DAY, &BTreeMap::new());
        assert!(h.usage_gap && !h.revenue_gap && !h.cost_gap);
        assert!(h.gaps.is_empty());
        let mut later = crate::settlement::Historical {
            rows: h.rows,
            linked: h.linked,
            ..Default::default()
        };
        later.rows.get_mut(id).unwrap()["lastUsage"] = json!(4 * DAY);
        later.settle(&ledger, DAY, 8 * DAY, &BTreeMap::new());
        assert!(later.revenue_gap && !later.cost_gap);
        assert_eq!(later.gaps[0]["linked"], true);
        assert_eq!(later.gaps[0]["suffix"], "4c53b4");
        // The displayed amount includes four days of fixed costs, not a missing credit.
        assert_eq!(later.gaps[0]["cost"], 32. + 4.);
        assert!(!later.credit_gap_during(&ledger, DAY, 3 * DAY));
        assert!(later.credit_gap_during(&ledger, 3 * DAY, 4 * DAY));
        assert!(later.credit_gap_during(&ledger, 4 * DAY, 5 * DAY));
        assert!(!later.credit_gap_during(&ledger, 5 * DAY, 8 * DAY));
    }

    #[test]
    fn missing_historical_usage_blocks_only_a_possible_subsidy() {
        for shared in [false, true] {
            let mut l = Ledger::default();
            let mut c = config();
            if !shared {
                c.billed.clear();
            }
            c.fixed = 0.;
            l.append(DAY, DAY, c, vec!["former-123456".into()], Book::new())
                .unwrap();
            l.add_purchase(
                "former-123456".into(),
                crate::lifespan::estimate(DAY, 0, Some(4), 32., 24, 10 * DAY).unwrap(),
            );
            let mut h = crate::settlement::Historical::default();
            h.rows.insert(
                "former-123456".into(),
                json!({"partial":false,"start":DAY,"end":5*DAY,"usage":2}),
            );
            h.settle(&l, DAY, 8 * DAY, &BTreeMap::new());
            assert_eq!(h.cost, 32.);
            assert!(!h.cost_gap && h.usage_gap);
            assert_eq!(h.revenue_gap, shared);
            assert!(!json!(h.gaps).to_string().contains("former-"));
            let mut covered = crate::settlement::Historical {
                rows: h.rows.clone(),
                ..Default::default()
            };
            covered.settle(
                &l,
                DAY,
                8 * DAY,
                &BTreeMap::from([("former-123456".into(), 2)]),
            );
            assert!(!covered.usage_gap && !covered.revenue_gap);
            let mut after = crate::settlement::Historical {
                rows: h.rows,
                ..Default::default()
            };
            after.settle(&l, 5 * DAY, 8 * DAY, &BTreeMap::new());
            assert_eq!(after.count, 0);
        }
    }

    #[test]
    fn account_summary_preserves_zero_and_does_not_add_loss_twice() {
        let mut l = Ledger::default();
        for (id, value) in [
            (
                "a",
                json!({"price":32,"days":24,"start":1,"last":4,"offset":480,"charges":[{"kind":"refund","amount":5,"day":6}]}),
            ),
            (
                "b",
                json!({"price":0,"start":2,"offset":0,"replaces":"old"}),
            ),
            (
                "extra",
                json!({"price":5,"start":2,"offset":0,"replaces":"another","charges":[{"kind":"refund","amount":5,"day":3}]}),
            ),
            ("hidden", json!({"price":99,"start":2,"offset":0})),
            (
                "renew",
                json!({"price":60,"start":1,"offset":0,"charges":[{"kind":"renewal","day":15,"amount":30},{"kind":"card","day":10,"amount":7}]}),
            ),
        ] {
            let p: crate::lifespan::Purchase = serde_json::from_value(value).unwrap();
            l.add_purchase(id.into(), p.allocation(37 * DAY).unwrap());
        }
        l.add_purchase(
            "auto".into(),
            crate::lifespan::estimate(DAY, 0, None, 60., 30, 37 * DAY).unwrap(),
        );
        l.inferred.insert("auto".into());
        let m = l.purchase_summary(&[
            "a".into(),
            "auto".into(),
            "b".into(),
            "extra".into(),
            "renew".into(),
        ]);
        assert_eq!(
            m["a"],
            json!({"amount":27.0,"elapsed":4,"term":24,"estimated":false,"closed":true})
        );
        assert_eq!(
            m["auto"],
            json!({"amount":60.0,"elapsed":37,"term":30,"estimated":true})
        );
        assert_eq!(m["b"]["amount"], 0.);
        assert_eq!(m["b"]["replacement"], "free");
        assert_eq!(m["extra"]["amount"], 0.);
        assert_eq!(m["extra"]["replacement"], "paid");
        assert_eq!(m["renew"]["amount"], 97.);
        assert_eq!(m["renew"]["term"], 60);
        assert!(!m.contains_key("hidden"));
    }
}
