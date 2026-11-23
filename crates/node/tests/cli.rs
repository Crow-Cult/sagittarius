//! D-90, D-91: the binary's offline commands.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn node(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sagittarius-node"))
        .args(args)
        .output()
        .unwrap()
}

fn json(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sagittarius-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn keygen_genesis_and_tx_compose() {
    let d = tmp("compose");
    let mut keys = Vec::new();
    for i in 0..4 {
        let out = json(&node(&["keygen", "--out", s(&d.join(format!("v{i}")))]));
        assert_eq!(out["validator_id"].as_str().unwrap().len(), 64);
        keys.push(out["consensus_public_key"].as_str().unwrap().to_owned());
    }
    let genesis = d.join("genesis.hex");
    let mut args = vec![
        "genesis",
        "--out",
        s(&genesis),
        "--delta-ms",
        "50",
        "--base-ms",
        "200",
    ];
    let specs: Vec<String> = keys.iter().map(|k| format!("{k}:1")).collect();
    for spec in &specs {
        args.extend(["--validator", spec.as_str()]);
    }
    let g = json(&node(&args));
    assert_eq!(g["validators"], 4);
    // The same validators give the same chain.
    let again = d.join("again.hex");
    args[2] = s(&again);
    assert_eq!(json(&node(&args))["chain_id"], g["chain_id"]);
    assert_eq!(
        std::fs::read_to_string(&genesis).unwrap(),
        std::fs::read_to_string(&again).unwrap()
    );
    let key = d.join("v0/consensus.key");
    let t = json(&node(&[
        "tx",
        "--genesis",
        s(&genesis),
        "--key",
        s(&key),
        "--nonce",
        "0",
        "--put",
        "a=1",
    ]));
    assert_eq!(t["id"].as_str().unwrap().len(), 64);
    assert!(t["tx"].as_str().unwrap().len() > 2 * (32 + 8 + 64));
    // Keys are never overwritten.
    assert_eq!(
        node(&["keygen", "--out", s(&d.join("v0"))]).status.code(),
        Some(1)
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// D-123, D-125: an exchange genesis funds keys and load accounts, and
/// `tx` writes order bodies on it (and only on it).
#[test]
fn an_exchange_genesis_and_order_transactions() {
    let d = tmp("exchange");
    let mut specs = Vec::new();
    for i in 0..4 {
        let out = json(&node(&["keygen", "--out", s(&d.join(format!("v{i}")))]));
        specs.push(format!(
            "{}:1",
            out["consensus_public_key"].as_str().unwrap()
        ));
    }
    let client = json(&node(&["keygen", "--out", s(&d.join("client"))]));
    let client_key = client["consensus_public_key"].as_str().unwrap().to_owned();
    let genesis = d.join("genesis.hex");
    let mut args = vec!["genesis", "--out", s(&genesis), "--app", "exchange"];
    for spec in &specs {
        args.extend(["--validator", spec.as_str()]);
    }
    args.extend([
        "--fund-key",
        &client_key,
        "--fund",
        "7:3",
        "--faucet",
        &client_key,
    ]);
    let g = json(&node(&args));
    assert_eq!(g["protocol_version"], 2);
    assert_eq!(g["epoch_length"], 10_000);
    version_2_is_the_default(&args, &d, &g);
    assert_eq!(g["application"], "exchange");
    let loaded = sagittarius_node::config::load_genesis(&genesis).unwrap();
    let sagittarius_config::Application::Exchange(exchange) = loaded.application() else {
        panic!("an exchange genesis");
    };
    assert_eq!(exchange.balances.len(), 4 * 2, "four accounts, two assets");
    assert!(exchange.faucet.is_some());

    let key = d.join("client/consensus.key");
    let account = "ab".repeat(32);
    let t = json(&node(&[
        "tx",
        "--genesis",
        s(&genesis),
        "--key",
        s(&key),
        "--nonce",
        "0",
        "--place",
        "0:bid:6500000:2:gtc",
        "--cancel",
        "0:1:2:3",
        "--transfer",
        &format!("1:{account}:5"),
        "--mint",
        &format!("0:{account}:1"),
    ]));
    let bytes = sagittarius_node::api::unhex(t["tx"].as_str().unwrap()).unwrap();
    let tx = sagittarius_types::Transaction::decode_entry(&bytes, loaded.limits()).unwrap();
    let body = sagittarius_orderbook::Body::decode(&tx.body).unwrap();
    assert_eq!(body.actions.len(), 4);
    assert!(matches!(
        body.actions[0],
        sagittarius_orderbook::Action::Place {
            price: 6_500_000,
            size: 2,
            side: sagittarius_orderbook::Side::Bid,
            tif: sagittarius_orderbook::Tif::Gtc,
            ..
        }
    ));
    let base = [
        "tx",
        "--genesis",
        s(&genesis),
        "--key",
        s(&key),
        "--nonce",
        "1",
    ];
    for extra in [
        &["--put", "a=1"][..],
        &["--place", "0:up:1:1:gtc"],
        &["--cancel", "0:1"],
    ] {
        let out = node(&[&base[..], extra].concat());
        assert_eq!(out.status.code(), Some(2), "{extra:?}");
    }
    let kv_path = d.join("kv.hex");
    let mut kv = vec!["genesis", "--out", s(&kv_path), "--fund", "1:1"];
    kv.extend(["--validator", specs[0].as_str()]);
    assert_eq!(
        node(&kv).status.code(),
        Some(2),
        "funding needs the exchange"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// D-174: version 2 with 10,000 blocks per epoch unless asked otherwise
/// (`args` made the default exchange genesis `g`); versions 0 and 1 still
/// on request, and without an epoch length.
fn version_2_is_the_default(args: &[&str], d: &Path, g: &Value) {
    let out = d.join("genesis-other.hex");
    let with = |extra: &[&'static str]| {
        let mut v = args.to_vec();
        v[2] = s(&out);
        v.extend(extra);
        v
    };
    let short = json(&node(&with(&["--epoch-length", "2000"])));
    assert_eq!(short["protocol_version"], 2);
    assert_eq!(short["epoch_length"], 2000);
    assert_ne!(short["chain_id"], g["chain_id"]);
    let loaded = sagittarius_node::config::load_genesis(&out).unwrap();
    assert_eq!(loaded.epoch_length(), Some(2_000));
    let v1 = json(&node(&with(&["--protocol-version", "1"])));
    assert_eq!(v1["protocol_version"], 1);
    assert_eq!(v1["epoch_length"], Value::Null);
    assert_eq!(
        node(&with(&[
            "--protocol-version",
            "1",
            "--epoch-length",
            "2000"
        ]))
        .status
        .code(),
        Some(2)
    );
    assert!(!node(&with(&["--epoch-length", "1500"])).status.success());
}

#[test]
fn bad_usage_exits_with_two() {
    for args in [
        &[][..],
        &["frobnicate"],
        &["keygen"],
        &["keygen", "--out"],
        &["genesis", "--out", "x"],
        &["run", "--config", "a", "--extra", "b"],
    ] {
        let out = node(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("usage:"));
    }
    assert_eq!(
        node(&["run", "--config", "/nonexistent/node.toml"])
            .status
            .code(),
        Some(1)
    );
    assert!(node(&["version"]).status.success());
}
