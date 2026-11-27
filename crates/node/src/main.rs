//! `sagittarius-node`: the validator binary (D-90).
//!
//! ```text
//! sagittarius-node keygen --out DIR
//! sagittarius-node genesis --out FILE --validator PUBKEY[:POWER]... [--delta-ms N]
//!                  [--base-ms N] [--cap-ms N] [--max-sync-blocks N]
//!                  [--app key-value|exchange] [--fund SEED:COUNT]... [--fund-key PUBKEY]...
//!                  [--fund-amount N] [--faucet PUBKEY]
//!                  [--protocol-version 0|1|2|3|4|5] [--epoch-length N]
//!                  [--bond N] [--min-bond N] [--evidence-window-ms N] [--unbonding-ms N]
//!                  [--operator VALIDATOR_PUBKEY:ACCOUNT]...
//! sagittarius-node tx --genesis FILE --key FILE --nonce N (--put KEY=VALUE | --delete KEY)...
//!                  | (--place MARKET:bid|ask:PRICE:LOTS:gtc|ioc|post | --cancel MARKET:H:TX:ACTION
//!                     | --transfer ASSET:ACCOUNT:AMOUNT | --mint ASSET:ACCOUNT:AMOUNT
//!                     | --bond VALIDATOR_ID:AMOUNT | --unbond VALIDATOR_ID:AMOUNT)...
//! sagittarius-node register --genesis FILE --key FILE --operator ACCOUNT
//! sagittarius-node set-change propose --genesis FILE --api ADDR --validator PUBKEY[:POWER]... --out FILE
//! sagittarius-node set-change sign --genesis FILE --change FILE --key FILE [--out FILE]
//! sagittarius-node set-change submit --genesis FILE --change FILE --signature FILE...
//!                  --api ADDR[,ADDR...]
//! sagittarius-node run --config FILE [--fault double-vote=VIEW]   (--fault: the `faults` feature only, D-223)
//! sagittarius-node load --genesis FILE --api ADDR[,ADDR...] --rate TX_PER_S --duration SECS
//!                  [--accounts N] [--seed N] [--batch-ms N]
//! sagittarius-node version
//! ```
//!
//! `--validator`, `--fund`, `--fund-key`, `--operator`, `--signature` and the `tx` actions
//! may be repeated; any other flag given twice is bad usage (D-188).
//!
//! Exit status: 0 on success, 1 on a runtime error, 2 on bad usage.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use sagittarius_config::{Application, GenesisConfig};
use sagittarius_execution::{Body, Op};
use sagittarius_node::api::{hex, unhex};
use sagittarius_node::client::{load_signers, mix};
use sagittarius_node::config::{LogFormat, NodeConfig, load_genesis};
use sagittarius_node::{NodeSpec, keys, start};
use sagittarius_orderbook::{Action, AssetId, ExchangeGenesis, MarketId, OrderId, Side, Tif};
use sagittarius_types::{
    Encode, ProtocolLimits, PublicKeyBytes, Timing, Transaction, ValidatorId, account_id,
};

const USAGE: &str = "usage:
  sagittarius-node keygen --out DIR
  sagittarius-node genesis --out FILE --validator PUBKEY[:POWER]... [--delta-ms N] [--base-ms N] [--cap-ms N] [--max-sync-blocks N]
                   [--app key-value|exchange] [--fund SEED:COUNT]... [--fund-key PUBKEY]... [--fund-amount N] [--faucet PUBKEY]
                   [--protocol-version 0|1|2|3|4|5 (default 4 on the exchange, 2 on key-value; 3 to 5 need --app exchange)] [--epoch-length N (version 2 and later; a multiple of 1000; default 10000)]
                   [--bond N] [--min-bond N] [--evidence-window-ms N] [--unbonding-ms N] [--operator VALIDATOR_PUBKEY:ACCOUNT]... (version 5)
  sagittarius-node tx --genesis FILE --key FILE --nonce N (--put KEY=VALUE | --delete KEY)...
                   or, on an exchange: (--place MARKET:bid|ask:PRICE:LOTS:gtc|ioc|post | --cancel MARKET:HEIGHT:TX:ACTION
                   | --transfer ASSET:ACCOUNT:AMOUNT | --mint ASSET:ACCOUNT:AMOUNT
                   | --bond VALIDATOR_ID:AMOUNT | --unbond VALIDATOR_ID:AMOUNT)...
  sagittarius-node register --genesis FILE --key FILE --operator ACCOUNT
  sagittarius-node set-change propose --genesis FILE --api ADDR --validator PUBKEY[:POWER]... --out FILE
  sagittarius-node set-change sign --genesis FILE --change FILE --key FILE [--out FILE]
  sagittarius-node set-change submit --genesis FILE --change FILE --signature FILE... --api ADDR[,ADDR...]
  sagittarius-node run --config FILE   (a `faults` build also takes --fault double-vote=VIEW, D-223)
  sagittarius-node load --genesis FILE --api ADDR[,ADDR...] --rate TX_PER_S --duration SECS [--accounts N] [--seed N] [--batch-ms N]
  sagittarius-node version
--validator, --fund, --fund-key, --operator, --signature and the tx actions may be repeated; any other flag at most once";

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

/// A required single-value flag; [`only`] has already refused a repeat.
fn one<'a>(flags: &'a [(String, String)], name: &str) -> Result<&'a str, Failure> {
    flags
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
        .ok_or_else(|| usage(format!("missing --{name}")))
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

/// D-188: every flag is one of `allowed` or `repeatable`, and only the
/// `repeatable` ones may be given more than once; a repeated single-value
/// flag is bad usage, not an override.
fn only(flags: &[(String, String)], allowed: &[&str], repeatable: &[&str]) -> Result<(), Failure> {
    for (i, (n, _)) in flags.iter().enumerate() {
        if repeatable.contains(&n.as_str()) {
            continue;
        }
        if !allowed.contains(&n.as_str()) {
            return Err(usage(format!("unknown flag --{n}")));
        }
        if flags[..i].iter().any(|(earlier, _)| earlier == n) {
            return Err(usage(format!("--{n} given twice")));
        }
    }
    Ok(())
}

fn validator_id_of(key: &PublicKeyBytes) -> ValidatorId {
    use sagittarius_types::ValidatorIdScheme;
    sagittarius_crypto::Blake3IdScheme.validator_id(key)
}

fn keygen(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    only(&f, &["out"], &[])?;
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
            "delta-ms",
            "base-ms",
            "cap-ms",
            "max-sync-blocks",
            "app",
            "fund-amount",
            "faucet",
            "protocol-version",
            "epoch-length",
            "bond",
            "min-bond",
            "evidence-window-ms",
            "unbonding-ms",
        ],
        &["validator", "fund", "fund-key", "operator"],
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
    let validators = genesis_validators(&f)?;
    let keys: Vec<PublicKeyBytes> = validators.iter().map(|(k, _)| *k).collect();
    let count = validators.len();
    for (key, power) in validators {
        builder = builder.validator(key, power);
    }
    if count == 0 {
        return Err(usage("at least one --validator"));
    }
    let app = f
        .iter()
        .find(|(n, _)| n == "app")
        .map_or("key-value", |(_, v)| v.as_str());
    match app {
        "key-value" => {
            if f.iter()
                .any(|(n, _)| ["fund", "fund-key", "fund-amount", "faucet"].contains(&n.as_str()))
            {
                return Err(usage(
                    "--fund, --fund-key, --fund-amount and --faucet need --app exchange",
                ));
            }
        }
        "exchange" => {}
        other => return Err(usage(format!("unknown --app {other:?}"))),
    }
    let version: Option<u16> = optional(&f, "protocol-version")?;
    let v5 = stake_flags_allowed(&f, version)?;
    if app == "exchange" {
        let mut exchange = exchange_genesis(&f)?;
        if v5 {
            exchange = bonded(exchange, &f, &keys)?;
        }
        builder = builder.exchange(exchange);
    }
    // D-174, D-216: version 4 on the exchange, 2 on key-value, unless asked.
    if let Some(version) = version {
        builder = builder.protocol_version(version);
    }
    if let Some(length) = optional(&f, "epoch-length")? {
        builder = builder.epoch_length(length);
    }
    let config = builder.build();
    if config.protocol_version < 2 && f.iter().any(|(n, _)| n == "epoch-length") {
        return Err(usage("--epoch-length needs --protocol-version 2"));
    }
    let validated = config.validate().map_err(run_err)?;
    std::fs::write(&out, format!("{}\n", hex(&config.to_bytes()))).map_err(run_err)?;
    println!(
        "{}",
        serde_json::json!({
            "chain_id": hex(validated.chain_id().as_bytes()),
            "protocol_version": config.protocol_version,
            "epoch_length": config.epoch_length,
            "application": app,
            "validators": count,
            "out": out.display().to_string(),
        })
    );
    Ok(())
}

/// Whether the genesis is version 5; the stake flags need it (D-222).
fn stake_flags_allowed(f: &[(String, String)], version: Option<u16>) -> Result<bool, Failure> {
    const STAKE_FLAGS: [&str; 5] = [
        "bond",
        "min-bond",
        "evidence-window-ms",
        "unbonding-ms",
        "operator",
    ];
    let v5 = version.is_some_and(|v| v >= 5);
    if !v5 && f.iter().any(|(n, _)| STAKE_FLAGS.contains(&n.as_str())) {
        return Err(usage(
            "--bond, --min-bond, --evidence-window-ms, --unbonding-ms and --operator need --protocol-version 5",
        ));
    }
    Ok(v5)
}

/// Each `--validator PUBKEY[:POWER]`, power 1 unless given.
fn genesis_validators(f: &[(String, String)]) -> Result<Vec<(PublicKeyBytes, u64)>, Failure> {
    f.iter()
        .filter(|(n, _)| n == "validator")
        .map(|(_, v)| {
            let (key, power) = v.split_once(':').unwrap_or((v, "1"));
            let key: [u8; 32] = unhex(key)
                .and_then(|b| b.try_into().ok())
                .ok_or_else(|| usage(format!("bad validator key {key:?}")))?;
            let power: u64 = power
                .parse()
                .map_err(|_| usage(format!("bad power {power:?}")))?;
            Ok((PublicKeyBytes::new(key), power))
        })
        .collect()
}

/// Funds each D-108 load account of `--fund SEED:COUNT` and each
/// `--fund-key` with `--fund-amount` of both devnet assets (D-125).
fn exchange_genesis(f: &[(String, String)]) -> Result<ExchangeGenesis, Failure> {
    let amount: u64 = optional(f, "fund-amount")?.unwrap_or(DEFAULT_FUNDS);
    let mut funded = Vec::new();
    for (name, value) in f {
        match name.as_str() {
            "fund" => {
                let (seed, count) = value
                    .split_once(':')
                    .ok_or_else(|| usage("--fund takes SEED:COUNT"))?;
                let seed: u64 = seed.parse().map_err(|_| usage("bad --fund seed"))?;
                let count: usize = count.parse().map_err(|_| usage("bad --fund count"))?;
                funded.extend(
                    load_signers(seed, count)
                        .0
                        .iter()
                        .map(|s| account_id(&sagittarius_crypto::Blake3Hasher, &s.public_key())),
                );
            }
            "fund-key" => funded.push(account_id(
                &sagittarius_crypto::Blake3Hasher,
                &public_key(value)?,
            )),
            _ => {}
        }
    }
    let faucet = f
        .iter()
        .find(|(n, _)| n == "faucet")
        .map(|(_, v)| public_key(v))
        .transpose()?;
    Ok(ExchangeGenesis::devnet(funded, amount, faucet))
}

/// The devnet's bond asset (D-217): `STAKE`, no decimals, no market.
const STAKE: AssetId = AssetId(2);
/// A day in milliseconds. Version 5's defaults (D-218): a 14-day evidence
/// window, 15-day unbonding, and each genesis validator bonded 10,000
/// against a minimum of 1,000.
const DAY_MS: u64 = 86_400_000;

/// D-222: version 5's bond section. Every funded account also holds
/// `--fund-amount` of `STAKE`; each genesis validator is bonded `--bond`,
/// with its operator named by `--operator KEY:ACCOUNT`, or else the account
/// of its own consensus key.
fn bonded(
    mut exchange: ExchangeGenesis,
    f: &[(String, String)],
    keys: &[PublicKeyBytes],
) -> Result<ExchangeGenesis, Failure> {
    use sagittarius_orderbook::{BondGenesis, Bonding, GenesisBalance, GenesisStake};
    let bond: u64 = optional(f, "bond")?.unwrap_or(10_000);
    let min_bond: u64 = optional(f, "min-bond")?.unwrap_or(1_000);
    let window: u64 = optional(f, "evidence-window-ms")?.unwrap_or(14 * DAY_MS);
    let unbonding: u64 = optional(f, "unbonding-ms")?.unwrap_or(15 * DAY_MS);
    let mut operators = std::collections::BTreeMap::new();
    for (_, v) in f.iter().filter(|(n, _)| n == "operator") {
        let (key, operator) = v
            .split_once(':')
            .ok_or_else(|| usage("--operator takes VALIDATOR_PUBKEY:ACCOUNT"))?;
        let key = public_key(key)?;
        if !keys.contains(&key) {
            return Err(usage(format!(
                "--operator names a key that is not a --validator: {}",
                hex(key.as_bytes())
            )));
        }
        operators.insert(key, account(operator)?);
    }
    exchange.assets.push(sagittarius_orderbook::Asset {
        id: STAKE,
        symbol: b"STAKE".to_vec(),
        decimals: 0,
    });
    let funded: Vec<_> = exchange
        .balances
        .iter()
        .filter(|b| b.asset == sagittarius_orderbook::DEVNET_BTC)
        .map(|b| GenesisBalance {
            account: b.account,
            asset: STAKE,
            amount: b.amount,
        })
        .collect();
    exchange.balances.extend(funded);
    exchange.balances.sort_by_key(|b| (b.account, b.asset));
    let mut validators: Vec<GenesisStake> = keys
        .iter()
        .map(|key| GenesisStake {
            validator: validator_id_of(key),
            operator: operators
                .get(key)
                .copied()
                .unwrap_or_else(|| account_id(&sagittarius_crypto::Blake3Hasher, key)),
            bond,
        })
        .collect();
    validators.sort_by_key(|s| s.validator);
    exchange.bonding = Some(BondGenesis {
        bonding: Bonding {
            asset: STAKE,
            min_bond,
            evidence_window_ms: window,
            unbonding_ms: unbonding,
        },
        validators,
    });
    Ok(exchange)
}

/// What each funded devnet account holds of each asset, in base units.
const DEFAULT_FUNDS: u64 = 1_000_000_000_000_000;

fn public_key(text: &str) -> Result<PublicKeyBytes, Failure> {
    unhex(text)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .map(PublicKeyBytes::new)
        .ok_or_else(|| usage(format!("bad public key {text:?}")))
}

fn account(text: &str) -> Result<sagittarius_types::AccountId, Failure> {
    unhex(text)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .map(|b| sagittarius_types::AccountId::new(sagittarius_types::Digest::new(b)))
        .ok_or_else(|| usage(format!("bad account {text:?}")))
}

fn validator_param(text: &str) -> Result<ValidatorId, Failure> {
    unhex(text)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .map(|b| ValidatorId::new(sagittarius_types::Digest::new(b)))
        .ok_or_else(|| usage(format!("bad validator ID {text:?}")))
}

/// D-220, D-222: a registration entry signed by a validator's consensus
/// key, naming its operator account once; printed for `POST /entry`.
fn register(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    only(&f, &["genesis", "key", "operator"], &[])?;
    let genesis = load_genesis(Path::new(one(&f, "genesis")?)).map_err(run_err)?;
    if !genesis.context().is_v5() {
        return Err(usage("registrations need a protocol version 5 genesis"));
    }
    let signer = keys::consensus(Path::new(one(&f, "key")?)).map_err(run_err)?;
    let operator = account(one(&f, "operator")?)?;
    let r = sagittarius_types::Registration::sign(&signer, *genesis.context(), operator);
    println!(
        "{}",
        serde_json::json!({
            "id": hex(r.id(&sagittarius_crypto::Blake3Hasher, *genesis.context()).as_bytes()),
            "entry": hex(&r.entry()),
            "validator": hex(validator_id_of(&r.key).as_bytes()),
            "operator": hex(operator.as_bytes()),
        })
    );
    Ok(())
}

fn number<T: std::str::FromStr>(text: &str, what: &str) -> Result<T, Failure> {
    text.parse()
        .map_err(|_| usage(format!("bad {what} {text:?}")))
}

/// One exchange action from a `tx` flag.
fn action(name: &str, value: &str) -> Result<Option<Action>, Failure> {
    let parts: Vec<&str> = value.split(':').collect();
    let action = match (name, parts.as_slice()) {
        ("place", [market, side, price, lots, tif]) => Action::Place {
            market: MarketId(number(market, "market")?),
            side: match *side {
                "bid" => Side::Bid,
                "ask" => Side::Ask,
                _ => return Err(usage(format!("bad side {side:?}"))),
            },
            price: number(price, "price")?,
            size: number(lots, "lots")?,
            tif: match *tif {
                "gtc" => Tif::Gtc,
                "ioc" => Tif::Ioc,
                "post" => Tif::PostOnly,
                _ => return Err(usage(format!("bad time in force {tif:?}"))),
            },
        },
        ("cancel", [market, height, tx_index, action_index]) => Action::Cancel {
            market: MarketId(number(market, "market")?),
            order: OrderId::new(
                number(height, "height")?,
                number(tx_index, "transaction index")?,
                number(action_index, "action index")?,
            ),
        },
        ("transfer", [asset, to, amount]) => Action::Transfer {
            asset: AssetId(number(asset, "asset")?),
            to: account(to)?,
            amount: number(amount, "amount")?,
        },
        ("mint", [asset, to, amount]) => Action::Mint {
            asset: AssetId(number(asset, "asset")?),
            to: account(to)?,
            amount: number(amount, "amount")?,
        },
        // D-220: version 5 bonds, by validator ID.
        ("bond", [validator, amount]) => Action::Bond {
            validator: validator_param(validator)?,
            amount: number(amount, "amount")?,
        },
        ("unbond", [validator, amount]) => Action::Unbond {
            validator: validator_param(validator)?,
            amount: number(amount, "amount")?,
        },
        ("place" | "cancel" | "transfer" | "mint" | "bond" | "unbond", _) => {
            return Err(usage(format!("bad --{name} {value:?}")));
        }
        _ => return Ok(None),
    };
    Ok(Some(action))
}

fn tx(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    only(
        &f,
        &["genesis", "key", "nonce"],
        &[
            "put", "delete", "place", "cancel", "transfer", "mint", "bond", "unbond",
        ],
    )?;
    let genesis = load_genesis(Path::new(one(&f, "genesis")?)).map_err(run_err)?;
    let signer = keys::consensus(Path::new(one(&f, "key")?)).map_err(run_err)?;
    let nonce: u64 = one(&f, "nonce")?
        .parse()
        .map_err(|_| usage("bad --nonce"))?;
    let exchange = matches!(genesis.application(), Application::Exchange(_));
    let mut actions = Vec::new();
    let mut ops = Vec::new();
    for (name, value) in &f {
        if let Some(a) = action(name, value)? {
            actions.push(a);
        }
    }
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
    let body = match (exchange, ops.is_empty(), actions.is_empty()) {
        (true, true, _) => sagittarius_orderbook::Body::new(actions).to_canonical_bytes(),
        (false, _, true) => Body::new(ops).to_canonical_bytes(),
        (true, false, _) => return Err(usage("--put and --delete are for the key-value app")),
        (false, _, false) => return Err(usage("order actions need an exchange genesis")),
    };
    let tx = Transaction::sign(&signer, genesis.context(), nonce, body);
    let id = tx.id(&sagittarius_crypto::Blake3Hasher, genesis.context());
    println!(
        "{}",
        serde_json::json!({
            "id": hex(id.as_bytes()),
            "tx": hex(&tx.to_canonical_bytes()),
            "sender": hex(signer.public_key().as_bytes()),
            "account": hex(account_id(&sagittarius_crypto::Blake3Hasher, &signer.public_key()).as_bytes()),
        })
    );
    Ok(())
}

/// D-95: open-loop load. Every `batch-ms`, sends the transactions due at
/// `rate` so far as one `POST /txs` batch, rotating across the endpoints.
/// Accounts are derived from `seed`; each starts at nonce 0, so a new seed
/// gives fresh accounts.
fn load(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    only(
        &f,
        &[
            "genesis", "api", "rate", "duration", "accounts", "seed", "batch-ms",
        ],
        &[],
    )?;
    let genesis = load_genesis(Path::new(one(&f, "genesis")?)).map_err(run_err)?;
    let apis: Vec<std::net::SocketAddr> = one(&f, "api")?
        .split(',')
        .map(|a| a.parse().map_err(|_| usage(format!("bad --api {a:?}"))))
        .collect::<Result<_, _>>()?;
    let rate: f64 = one(&f, "rate")?.parse().map_err(|_| usage("bad --rate"))?;
    let duration: f64 = one(&f, "duration")?
        .parse()
        .map_err(|_| usage("bad --duration"))?;
    // D-108: enough accounts that each stays well inside the nonce window.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let default_accounts = 256usize.max((rate / 8.0).ceil() as usize);
    let accounts: usize = optional(&f, "accounts")?.unwrap_or(default_accounts);
    let seed: u64 = optional(&f, "seed")?.unwrap_or(1);
    let batch_ms: u64 = optional(&f, "batch-ms")?.unwrap_or(50);
    if apis.is_empty() || accounts == 0 || rate <= 0.0 || duration <= 0.0 || batch_ms == 0 {
        return Err(usage(
            "--api, --accounts, --rate, --duration, --batch-ms must be positive",
        ));
    }
    let (signers, state) = load_signers(seed, accounts);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(run_err)?;
    let plan = LoadPlan {
        exchange: matches!(genesis.application(), Application::Exchange(_)),
        context: *genesis.context(),
        apis,
        rate,
        duration,
        batch_ms,
        signers,
        state,
    };
    let summary = runtime.block_on(drive_load(plan));
    println!("{summary}");
    Ok(())
}

/// What `load` sends, and how fast.
struct LoadPlan {
    /// Orders on the devnet exchange (D-125) instead of puts.
    exchange: bool,
    context: sagittarius_types::ProtocolContext,
    apis: Vec<std::net::SocketAddr>,
    rate: f64,
    duration: f64,
    batch_ms: u64,
    signers: Vec<sagittarius_crypto::Ed25519Signer>,
    state: u64,
}

/// How long refused transactions wait before they are sent again (D-108),
/// doubling up to [`RESEND_MAX`], and how long after the last offer the
/// generator keeps resending.
const RESEND_FIRST: std::time::Duration = std::time::Duration::from_millis(200);
const RESEND_MAX: std::time::Duration = std::time::Duration::from_secs(2);
const RESEND_FOR: std::time::Duration = std::time::Duration::from_secs(30);

/// A batch of hex transactions for one endpoint, and how often it was sent.
type Batch = (usize, Vec<serde_json::Value>, u32);
type BatchResult = (Batch, std::io::Result<(u16, serde_json::Value)>);

/// One task per endpoint posts its batches in order (D-108), so a node sees
/// each of its accounts' nonces in sequence.
fn endpoint_queues(
    apis: &[std::net::SocketAddr],
    done: &tokio::sync::mpsc::UnboundedSender<BatchResult>,
) -> Vec<tokio::sync::mpsc::UnboundedSender<Batch>> {
    apis.iter()
        .map(|&api| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Batch>();
            let done = done.clone();
            tokio::spawn(async move {
                while let Some(batch) = rx.recv().await {
                    let body = serde_json::json!({ "txs": batch.1 });
                    let result = sagittarius_node::client::request(
                        api,
                        "POST",
                        "/txs",
                        Some(&body),
                        std::time::Duration::from_secs(30),
                    )
                    .await;
                    let _ = done.send((batch, result));
                }
            });
            tx
        })
        .collect()
}

/// The devnet market's middle price: 65,000.00 USDC per BTC (D-125).
const LOAD_MID: u64 = 6_500_000;

/// One order (D-125): half rest 1 to 20 ticks from the middle, half are IOC
/// takers reaching 25 ticks past it; 1 to 5 lots either way.
fn load_order(r: u64) -> Vec<u8> {
    let side = if r & 1 == 0 { Side::Bid } else { Side::Ask };
    let taker = r & 2 != 0;
    let offset = if taker { 25 } else { 1 + (r >> 2) % 20 };
    let toward = if taker { side.opposite() } else { side };
    let price = match toward {
        Side::Bid => LOAD_MID - offset,
        Side::Ask => LOAD_MID + offset,
    };
    sagittarius_orderbook::Body::new(vec![Action::Place {
        market: sagittarius_orderbook::DEVNET_MARKET,
        side,
        price,
        size: 1 + (r >> 8) % 5,
        tif: if taker { Tif::Ioc } else { Tif::Gtc },
    }])
    .to_canonical_bytes()
}

#[derive(Default)]
struct LoadCounts {
    sent: u64,
    batches: usize,
    in_flight: usize,
    admitted: u64,
    known: u64,
    rejected: u64,
    failed: u64,
    resent: u64,
    errors: Vec<serde_json::Value>,
}

#[allow(clippy::too_many_lines)] // one loop: offer, collect, resend
async fn drive_load(plan: LoadPlan) -> serde_json::Value {
    let LoadPlan {
        exchange,
        context,
        apis,
        rate,
        duration,
        batch_ms,
        signers,
        mut state,
    } = plan;
    let accounts = signers.len();
    let mut nonces = vec![0u64; accounts];
    let (done_tx, mut done) = tokio::sync::mpsc::unbounded_channel::<BatchResult>();
    let queues = endpoint_queues(&apis, &done_tx);
    let start = tokio::time::Instant::now();
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(batch_ms));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut c = LoadCounts::default();
    // Refused transactions waiting to be sent again, in due order.
    let mut retries: std::collections::VecDeque<(tokio::time::Instant, Batch)> =
        std::collections::VecDeque::new();
    let mut offered_until = None;
    let post = |batch: Batch, c: &mut LoadCounts| {
        let endpoint = batch.0;
        c.batches += 1;
        c.in_flight += 1;
        if queues[endpoint].send(batch).is_err() {
            c.in_flight -= 1;
            c.failed += 1;
        }
    };
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let now = tokio::time::Instant::now();
                if offered_until.is_none() {
                    let elapsed = start.elapsed().as_secs_f64().min(duration);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let due = (rate * elapsed) as u64;
                    let mut per_endpoint: Vec<Vec<serde_json::Value>> = vec![Vec::new(); apis.len()];
                    while c.sent < due {
                        let i = usize::try_from(c.sent % accounts as u64).unwrap_or(0);
                        let body = if exchange {
                            load_order(mix(&mut state))
                        } else {
                            let value = mix(&mut state).to_le_bytes().repeat(4);
                            Body::new(vec![Op::Put {
                                key: format!("k{}", nonces[i]).into_bytes(),
                                value,
                            }])
                            .to_canonical_bytes()
                        };
                        let tx = Transaction::sign(&signers[i], &context, nonces[i], body);
                        nonces[i] += 1;
                        per_endpoint[i % apis.len()]
                            .push(serde_json::Value::String(hex(&tx.to_canonical_bytes())));
                        c.sent += 1;
                    }
                    for (endpoint, txs) in per_endpoint.into_iter().enumerate() {
                        if !txs.is_empty() {
                            post((endpoint, txs, 0), &mut c);
                        }
                    }
                    if elapsed >= duration {
                        offered_until = Some(now);
                    }
                }
                while retries.front().is_some_and(|(at, _)| *at <= now) {
                    if let Some((_, batch)) = retries.pop_front() {
                        c.resent += batch.1.len() as u64;
                        post(batch, &mut c);
                    }
                }
            }
            Some(((endpoint, txs, attempt), result)) = done.recv() => {
                c.in_flight -= 1;
                match result {
                    Ok((200, body)) => {
                        c.admitted += body["admitted"].as_u64().unwrap_or(0);
                        c.known += body["known"].as_u64().unwrap_or(0);
                        let again: Vec<serde_json::Value> = body["retry"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|i| i.as_u64().and_then(|i| usize::try_from(i).ok()))
                            .filter_map(|i| txs.get(i).cloned())
                            .collect();
                        let resend_open = offered_until.is_none_or(|t| t.elapsed() < RESEND_FOR);
                        let refused = body["rejected"].as_u64().unwrap_or(0);
                        let permanent = if resend_open {
                            refused.saturating_sub(again.len() as u64)
                        } else {
                            refused
                        };
                        c.rejected += permanent;
                        if permanent > 0 && c.errors.len() < 5 {
                            c.errors.extend(body["errors"].as_array().cloned().unwrap_or_default());
                        }
                        if resend_open && !again.is_empty() {
                            let wait = RESEND_FIRST
                                .saturating_mul(1 << attempt.min(4))
                                .min(RESEND_MAX);
                            let at = tokio::time::Instant::now() + wait;
                            let pos = retries.partition_point(|(t, _)| *t <= at);
                            retries.insert(pos, (at, (endpoint, again, attempt + 1)));
                        }
                    }
                    other => {
                        c.failed += 1;
                        if c.errors.len() < 5 {
                            c.errors.push(serde_json::Value::String(format!("{other:?}")));
                        }
                    }
                }
            }
        }
        if offered_until.is_some() && c.in_flight == 0 && retries.is_empty() {
            break;
        }
    }
    let seconds = offered_until.map_or_else(
        || start.elapsed().as_secs_f64(),
        |t| t.duration_since(start).as_secs_f64(),
    );
    #[allow(clippy::cast_precision_loss)]
    let achieved = c.sent as f64 / seconds;
    serde_json::json!({
        "sent": c.sent,
        "admitted": c.admitted,
        "known": c.known,
        "rejected": c.rejected,
        "resent": c.resent,
        "failed_batches": c.failed,
        "batches": c.batches,
        "seconds": seconds,
        "offered_rate": rate,
        "achieved_rate": achieved,
        "errors": c.errors,
    })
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

/// D-173: `propose`, `sign` and `submit` a set change.
fn set_change(args: &[String]) -> Result<(), Failure> {
    use sagittarius_node::set_change::{Proposal, current, propose};
    let (Some(step), rest) = (args.first(), args.get(1..).unwrap_or_default()) else {
        return Err(usage("set-change needs propose, sign or submit"));
    };
    let f = flags(rest)?;
    let genesis =
        |f: &[(String, String)]| load_genesis(Path::new(one(f, "genesis")?)).map_err(run_err);
    let read_json = |path: &str| -> Result<serde_json::Value, Failure> {
        let text = std::fs::read_to_string(path).map_err(|e| run_err(format!("{path}: {e}")))?;
        serde_json::from_str(&text).map_err(|e| run_err(format!("{path}: {e}")))
    };
    let write = |path: Option<&str>, value: &serde_json::Value| -> Result<(), Failure> {
        let text = serde_json::to_string_pretty(value).map_err(run_err)?;
        if let Some(path) = path {
            std::fs::write(path, text + "\n").map_err(run_err)
        } else {
            println!("{text}");
            Ok(())
        }
    };
    let runtime = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(run_err)
    };
    match step.as_str() {
        "propose" => {
            only(&f, &["genesis", "api", "out"], &["validator"])?;
            let genesis = genesis(&f)?;
            let api: std::net::SocketAddr =
                one(&f, "api")?.parse().map_err(|_| usage("bad --api"))?;
            let next = f
                .iter()
                .filter(|(n, _)| n == "validator")
                .map(|(_, v)| {
                    let (key, power) = v.split_once(':').unwrap_or((v, "1"));
                    Ok((public_key(key)?, number::<u64>(power, "power")?))
                })
                .collect::<Result<Vec<_>, Failure>>()?;
            if next.is_empty() {
                return Err(usage("at least one --validator"));
            }
            let (epoch, keys) = runtime()?.block_on(current(api)).map_err(run_err)?;
            let proposal = propose(epoch, keys, &next);
            write(Some(one(&f, "out")?), &proposal.to_json(&genesis))?;
            write(None, &proposal.to_json(&genesis))
        }
        "sign" => {
            only(&f, &["genesis", "change", "key", "out"], &[])?;
            let genesis = genesis(&f)?;
            let proposal =
                Proposal::from_json(&read_json(one(&f, "change")?)?, &genesis).map_err(run_err)?;
            let signer = keys::consensus(Path::new(one(&f, "key")?)).map_err(run_err)?;
            let signature = proposal.sign(&genesis, &signer).map_err(run_err)?;
            let out = f.iter().find(|(n, _)| n == "out").map(|(_, v)| v.as_str());
            write(out, &signature)
        }
        "submit" => {
            only(&f, &["genesis", "change", "api"], &["signature"])?;
            let genesis = genesis(&f)?;
            let proposal =
                Proposal::from_json(&read_json(one(&f, "change")?)?, &genesis).map_err(run_err)?;
            let signatures = f
                .iter()
                .filter(|(n, _)| n == "signature")
                .map(|(_, path)| read_json(path))
                .collect::<Result<Vec<_>, _>>()?;
            let entry = proposal.assemble(&genesis, &signatures).map_err(run_err)?;
            let apis: Vec<std::net::SocketAddr> = one(&f, "api")?
                .split(',')
                .map(|a| a.parse().map_err(|_| usage(format!("bad --api {a:?}"))))
                .collect::<Result<_, _>>()?;
            let (results, accepted) = runtime()?.block_on(post_set_change(&apis, &entry));
            write(
                None,
                &serde_json::json!({ "entry": hex(&entry), "results": results }),
            )?;
            if accepted {
                Ok(())
            } else {
                Err(run_err("no node accepted the set change"))
            }
        }
        other => Err(usage(format!("unknown set-change step {other:?}"))),
    }
}

/// D-173: posts a set-change entry to each node; the answers, and whether
/// any node accepted it.
async fn post_set_change(
    apis: &[std::net::SocketAddr],
    entry: &[u8],
) -> (Vec<serde_json::Value>, bool) {
    let body = serde_json::json!({ "entry": hex(entry) });
    let mut results = Vec::new();
    let mut accepted = false;
    for &api in apis {
        let answer = sagittarius_node::client::request(
            api,
            "POST",
            "/set-change",
            Some(&body),
            std::time::Duration::from_secs(10),
        )
        .await;
        results.push(match answer {
            Ok((code, value)) => {
                accepted |= code == 200;
                serde_json::json!({ "api": api.to_string(), "code": code, "answer": value })
            }
            Err(e) => serde_json::json!({ "api": api.to_string(), "error": e.to_string() }),
        });
    }
    (results, accepted)
}

fn run(args: &[String]) -> Result<(), Failure> {
    let f = flags(args)?;
    #[cfg(not(feature = "faults"))]
    only(&f, &["config"], &[])?;
    #[cfg(feature = "faults")]
    only(&f, &["config", "fault"], &[])?;
    // D-223: a fault-injection build only.
    #[cfg(feature = "faults")]
    let fault = optional::<sagittarius_node::faults::Fault>(&f, "fault")?;
    let config = NodeConfig::load(Path::new(one(&f, "config")?)).map_err(run_err)?;
    init_logs(&config);
    #[cfg(feature = "faults")]
    if let Some(fault) = fault {
        sagittarius_node::faults::arm(fault);
        tracing::warn!(
            ?fault,
            "FAULT INJECTION armed: this node will break the rules on purpose"
        );
    }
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
        Some("register") => register(&args[1..]),
        Some("load") => load(&args[1..]),
        Some("set-change") => set_change(&args[1..]),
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
