use super::*;

fn machine() -> Machine {
    Machine::of(16 << 30, 8)
}

fn load(text: &str) -> anyhow::Result<Config> {
    let file = ConfigFile::from_text("config.yaml", text);
    Config::load(&file, file.infra()?, &machine())
}

#[test]
fn example_file_parses() {
    let file = ConfigFile::from_text(
        "config.example.yaml",
        include_str!("../../../../../config.example.yaml"),
    );
    Config::load(&file, file.infra().unwrap(), &machine()).unwrap();
}

#[test]
fn defaults_apply() {
    let cfg = load("").unwrap();
    assert_eq!(cfg.addr, "0.0.0.0:8088".parse().unwrap());
    assert_eq!(cfg.forward_timeout, Duration::from_secs(3605));
    assert_eq!(cfg.infra.planner_url, "http://127.0.0.1:8090");
    assert_eq!(cfg.infra.worker_url, "http://127.0.0.1:8092");
    assert_eq!(cfg.in_flight, machine::in_flight(&machine()));
    let cfg = load(
        "planner_url: http://planner:8090\nworker_url: http://worker:8092\ngateway:\n  addr: 127.0.0.1:9000\n  forward_timeout_ms: 3700000\n",
    )
    .unwrap();
    assert_eq!(cfg.addr, "127.0.0.1:9000".parse().unwrap());
    assert_eq!(cfg.forward_timeout, Duration::from_secs(3_700));
    assert_eq!(cfg.infra.planner_url, "http://planner:8090");
    assert_eq!(cfg.infra.worker_url, "http://worker:8092");
}

#[test]
fn rejects_unknown_keys_and_bad_values() {
    // The keys that moved to the planner are not the gateway's any more.
    for moved in ["default_country: US", "allow_private_hosts: true"] {
        let err = load(&format!("gateway:\n  {moved}\n")).unwrap_err();
        let key = moved.split(':').next().unwrap();
        assert!(err.to_string().contains(key), "{err}");
    }
    // Not longer than the longest the planner holds a sync request.
    for short in [0, 125_000, 3_602_000] {
        let err = load(&format!("gateway:\n  forward_timeout_ms: {short}\n")).unwrap_err();
        assert!(err.to_string().contains("forward_timeout_ms"), "{err}");
    }
    load("gateway:\n  forward_timeout_ms: 3602001\n").unwrap();
}
