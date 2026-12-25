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
        .enter("active", Pool::Charity(0), r.config.clone())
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
        .enter("1", Pool::Charity(0), r.config.clone())
        .unwrap();
    assert_eq!(r.active.lookup("1"), Some(Pool::Charity(0)));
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
        .enter("1", Pool::Charity(0), r.config.clone())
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
        .enter("1", Pool::Charity(0), r.config.clone())
        .unwrap();
    let mut req = request("1", &["own"]);
    req.candidates[0].role = gateway_plugin_sdk::call::policy::AccountScheduleRole::Pinned;
    req.attempt_index = 2;
    assert_eq!(r.schedule(&req), Decision::Reject);
    assert_eq!(r.schedule(&request("1", &[])), Decision::Reject);
    assert!(!r.matches(Pool::Charity(0), "own"));
    assert!(!r.matches(Pool::Normal, "community2"));
}

#[test]
fn host_keeps_queue_and_load_balancing() {
    let r = router();
    let _ticket = r
        .active
        .enter("1", Pool::Charity(0), r.config.clone())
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
        .enter("1", Pool::Charity(0), r.config.clone())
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

use gateway_plugin_sdk::SendState;
use gateway_plugin_sdk::call::policy::{RetryDecision, RetryDecisionRequest};
use std::time::{Duration, Instant};

fn protected() -> Router {
    let mut r = router();
    Arc::make_mut(&mut r.config).limits = serde_json::from_value(json!({
        "retries":1,"rotations":0,"queueSeconds":10,"retryAfterSeconds":0,
        "noQueueSwitch":true,"shareGuardianLimit":true,
        "sites":[{"name":"shared","accounts":["community1","community2"],
        "perMinute":2,"intervalSeconds":2,"failureThreshold":2,"cooldownSeconds":30}]
    }))
    .unwrap();
    r.config.validate().unwrap();
    r
}

#[test]
fn narrow_request_settings_without_changing_catalog_or_global_policy() {
    let r = protected();
    let mut settings = json!({"runtime":{"model_mappings":{"other":"x"},"account_queue_timeout_seconds":4,
        "max_account_rotations":3,"max_retry_after_seconds":30,"openai_guardian_reserved_concurrency":5,
        "switch_account_on_queue_failure":true}});
    let mut catalog = settings.clone();
    r.config.apply(&mut catalog, None).unwrap();
    assert_eq!(catalog["runtime"]["max_account_rotations"], 3);
    r.config.apply(&mut settings, Some(0)).unwrap();
    assert_eq!(
        settings["runtime"],
        json!({"model_mappings":{"other":"x","astra-public":"astra"},
        "account_queue_timeout_seconds":4,"max_account_rotations":0,"max_retry_after_seconds":0,
        "openai_guardian_reserved_concurrency":0,"switch_account_on_queue_failure":false})
    );
    settings["runtime"]["model_mappings"]["astra-public"] = json!("conflict");
    assert!(r.config.apply(&mut settings, Some(0)).is_err());
}

#[test]
fn refuse_duplicate_foreign_or_unbounded_site_rules() {
    for invalid in [
        json!({"sites":[{"name":"n","accounts":["own"]}]}),
        json!({"sites":[{"name":"n","accounts":["community1"]},{"name":"b","accounts":["community1"]}]}),
        json!({"sites":[{"name":"n","accounts":["community1"],"failureThreshold":1}]}),
        json!({"queueSeconds":0}),
        json!({"retries":32}),
        json!({"rotations":32}),
    ] {
        let limits: policy::Limits = serde_json::from_value(invalid).unwrap();
        assert!(limits.validate(&router().config.account_ids).is_err());
    }
}

#[test]
fn scheduling_is_free_and_simultaneous_accounts_share_one_start() {
    let r = protected();
    let _ticket = r
        .active
        .enter("id", Pool::Charity(0), r.config.clone())
        .unwrap();
    let req = request("id", &["community1", "community2"]);
    assert_eq!(r.schedule(&req), Decision::Delegate);
    assert!(r.active.stations.view(&r.config.limits).is_empty());
    let winners = std::thread::scope(|s| {
        let handles: Vec<_> = (0..16)
            .map(|i| {
                let r = &r;
                s.spawn(move || {
                    r.permitted(
                        "id",
                        if i % 2 == 0 {
                            "community1"
                        } else {
                            "community2"
                        },
                        true,
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| u32::from(h.join().unwrap()))
            .sum::<u32>()
    });
    assert_eq!(winners, 1);
    assert_eq!(r.schedule(&req), Decision::Reject);
    assert!(r.active.stations.blocked_for(&r.config, 0).is_some());
    let mut partial = (*r.config).clone();
    partial.limits.sites[0].accounts.pop();
    assert!(r.active.stations.blocked_for(&partial, 0).is_none());
}

#[test]
fn rolling_window_expires_per_start_and_cooldown_survives_late_success() {
    let r = protected();
    let s = &r.config.limits.sites[0];
    let w = &r.active.stations;
    let now = Instant::now();
    let at = |n| now + Duration::from_secs(n);
    assert!(w.permit(s, true, now));
    assert!(!w.permit(s, true, at(1)));
    assert!(w.permit(s, true, at(2)));
    assert!(!w.permit(s, true, at(59)));
    assert!(w.permit(s, true, at(60)));
    w.feedback(s, Some(429), "unavailable", at(61));
    w.feedback(s, Some(200), "unavailable", at(62));
    assert!(!w.permit(s, true, at(90)));
    assert!(w.permit(s, true, at(91)));
}

fn error(index: u32) -> RetryDecisionRequest {
    RetryDecisionRequest {
        request_id: "id".into(),
        attempt_index: index,
        provider: "openai".into(),
        model: Some("astra".into()),
        error_kind: "server_error".into(),
        upstream_status: Some(503),
        send_state: SendState::Sent,
        remaining_routing_attempts: 10,
        remaining_deadline_ms: 5000,
        allowed_actions: vec![],
    }
}

#[test]
fn stop_ambiguous_or_exhausted_charity_retries_but_delegate_normal() {
    let mut r = protected();
    assert_eq!(r.retry(&error(2)), RetryDecision::Delegate);
    let t = r
        .active
        .enter("id", Pool::Charity(0), r.config.clone())
        .unwrap();
    assert_eq!(r.retry(&error(1)), RetryDecision::Delegate);
    assert_eq!(r.retry(&error(2)), RetryDecision::Stop);
    assert_eq!(
        r.retry(&RetryDecisionRequest {
            send_state: SendState::Ambiguous,
            ..error(1)
        }),
        RetryDecision::Stop
    );
    for status in [None, Some(200)] {
        assert_eq!(
            r.retry(&RetryDecisionRequest {
                upstream_status: status,
                ..error(1)
            }),
            RetryDecision::Stop
        );
    }
    drop(t);
    Arc::make_mut(&mut r.config).limits.retries = Some(0);
    let _t = r
        .active
        .enter("id", Pool::Charity(0), r.config.clone())
        .unwrap();
    assert_eq!(r.retry(&error(1)), RetryDecision::Stop);
}

#[test]
fn no_failover_and_duplicate_callbacks_do_not_charge_a_failure_twice() {
    let mut r = protected();
    let site = &mut Arc::make_mut(&mut r.config).limits.sites[0];
    site.no_failover = true;
    site.interval_seconds = 0;
    let ticket = r
        .active
        .enter("id", Pool::Charity(0), r.config.clone())
        .unwrap();
    assert!(r.permitted("id", "community1", true));
    r.active.attempts.mark("id", "community1", 1).unwrap();
    assert!(!r.permitted("id", "community2", false));
    r.record_status("id", 1, Some(503), "unavailable");
    assert_eq!(r.retry(&error(1)), RetryDecision::Delegate);
    assert!(r.permitted("id", "community1", true));
    r.active.attempts.mark("id", "community1", 2).unwrap();
    assert_eq!(r.retry(&error(2)), RetryDecision::Stop);
    assert_eq!(r.active.stations.view(&r.config.limits)[0]["cooling"], true);
    drop(ticket);
    assert!(r.active.attempts.account("id").is_none());
}

#[test]
fn server_error_threshold_uses_only_recent_reports() {
    let r = protected();
    let s = &r.config.limits.sites[0];
    let w = &r.active.stations;
    let now = Instant::now();
    let at = |n| now + Duration::from_secs(n);
    assert!(w.permit(s, true, now));
    w.feedback(s, Some(503), "unavailable", now);
    w.feedback(s, Some(503), "unavailable", at(60));
    assert!(w.permit(s, false, at(60)));
    w.feedback(s, Some(502), "unavailable", at(61));
    assert!(!w.permit(s, false, at(90)));
    assert!(w.permit(s, false, at(91)));
}

#[test]
fn recovery_deadline_survives_rotation_and_stops_before_dispatch() {
    let attempts = policy::Attempts::default();
    let now = Instant::now();
    attempts.mark("req", "one", 1).unwrap();
    assert!(attempts.within_window("req", Some(10), Some(1), now));
    attempts.mark("req", "two", 2).unwrap();
    assert!(!attempts.within_window("req", Some(10), Some(1), now));
    assert!(attempts.within_window("req", Some(10), Some(2), now + Duration::from_secs(9)));
    assert!(!attempts.within_window("req", Some(10), None, now + Duration::from_secs(10)));
    attempts.clear("req");
    assert!(attempts.within_window("req", Some(0), None, now));
}

#[test]
fn protected_requests_stop_on_permanent_rejections_and_zero_budget() {
    for (seconds, status, expected) in [
        (10, 403, RetryDecision::Stop),
        (0, 503, RetryDecision::Stop),
        (10, 503, RetryDecision::Delegate),
    ] {
        let mut r = protected();
        Arc::make_mut(&mut r.config).limits.recovery_seconds = Some(seconds);
        let _ticket = r
            .active
            .enter("id", Pool::Charity(0), r.config.clone())
            .unwrap();
        r.active.attempts.mark("id", "community1", 1).unwrap();
        assert_eq!(
            r.retry(&RetryDecisionRequest {
                upstream_status: Some(status),
                ..error(1)
            }),
            expected
        );
    }
}

#[test]
fn pause_keeps_accounts_in_their_pool_and_preserves_cooldown() {
    let mut r = protected();
    let second = policy::Site {
        name: "other".into(),
        accounts: vec!["community2".into()],
        paused: true,
        ..Default::default()
    };
    let sites = &mut Arc::make_mut(&mut r.config).limits.sites;
    sites[0].accounts.pop();
    sites[0].paused = true;
    sites.push(second);
    assert_eq!(
        r.active.stations.blocked_for(&r.config, 0),
        Some(policy::Block::Paused)
    );
    assert!(!r.permitted("id", "community1", true));
    assert!(!r.matches(Pool::Normal, "community1"));
    Arc::make_mut(&mut r.config).limits.sites[0].paused = false;
    assert_eq!(r.active.stations.blocked_for(&r.config, 0), None);
    let _t = r
        .active
        .enter("id", Pool::Charity(0), r.config.clone())
        .unwrap();
    assert_eq!(
        r.schedule(&request("id", &["community2", "own"])),
        Decision::Reject
    );
    assert_eq!(
        r.schedule(&request("id", &["community1"])),
        Decision::Delegate
    );
    assert!(r.permitted("id", "community1", true));
    r.active.attempts.mark("id", "community1", 1).unwrap();
    let req = RetryDecisionRequest {
        upstream_status: Some(429),
        error_kind: "quota_exhausted".into(),
        ..error(1)
    };
    assert_eq!(r.retry(&req), RetryDecision::Stop);
    assert!(matches!(
        r.active.stations.blocked_for(&r.config, 0),
        Some(policy::Block::Wait(1..))
    ));
    assert_eq!(
        r.active.stations.view(&r.config.limits)[0]["reason"],
        "quota_exhausted"
    );
    let mut paused = (*r.config).clone();
    paused.limits.sites[0].paused = true;
    assert_eq!(
        r.active.stations.blocked_for(&paused, 0),
        Some(policy::Block::Paused)
    );
    assert!(!r.permitted("id", "community1", false));
}

#[test]
fn cpr_permanent_failures_stop_even_with_inherited_budget() {
    let r = router();
    let _t = r
        .active
        .enter("id", Pool::Charity(0), r.config.clone())
        .unwrap();
    for kind in [
        "quota_exhausted",
        "permission_denied",
        "unauthorized",
        "unsupported",
        "invalid_request",
        "cancelled",
        "message_too_big",
    ] {
        let req = RetryDecisionRequest {
            error_kind: kind.into(),
            ..error(1)
        };
        assert_eq!(r.retry(&req), RetryDecision::Stop, "{kind}");
    }
    assert_eq!(r.retry(&error(1)), RetryDecision::Delegate);
    assert_eq!(
        r.retry(&RetryDecisionRequest {
            upstream_status: Some(403),
            ..error(1)
        }),
        RetryDecision::Stop
    );
    assert_eq!(
        r.retry(&RetryDecisionRequest {
            remaining_deadline_ms: 0,
            ..error(1)
        }),
        RetryDecision::Stop
    );
}

#[test]
fn model_selection_binds_target_account_and_station_scope() {
    let mut r = router();
    let mut cfg = json!(&*r.config);
    cfg["primaryAccountIds"] = json!(["community1"]);
    cfg["extraModels"] = json!([{"alias":"sol-public","upstreamModel":"sol","displayName":"Sol 公益","accountIds":["community2"]}]);
    cfg["limits"] = json!({"sites":[{"name":"A","accounts":["community1"],"paused":true},{"name":"B","accounts":["community2"],"perMinute":1}]});
    r.config = Arc::new(serde_json::from_value(cfg.clone()).unwrap());
    r.config.validate().unwrap();
    let _a = r
        .active
        .enter("a", Pool::Charity(0), r.config.clone())
        .unwrap();
    let _b = r
        .active
        .enter("b", Pool::Charity(1), r.config.clone())
        .unwrap();
    assert_eq!(
        r.active.stations.blocked_for(&r.config, 0),
        Some(policy::Block::Paused)
    );
    assert_eq!(r.active.stations.blocked_for(&r.config, 1), None);
    let mut req = request("b", &["community1", "own", "community2"]);
    assert_eq!(r.schedule(&req), Decision::Reject);
    req.model = Some("sol".into());
    assert_eq!(
        r.schedule(&req),
        Decision::DelegateFiltered {
            exclude_account_ids: vec!["community1".into(), "own".into()]
        }
    );
    req.request_id = "a".into();
    assert_eq!(r.schedule(&req), Decision::Reject);
    assert!(!r.matches(Pool::Normal, "community2"));
    for (key, value) in [
        ("alias", json!("ASTRA")),
        ("alias", json!("ASTRA-PUBLIC")),
        ("accountIds", json!(["own"])),
        ("accountIds", json!([])),
        ("displayName", json!("sk-example")),
    ] {
        let mut bad = cfg.clone();
        bad["extraModels"][0][key] = value;
        assert!(
            serde_json::from_value::<Config>(bad)
                .unwrap()
                .validate()
                .is_err()
        );
    }
    let mut bytes =
        serde_json::to_vec(&json!({"models":[{"slug":"sol","context_window":42}]})).unwrap();
    r.config.label(&mut bytes, true).unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["models"].as_array().unwrap().len(), 2);
    assert_eq!(doc["models"][1]["slug"], "sol-public");
    assert_eq!(doc["models"][1]["context_window"], 42);
}

#[test]
fn sent_transport_failure_is_recorded_without_inventing_a_status_or_replaying() {
    let r = protected();
    let _ticket = r
        .active
        .enter("id", Pool::Charity(0), r.config.clone())
        .unwrap();
    assert!(r.permitted("id", "community1", true));
    r.active.attempts.mark("id", "community1", 1).unwrap();
    let failed = RetryDecisionRequest {
        upstream_status: None,
        error_kind: "transport".into(),
        ..error(1)
    };
    assert_eq!(r.retry(&failed), RetryDecision::Stop);
    let activity = r.active.stations.view(&r.config.limits);
    assert_eq!(activity[0]["reason"], "transport");
    assert!(activity[0]["status"].is_null());
    assert_eq!(activity[0]["cooling"], false);
}
