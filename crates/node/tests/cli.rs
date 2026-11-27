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
    // D-216: version 4 is the exchange's default.
    assert_eq!(g["protocol_version"], 4);
    assert_eq!(g["epoch_length"], 10_000);
    version_4_is_the_default(&args, &d, &g);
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
fn version_4_is_the_default(args: &[&str], d: &Path, g: &Value) {
    let out = d.join("genesis-other.hex");
    let with = |extra: &[&'static str]| {
        let mut v = args.to_vec();
        v[2] = s(&out);
        v.extend(extra);
        v
    };
    let short = json(&node(&with(&["--epoch-length", "2000"])));
    assert_eq!(short["protocol_version"], 4);
    assert_eq!(short["epoch_length"], 2000);
    assert_ne!(short["chain_id"], g["chain_id"]);
    let loaded = sagittarius_node::config::load_genesis(&out).unwrap();
    assert_eq!(loaded.epoch_length(), Some(2_000));
    let v3 = json(&node(&with(&["--protocol-version", "3"])));
    assert_eq!(v3["protocol_version"], 3);
    assert_ne!(v3["chain_id"], g["chain_id"]);
    let v2 = json(&node(&with(&["--protocol-version", "2"])));
    assert_eq!(v2["protocol_version"], 2);
    assert_ne!(v2["chain_id"], g["chain_id"]);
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

/// D-188: `args` is refused as bad usage naming `--flag`.
fn refused(args: &[&str], flag: &str) {
    let out = node(args);
    assert_eq!(out.status.code(), Some(2), "{args:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(&format!("--{flag} given twice")),
        "{args:?}: {err}"
    );
    assert!(err.contains("usage:"), "{args:?}");
}

fn public_key(dir: &Path) -> String {
    json(&node(&["keygen", "--out", s(dir)]))["consensus_public_key"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// D-188: a single-value flag given twice is bad usage on every command,
/// whichever value comes first, and nothing is written; flags the usage
/// marks `...` still accumulate.
#[test]
fn a_repeated_single_value_flag_is_refused() {
    let d = tmp("repeated");
    let (key, other) = (public_key(&d.join("v0")), public_key(&d.join("v1")));
    let genesis = d.join("genesis.hex");
    let base = [
        "genesis",
        "--out",
        s(&genesis),
        "--validator",
        &key,
        "--validator",
        &other,
    ];
    // Repeatable flags accumulate.
    let funded = [
        &base[..],
        &[
            "--app",
            "exchange",
            "--fund-key",
            &key,
            "--fund-key",
            &other,
        ],
    ];
    assert_eq!(json(&node(&funded.concat()))["validators"], 2);
    std::fs::remove_file(&genesis).unwrap();
    // The issue's case, in both orders, and each single-value flag of `genesis`.
    for (flag, first, second) in [
        ("epoch-length", "1000", "2000"),
        ("epoch-length", "2000", "1000"),
        ("delta-ms", "50", "60"),
        ("base-ms", "200", "300"),
        ("cap-ms", "4000", "5000"),
        ("max-sync-blocks", "64", "32"),
        ("app", "exchange", "key-value"),
        ("fund-amount", "1", "2"),
        ("faucet", &key, &other),
        ("protocol-version", "2", "1"),
        ("out", s(&genesis), s(&genesis)),
    ] {
        let named = format!("--{flag}");
        let mut args = base.to_vec();
        if flag != "app" {
            args.extend(["--app", "exchange"]);
        }
        args.extend([named.as_str(), first, named.as_str(), second]);
        refused(&args, flag);
        assert!(!genesis.exists(), "--{flag}: no genesis is written");
    }
    json(&node(&base));
    other_commands_refuse_repeats(&genesis, &d.join("v0/consensus.key"), &key);
    let _ = std::fs::remove_dir_all(&d);
}

/// D-188, for the commands other than `genesis` (part of
/// `a_repeated_single_value_flag_is_refused`): `genesis` is a key-value
/// genesis file, `k` a consensus key file and `key` a public key.
fn other_commands_refuse_repeats(genesis: &Path, k: &Path, key: &str) {
    // {g} the genesis, {k} the key file, {p} the public key.
    for (line, flag) in [
        ("keygen --out a --out b", "out"),
        (
            "tx --genesis {g} --genesis {g} --key {k} --nonce 0 --put a=1",
            "genesis",
        ),
        (
            "tx --genesis {g} --key {k} --key {k} --nonce 0 --put a=1",
            "key",
        ),
        (
            "tx --genesis {g} --key {k} --nonce 0 --nonce 1 --put a=1",
            "nonce",
        ),
        ("run --config a.toml --config b.toml", "config"),
        (
            "load --genesis {g} --api 127.0.0.1:1 --rate 1 --rate 2 --duration 1",
            "rate",
        ),
        (
            "load --genesis {g} --api 127.0.0.1:1 --rate 1 --duration 1 --seed 1 --seed 2",
            "seed",
        ),
        (
            "set-change propose --genesis {g} --api 127.0.0.1:1 --api 127.0.0.1:2 --validator {p} --out c.json",
            "api",
        ),
        (
            "set-change sign --genesis {g} --change c.json --key {k} --out a.sig --out b.sig",
            "out",
        ),
        (
            "set-change submit --genesis {g} --change c.json --change d.json --signature a.sig --api 127.0.0.1:1",
            "change",
        ),
    ] {
        let line = line
            .replace("{g}", s(genesis))
            .replace("{k}", s(k))
            .replace("{p}", key);
        refused(&line.split_whitespace().collect::<Vec<_>>(), flag);
    }
    // Repeated actions still make one transaction with every action.
    let t = json(&node(&[
        "tx",
        "--genesis",
        s(genesis),
        "--key",
        s(k),
        "--nonce",
        "0",
        "--put",
        "a=1",
        "--put",
        "b=2",
        "--delete",
        "a",
    ]));
    let bytes = sagittarius_node::api::unhex(t["tx"].as_str().unwrap()).unwrap();
    let loaded = sagittarius_node::config::load_genesis(genesis).unwrap();
    let tx = sagittarius_types::Transaction::decode_entry(&bytes, loaded.limits()).unwrap();
    let limits = sagittarius_execution::BodyLimits::DEFAULT;
    let body = sagittarius_execution::Body::decode(&tx.body, &limits).unwrap();
    assert_eq!(body.ops.len(), 3);
}

/// D-222: a version 5 genesis with bonds, a registration and Bond/Unbond
/// transactions, offline.
#[test]
#[allow(clippy::too_many_lines)] // one offline flow, command by command
fn a_version_5_genesis_registrations_and_bonds() {
    use sagittarius_config::{Application, GenesisConfig};
    use sagittarius_node::api::unhex;
    let d = tmp("v5");
    let mut keys = Vec::new();
    for i in 0..5 {
        let out = json(&node(&["keygen", "--out", s(&d.join(format!("v{i}")))]));
        keys.push(out);
    }
    let client = json(&node(&["keygen", "--out", s(&d.join("client"))]));
    let genesis = d.join("genesis.hex");
    let operator = sagittarius_types::account_id(
        &sagittarius_crypto::Blake3Hasher,
        &sagittarius_types::PublicKeyBytes::new(
            unhex(client["consensus_public_key"].as_str().unwrap())
                .unwrap()
                .try_into()
                .unwrap(),
        ),
    );
    let operator_hex = sagittarius_node::api::hex(operator.as_bytes());
    let specs: Vec<String> = keys[..4]
        .iter()
        .map(|k| format!("{}:1", k["consensus_public_key"].as_str().unwrap()))
        .collect();
    let named = format!(
        "{}:{operator_hex}",
        keys[0]["consensus_public_key"].as_str().unwrap()
    );
    let mut args = vec![
        "genesis",
        "--out",
        s(&genesis),
        "--app",
        "exchange",
        "--protocol-version",
        "5",
        "--fund-key",
        client["consensus_public_key"].as_str().unwrap(),
        "--bond",
        "7000",
        "--min-bond",
        "700",
        "--evidence-window-ms",
        "20000",
        "--unbonding-ms",
        "30000",
        "--operator",
        &named,
    ];
    for spec in &specs {
        args.extend(["--validator", spec.as_str()]);
    }
    let g = json(&node(&args));
    assert_eq!(g["protocol_version"], 5);
    let text = std::fs::read_to_string(&genesis).unwrap();
    let config = GenesisConfig::from_bytes(&unhex(text.trim()).unwrap()).unwrap();
    let validated = config.validate().unwrap();
    let Application::Exchange(exchange) = validated.application() else {
        panic!("the exchange");
    };
    let bonds = exchange.bonding.as_ref().expect("a bond section");
    assert_eq!(bonds.bonding.min_bond, 700);
    assert_eq!(
        (bonds.bonding.evidence_window_ms, bonds.bonding.unbonding_ms),
        (20_000, 30_000)
    );
    assert_eq!(bonds.validators.len(), 4);
    assert!(bonds.validators.iter().all(|s| s.bond == 7_000));
    let v0 = keys[0]["validator_id"].as_str().unwrap();
    let named_stake = bonds
        .validators
        .iter()
        .find(|s| sagittarius_node::api::hex(s.validator.as_bytes()) == v0)
        .unwrap();
    assert_eq!(named_stake.operator, operator, "--operator names it");
    assert!(
        exchange
            .balances
            .iter()
            .any(|b| b.account == operator && b.asset == sagittarius_orderbook::AssetId(2)),
        "funded accounts hold STAKE too"
    );
    // A registration for the fifth key, and a bond to it.
    let v4 = keys[4]["validator_id"].as_str().unwrap();
    let r = json(&node(&[
        "register",
        "--genesis",
        s(&genesis),
        "--key",
        s(&d.join("v4").join("consensus.key")),
        "--operator",
        &operator_hex,
    ]));
    assert_eq!(r["validator"], v4);
    let entry = unhex(r["entry"].as_str().unwrap()).unwrap();
    assert_eq!(entry[0], sagittarius_types::ENTRY_REGISTRATION);
    let reg: sagittarius_types::Registration =
        sagittarius_types::decode_exact(&entry[1..], sagittarius_types::DecodeLimits::new(0, 0))
            .unwrap();
    assert!(reg.verify(*validated.context(), &sagittarius_crypto::Ed25519Verifier));
    assert_eq!(reg.operator, operator);
    let bond = format!("{v4}:2000");
    let unbond = format!("{v4}:500");
    let tx = json(&node(&[
        "tx",
        "--genesis",
        s(&genesis),
        "--key",
        s(&d.join("client").join("consensus.key")),
        "--nonce",
        "0",
        "--bond",
        &bond,
        "--unbond",
        &unbond,
    ]));
    let tx: sagittarius_types::Transaction = sagittarius_types::decode_exact(
        &unhex(tx["tx"].as_str().unwrap()).unwrap(),
        sagittarius_types::DecodeLimits::new(u32::MAX, 0),
    )
    .unwrap();
    let body = sagittarius_orderbook::Body::decode(&tx.body).unwrap();
    assert!(matches!(
        body.actions.as_slice(),
        [
            sagittarius_orderbook::Action::Bond { amount: 2_000, .. },
            sagittarius_orderbook::Action::Unbond { amount: 500, .. }
        ]
    ));
    // Stake flags need version 5; a registration needs a version 5 chain.
    let mut v4_args = args.clone();
    let at = v4_args.iter().position(|a| *a == "5").unwrap();
    v4_args[at] = "4";
    assert_eq!(node(&v4_args).status.code(), Some(2));
    let old = d.join("v4genesis.hex");
    let out = node(&[
        "genesis",
        "--out",
        s(&old),
        "--app",
        "exchange",
        "--validator",
        &specs[0],
    ]);
    assert!(out.status.success());
    assert_eq!(
        node(&[
            "register",
            "--genesis",
            s(&old),
            "--key",
            s(&d.join("v4").join("consensus.key")),
            "--operator",
            &operator_hex
        ])
        .status
        .code(),
        Some(2)
    );
}
