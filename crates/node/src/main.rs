//! `sagittarius-node`: the validator binary (D-90).
//!
//! ```text
//! sagittarius-node keygen --out DIR
//! sagittarius-node genesis --out FILE --validator PUBKEY[:POWER]... [--delta-ms N]
//!                  [--base-ms N] [--cap-ms N] [--max-sync-blocks N]
//! sagittarius-node tx --genesis FILE --key FILE --nonce N (--put KEY=VALUE | --delete KEY)...
//! sagittarius-node run --config FILE
//! sagittarius-node version
//! ```
//!
//! Exit status: 0 on success, 1 on a runtime error, 2 on bad usage.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use sagittarius_config::GenesisConfig;
use sagittarius_execution::{Body, Op};
use sagittarius_node::api::{hex, unhex};
use sagittarius_node::config::{LogFormat, NodeConfig, load_genesis};
use sagittarius_node::{NodeSpec, keys, start};
use sagittarius_types::{Encode, ProtocolLimits, PublicKeyBytes, Timing, Transaction, ValidatorId};

const USAGE: &str = "usage:
  sagittarius-node keygen --out DIR
  sagittarius-node genesis --out FILE --validator PUBKEY[:POWER]... [--delta-ms N] [--base-ms N] [--cap-ms N] [--max-sync-blocks N]
  sagittarius-node tx --genesis FILE --key FILE --nonce N (--put KEY=VALUE | --delete KEY)...
  sagittarius-node run --config FILE
  sagittarius-node version";

enum Failure {
    Usage(String),
    Run(String),
}

fn usage(message: impl Into<String>) -> Failure {
    Failure::Usage(message.into())
}

fn run_err(e: impl std::fmt::Display) -> Failure {
    Failure::Run(e.to_string())
}

/// `--flag value` pairs, in order; repeated flags are kept.
fn flags(args: &[String]) -> Result<Vec<(String, String)>, Failure> {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let Some(name) = flag.strip_prefix("--") else {
            return Err(usage(format!("unexpected argument {flag:?}")));
        };
        let value = it
            .next()
            .ok_or_else(|| usage(format!("--{name} needs a value")))?;
        out.push((name.to_owned(), value.clone()));
    }
    Ok(out)
}

fn one<'a>(flags: &'a [(String, String)], name: &str) -> Result<&'a str, Failure> {
    let mut found = flags.iter().filter(|(n, _)| n == name);
    let value = found
        .next()
        .ok_or_else(|| usage(format!("missing --{name}")))?;
    if found.next().is_some() {
        return Err(usage(format!("--{name} given twice")));
    }
    Ok(&value.1)
}

fn optional<T: std::str::FromStr>(
    flags: &[(String, String)],
    name: &str,
) -> Result<Option<T>, Failure> {
    flags
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.parse().map_err(|_| usage(format!("bad --{name} {v:?}"))))
        .transpose()
}

fn only(flags: &[(String, String)], allowed: &[&str]) -> Result<(), Failure> {
    match flags.iter().find(|(n, _)| !allowed.contains(&n.as_str())) {
        Some((n, _)) => Err(usage(format!("unknown flag --{n}"))),
        None => Ok(()),
    }
}

fn validator_id_of(key: &PublicKeyBytes) -> ValidatorId {
    use sagittarius_types::ValidatorIdScheme;
    sagittarius_crypto::Blake3IdScheme.validator_id(key)
}

fn keygen(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    only(&f, &["out"])?;
    let dir = PathBuf::from(one(&f, "out")?);
    let public = keys::generate(&dir).map_err(run_err)?;
    let key = PublicKeyBytes::new(public.consensus);
    println!(
        "{}",
        serde_json::json!({
            "validator_id": hex(validator_id_of(&key).as_bytes()),
            "consensus_public_key": hex(&public.consensus),
            "noise_public_key": hex(&public.noise),
            "dir": dir.display().to_string(),
        })
    );
    Ok(())
}

fn genesis(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    only(
        &f,
        &[
            "out",
            "validator",
            "delta-ms",
            "base-ms",
            "cap-ms",
            "max-sync-blocks",
        ],
    )?;
    let out = PathBuf::from(one(&f, "out")?);
    let d = Timing::DEFAULT;
    let timing = Timing {
        delta_ms: optional(&f, "delta-ms")?.unwrap_or(d.delta_ms),
        base_ms: optional(&f, "base-ms")?.unwrap_or(d.base_ms),
        cap_ms: optional(&f, "cap-ms")?.unwrap_or(d.cap_ms),
    };
    let mut limits = ProtocolLimits::DEFAULT;
    if let Some(n) = optional(&f, "max-sync-blocks")? {
        limits.max_sync_blocks = n;
    }
    let mut builder = GenesisConfig::builder().timing(timing).limits(limits);
    let mut count = 0;
    for (_, v) in f.iter().filter(|(n, _)| n == "validator") {
        let (key, power) = v.split_once(':').unwrap_or((v, "1"));
        let key: [u8; 32] = unhex(key)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| usage(format!("bad validator key {key:?}")))?;
        let power: u64 = power
            .parse()
            .map_err(|_| usage(format!("bad power {power:?}")))?;
        builder = builder.validator(PublicKeyBytes::new(key), power);
        count += 1;
    }
    if count == 0 {
        return Err(usage("at least one --validator"));
    }
    let config = builder.build();
    let validated = config.validate().map_err(run_err)?;
    std::fs::write(&out, format!("{}\n", hex(&config.to_bytes()))).map_err(run_err)?;
    println!(
        "{}",
        serde_json::json!({
            "chain_id": hex(validated.chain_id().as_bytes()),
            "validators": count,
            "out": out.display().to_string(),
        })
    );
    Ok(())
}

fn tx(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    only(&f, &["genesis", "key", "nonce", "put", "delete"])?;
    let genesis = load_genesis(Path::new(one(&f, "genesis")?)).map_err(run_err)?;
    let signer = keys::consensus(Path::new(one(&f, "key")?)).map_err(run_err)?;
    let nonce: u64 = one(&f, "nonce")?
        .parse()
        .map_err(|_| usage("bad --nonce"))?;
    let mut ops = Vec::new();
    for (name, value) in &f {
        match name.as_str() {
            "put" => {
                let (k, v) = value
                    .split_once('=')
                    .ok_or_else(|| usage("--put takes KEY=VALUE"))?;
                ops.push(Op::Put {
                    key: k.as_bytes().to_vec(),
                    value: v.as_bytes().to_vec(),
                });
            }
            "delete" => ops.push(Op::Delete {
                key: value.as_bytes().to_vec(),
            }),
            _ => {}
        }
    }
    let body = Body::new(ops).to_canonical_bytes();
    let tx = Transaction::sign(&signer, genesis.context(), nonce, body);
    let id = tx.id(&sagittarius_crypto::Blake3Hasher, genesis.context());
    println!(
        "{}",
        serde_json::json!({
            "id": hex(id.as_bytes()),
            "tx": hex(&tx.to_canonical_bytes()),
            "sender": hex(signer.public_key().as_bytes()),
        })
    );
    Ok(())
}

fn init_logs(config: &NodeConfig) {
    let builder = tracing_subscriber::fmt()
        .with_max_level(config.log_level)
        .with_target(false);
    let _ = match config.log_format {
        LogFormat::Json => builder.json().try_init(),
        LogFormat::Text => builder.try_init(),
    };
}

async fn run_node(config: NodeConfig) -> Result<(), Failure> {
    let genesis = load_genesis(&config.genesis).map_err(run_err)?;
    let signer = keys::consensus(&config.consensus_key).map_err(run_err)?;
    let noise = keys::noise(&config.noise_key).map_err(run_err)?;
    let mut spec = NodeSpec::new(
        Arc::new(genesis),
        Arc::new(signer),
        noise,
        config.data_dir.clone(),
        config.listen,
    );
    spec.peers = config.peers.clone();
    spec.api = config.api;
    spec.mempool = config.mempool;
    let mut node = start(spec).await.map_err(run_err)?;
    let shutdown = async {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            match signal(SignalKind::terminate()) {
                Ok(mut term) => {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {}
                        _ = term.recv() => {}
                    }
                }
                Err(_) => {
                    let _ = tokio::signal::ctrl_c().await;
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
    };
    tokio::select! {
        () = shutdown => tracing::info!("shutting down"),
        () = node.closed() => tracing::error!("node stopped on its own"),
    }
    node.stop().await.map_err(run_err)?;
    tracing::info!("stopped");
    Ok(())
}

fn run(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    only(&f, &["config"])?;
    let config = NodeConfig::load(Path::new(one(&f, "config")?)).map_err(run_err)?;
    init_logs(&config);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(run_err)?;
    runtime.block_on(run_node(config))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("keygen") => keygen(&args[1..]),
        Some("genesis") => genesis(&args[1..]),
        Some("tx") => tx(&args[1..]),
        Some("run") => run(&args[1..]),
        Some("version") => {
            println!("sagittarius-node {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err(usage("")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Usage(m)) => {
            if !m.is_empty() {
                eprintln!("error: {m}");
            }
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Run(m)) => {
            eprintln!("error: {m}");
            ExitCode::from(1)
        }
    }
}
