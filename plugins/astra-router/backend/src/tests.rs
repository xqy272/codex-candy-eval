use super::*;
use serde_json::json;

#[test]
fn incomplete_install_and_misplaced_key_do_not_block_startup() {
    let cfg = settings::legacy(&json!({
        "alias":"demo", "upstreamModel":"astra", "accountIds":["acct_1"],
        "clientKeyIds":["sk-example"], "displayName":"sk-example"
    }));
    assert_eq!(cfg.alias, "demo");
    assert!(cfg.account_ids.contains("acct_1"));
    assert!(cfg.client_key_ids.is_empty());
    assert!(!json!(cfg).to_string().contains("sk-example"));
    let partial = settings::legacy(&json!({"upstreamModel":"astra"}));
    assert!(partial.account_ids.is_empty());
    assert!(partial.client_key_ids.is_empty());
}

#[test]
fn old_configuration_and_inflight_selection_survive_changes() {
    let r = router();
    let migrated = settings::legacy(&json!(&*r.config));
    assert_eq!(&migrated, r.config.as_ref());
    let _ticket = r
        .active
        .enter("active", Pool::Charity, r.config.clone())
        .unwrap();
    let mut edited = migrated;
    edited.alias = "different".into();
    assert_ne!(r.active.frozen("active").unwrap().alias, edited.alias);
    assert!(r.active.frozen("next").is_none());
}

#[test]
fn plain_catalog_is_derived_once_and_guest_catalog_stays_unchanged() {
    let r = router();
    let original = br#"{"data":[{"id":"astra","owned_by":"gateway"}]}"#.to_vec();
    let mut bytes = original.clone();
    r.config.label(&mut bytes, false).unwrap();
    assert_eq!(bytes, original);
    r.config.label(&mut bytes, true).unwrap();
    r.config.label(&mut bytes, true).unwrap();
    let result: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(result["data"].as_array().unwrap().len(), 2);
    assert_eq!(result["data"][1]["id"], "astra-public");
    assert_eq!(result["data"][1]["owned_by"], "gateway");
}

fn router() -> Router {
    let config = serde_json::from_value(json!({
        "alias":"astra-public", "displayName":"Astra 公益", "upstreamModel":"astra",
        "accountIds":["community1","community2"],"clientKeyIds":["key1"]
    }))
    .unwrap();
    Router {
        config: Arc::new(config),
        active: Arc::default(),
    }
}

fn request(id: &str, accounts: &[&str]) -> AccountScheduleRequest {
    let candidates: Vec<_> = accounts
        .iter()
        .map(|a| {
            json!({
                "account_id":a,"session_bound":false,"role":"ordinary","available":true,
                "weight":1,"in_flight":0,"maximum_concurrency":1
            })
        })
        .collect();
    serde_json::from_value(json!({"request_id":id,"attempt_index":1,"model":"astra","provider":"openai","candidates":candidates})).unwrap()
}

#[test]
fn config_defaults_and_registration() {
    let manifest = Manifest::from_author_slice(MANIFEST).unwrap();
    let defaults = settings::legacy(&json!({}));
    assert_eq!(defaults.alias, "gpt-6.3-astra-free");
    assert!(defaults.account_ids.is_empty());
    assert!(manifest.configuration_schema.get("required").is_none());
    let r = router();
    r.config.validate().unwrap();
    let _ticket = r
        .active
        .enter("1", Pool::Charity, r.config.clone())
        .unwrap();
    assert_eq!(
        r.route("1", "astra-public"),
        ModelRouteDecision::Route {
            provider: Some("openai".into()),
            model: Some("astra".into())
        }
    );
    assert_eq!(r.route("2", "astra-public"), ModelRouteDecision::Reject);
    assert_eq!(r.route("1", "astra"), ModelRouteDecision::Reject);
    assert_eq!(r.route("2", "astra"), ModelRouteDecision::Unhandled);
}

#[test]
fn invalid_configs_do_not_activate() {
    for id in [
        "",
        "sk-example",
        "sk_example",
        "a b",
        "__hidden",
        "*",
        "alias/path",
    ] {
        assert!(!valid_id(id));
    }
    let mut cfg = Arc::try_unwrap(router().config).ok().unwrap();
    cfg.alias = "ASTRA".into();
    assert!(cfg.validate().is_err());
    cfg.alias = "alias".into();
    cfg.account_ids.clear();
    assert!(cfg.validate().is_err());
    cfg.account_ids.insert("a".into());
    cfg.client_key_ids.clear();
    assert!(cfg.validate().is_err());
}

#[test]
fn catalog_preserves_capabilities_and_hides_unauthorized_alias() {
    let r = router();
    let mut bytes = serde_json::to_vec(
        &json!({"models":[{"slug":"astra","display_name":"Normal","context_window":128}]}),
    )
    .unwrap();
    let mut guest = bytes.clone();
    r.config.label(&mut bytes, true).unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["models"][0]["display_name"], "Normal");
    assert_eq!(v["models"][1]["display_name"], "Astra 公益");
    assert_eq!(v["models"][1]["context_window"], 128);
    bytes = std::mem::take(&mut guest);
    r.config.label(&mut bytes, false).unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["models"].as_array().unwrap().len(), 1);
    let mut empty = br#"{"models":[]}"#.to_vec();
    r.config.label(&mut empty, true).unwrap();
    assert_eq!(empty, br#"{"models":[]}"#);
}

#[test]
fn concurrent_scopes_are_disjoint_and_cancellation_cleans_up() {
    let r = router();
    let ticket = r
        .active
        .enter("1", Pool::Charity, r.config.clone())
        .unwrap();
    let _normal = r.active.enter("2", Pool::Normal, r.config.clone()).unwrap();
    assert!(r.active.enter("1", Pool::Normal, r.config.clone()).is_err());
    let ids = ["community1", "own", "community2"];
    assert_eq!(
        r.schedule(&request("1", &ids)),
        Decision::DelegateFiltered {
            exclude_account_ids: vec!["own".into()]
        }
    );
    assert_eq!(
        r.schedule(&request("2", &ids)),
        Decision::DelegateFiltered {
            exclude_account_ids: vec!["community1".into(), "community2".into()]
        }
    );
    drop(ticket);
    assert_eq!(r.schedule(&request("1", &ids)), Decision::Reject);
    assert!(r.active.enter("1", Pool::Normal, r.config.clone()).is_ok());
}

#[test]
fn pinned_or_retry_cannot_escape_the_pool() {
    let r = router();
    let _ticket = r
        .active
        .enter("1", Pool::Charity, r.config.clone())
        .unwrap();
    let mut req = request("1", &["own"]);
    req.candidates[0].role = gateway_plugin_sdk::call::policy::AccountScheduleRole::Pinned;
    req.attempt_index = 2;
    assert_eq!(r.schedule(&req), Decision::Reject);
    assert_eq!(r.schedule(&request("1", &[])), Decision::Reject);
    assert!(!r.matches(Pool::Charity, "own"));
    assert!(!r.matches(Pool::Normal, "community2"));
}

#[test]
fn host_keeps_queue_and_load_balancing() {
    let r = router();
    let _ticket = r
        .active
        .enter("1", Pool::Charity, r.config.clone())
        .unwrap();
    let mut req = request("1", &["community1", "community2"]);
    req.candidates[0].available = false;
    assert_eq!(r.schedule(&req), Decision::Delegate);
    req.candidates[1].available = false;
    assert_eq!(r.schedule(&req), Decision::Delegate);
}

#[test]
fn reject_target_changes_and_exclude_public_accounts_on_other_models() {
    let r = router();
    let _ticket = r
        .active
        .enter("1", Pool::Charity, r.config.clone())
        .unwrap();
    for (provider, model) in [
        ("openai", None),
        ("openai", Some("other")),
        ("xai", Some("astra")),
    ] {
        assert_eq!(r.pool("1", provider, model), None);
    }
    let mut other = request("other", &["own", "community1"]);
    other.model = Some("sol".into());
    assert_eq!(
        r.schedule(&other),
        Decision::DelegateFiltered {
            exclude_account_ids: vec!["community1".into()]
        }
    );
    assert_eq!(r.pool("unknown", "openai", Some("astra-public")), None);
}
