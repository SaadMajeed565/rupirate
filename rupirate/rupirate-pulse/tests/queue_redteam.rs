//! Hostile pass over the queue-operations half: dashboard
//! exposure, payload leakage, XSS, SQL identifier injection,
//! and unbounded reads.
#![cfg(feature = "queues")]

use rupirate_pulse::{
    escape, payload_shape, DashboardAuth, PulseConfig, SupervisorPool, Supervisors,
};

#[test]
fn dashboard_never_authorizes_by_default() {
    let config = PulseConfig::default();
    assert!(!config.dashboard_enabled);
    assert!(config.access_token.is_empty());
    let auth = DashboardAuth::new(config);
    assert!(!auth.authorized(None));
    assert!(!auth.authorized(Some("")));
    assert!(!auth.authorized(Some("pulse")));
}

#[test]
fn config_refuses_injection_and_weak_tokens() {
    let config = PulseConfig {
        failed_jobs_table: "failed_jobs; DROP TABLE users".to_owned(),
        ..Default::default()
    };
    assert!(config.validate().is_err());
    let config = PulseConfig {
        jobs_table: "jobs WHERE 1=1".to_owned(),
        ..Default::default()
    };
    assert!(config.validate().is_err());
    let config = PulseConfig {
        dashboard_prefix: "../admin".to_owned(),
        ..Default::default()
    };
    assert!(config.validate().is_err());
    let config = PulseConfig {
        dashboard_enabled: true,
        access_token: "short".to_owned(),
        ..Default::default()
    };
    assert!(config.validate().is_err());
    let config = PulseConfig {
        retention_days: 0,
        ..Default::default()
    };
    assert!(config.validate().is_err());
    assert!(PulseConfig::default().validate().is_ok());
}

#[test]
fn watched_queues_are_bounded_and_parsed() {
    let mut config = PulseConfig::default();
    assert_eq!(config.watched_queues()[0].queue, "default");
    config.queues = "database:emails, redis:high ,plain".to_owned();
    let watched = config.watched_queues();
    assert_eq!(watched.len(), 3);
    assert_eq!(watched[1].connection, "redis");
    assert_eq!(watched[2].connection, "");
    config.queues = (0..500)
        .map(|i| format!("database:q{i}"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(config.watched_queues().len() <= 64);
}

#[test]
fn payload_shape_leaks_no_values() {
    let payload = r#"{"job":"ChargeCard","data":{"card":"4242424242424242","amount":100,"nested":{"token":"sekret"}},"hidden_context":{"password":"hunter2"}}"#;
    let (job, _, shape) = payload_shape(payload);
    assert_eq!(job.as_deref(), Some("ChargeCard"));
    let rendered = format!("{shape:?}");
    for secret in ["4242424242424242", "sekret", "hunter2"] {
        assert!(!rendered.contains(secret), "{rendered}");
    }
    // A huge payload shape is capped.
    let many = format!(
        "{{\"job\":\"X\",\"data\":{{{}}}}}",
        (0..500)
            .map(|i| format!("\"k{i}\":{i}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let (_, _, shape) = payload_shape(&many);
    assert!(shape.len() <= 64);
}

#[test]
fn html_escape_covers_attribute_and_tag_contexts() {
    assert_eq!(escape("\"><img src=x>"), "&quot;&gt;&lt;img src=x&gt;");
    assert_eq!(escape("a & b"), "a &amp; b");
}

#[test]
fn supervisor_pools_refuse_shell_and_flag_injection() {
    for pool in [
        SupervisorPool::new("a;id", "database"),
        SupervisorPool::new("ok", "database --queue=evil"),
        SupervisorPool::new("ok", "database").queues(&["$(id)"]),
        SupervisorPool::new("ok", "database").processes(10_000),
        SupervisorPool::new("ok", "database").concurrency(0),
    ] {
        assert!(pool.validate().is_err(), "{pool:?}");
        assert!(pool.command().is_err());
    }
    let supervisors = Supervisors::new()
        .with_pool(SupervisorPool::new("emails", "database"))
        .unwrap();
    assert!(supervisors
        .with_pool(SupervisorPool::new("emails", "redis"))
        .is_err());
}
