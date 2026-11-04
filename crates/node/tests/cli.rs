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
