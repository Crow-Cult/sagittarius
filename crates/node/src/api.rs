//! The devnet submission endpoint (D-88): HTTP/1.1 with JSON, on `axum`.
//!
//! | Route | Request | Response |
//! | --- | --- | --- |
//! | `POST /tx` | `{"tx": "<hex of the canonical transaction>"}` | `200 {"id", "status": "admitted" \| "known"}`, or `400 {"error", "id"?}` |
//! | `GET /tx/{id}` | | `200 {"id", "status": "pending" \| "in_flight" \| "committed", "height"?, "time"?, "receipt"?}`, or `404 {"status": "unknown"}`; `time` is the block's timestamp in milliseconds, `null` before protocol version 2 (D-138); an exchange receipt also lists its `actions` (D-124) |
//! | `GET /status` | | `200 {...}`: the node's [`Status`], with its `epoch`, whether it is a `follower`, `proposals_sent` (E6.5), and `next_leader`, the on-track proposer of the next view, or `null` (D-190) |
//! | `GET /block/{height}` | | `200 {"height", "id"}` of the finalized block, or `404` |
//! | `GET /markets` | | `200 {"assets", "markets"}` (D-132) |
//! | `GET /book/{market}?depth=N` | | `200 {"market", "bids", "asks"}`: `[price, lots]` levels, best first, at most 1,000 |
//! | `GET /order/{height}/{tx}/{action}` | | `200` the resting order, or `404 {"status": "not resting"}` |
//! | `GET /account/{id}` | | `200 {"account", "nonce", "open_orders", "balances"}` |
//! | `GET /account/{id}/orders?after=H.T.A&limit=N` | | `200 {"orders", "next"}`: resting orders, oldest first |
//! | `GET /account/{id}/trades?limit=N` | | `200 {"trades", ...}`: the account's newest fills (D-133) |
//! | `GET /trades/{market}?after=CURSOR&limit=N` | | `200 {"trades", "next", "truncated"}`: fills after the cursor, or the newest (D-134); each fill carries its block's `time` (milliseconds, `null` before version 2) |
//! | `GET /certificate/{height}?commitment=1\|2` | | `200 {"height", "block_id", "commitment", "state_root", "next_set_hash", "signers", "bytes"}`: the state certificate (D-127) under commitment 1 (the default) or, on protocol version 3, 2 (D-203), or `404`; `400` for another commitment; `next_set_hash` is set at version 2 boundary heights (D-159), else `null` |
//! | `GET /proof/account/{id}`, `GET /proof/order/{market}/{h.t.a}`, `GET /proof/validator/{id}?unbonding=T1,T2`, `GET /epochs?from=E` | | state proofs at the newest certified height and epoch links for light clients (D-205, D-222; see the `proofs` module) |
//! | `GET /validator/{id}` | | `200 {"validator", "operator", "bonded", "unbonding", "served_until", "member", "pending", "caught", "bond_asset", "min_bond", "time"}` (D-222); `404` before version 5 |
//! | `GET /metrics` | | Prometheus text exposition (D-92) |
//! | `POST /txs` | `{"txs": ["<hex>", ...]}` (at most 10,000) | `200 {"admitted", "known", "rejected", "errors"}` (D-95) |
//! | `GET /samples`, `POST /samples/drain` | | `200 {"unit": "us", "finality", "inclusion", "timeout_views"}`; drain also clears them (D-97) |
//! | `GET /validators` | | `200 {"epoch", "height", "validators", "pending"}`: the executed epoch, its set in set order (`id`, `public_key`, `power`) and the pending set or `null` (D-173); `404` before version 2 |
//! | `POST /set-change` | `{"entry": "<hex of 0x01 ‖ SetChange>"}` | `200 {"status": "accepted" \| "known" \| "pending", "next_epoch"}` (`pending`: a block carried this set, D-176), or `400 {"error"}` with the refusal (D-162, D-173) |
//!
//! `GET /tx/{id}` answers from a bounded index of recent commits; after a
//! restart from an executor checkpoint it holds only the blocks replayed or
//! executed since, like the trade history (D-133), so a transaction
//! committed at or below the checkpoint is `unknown` there (D-145). A
//! transaction ID does not cover the signature, so several entries can
//! share one: `/tx` reports the copy that took effect (applied, or a
//! malformed body that used the nonce), else the first correctly signed
//! copy; an entry with a bad signature is never reported (D-148).
//!
//! Every order-book read (`/markets` to `/trades`) also carries `height`,
//! `state_root` and `certified` (D-131), and answers 404 on a key-value
//! chain.
//!
//! Handlers never touch the node's state: they send a request to the
//! runtime's event loop and wait for its answer, so the mempool keeps one
//! owner. The endpoint binds where the node is configured, localhost by
//! default.

use std::fmt::Write as _;
use std::net::SocketAddr;

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use sagittarius_types::{BlockId, Digest, TxId};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};

use crate::runtime::Status;

/// What the runtime answers for a submission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submitted {
    Admitted {
        id: TxId,
        fresh: bool,
    },
    /// `retry`: refused for now (nonce window, sender or pool full), may
    /// be admitted if sent again later (D-108).
    Rejected {
        reason: String,
        retry: bool,
    },
}

/// What the runtime knows about a transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Pending {
        in_flight: bool,
    },
    /// `time`: the block's timestamp in milliseconds, from version 2.
    Committed {
        height: u64,
        time: Option<u64>,
        receipt: Vec<u8>,
    },
    Unknown,
}

pub(crate) enum ApiRequest {
    Submit {
        bytes: Vec<u8>,
        reply: oneshot::Sender<Submitted>,
    },
    /// D-214: a payload entry, kind byte first (a wallet action or an agent
    /// transaction).
    SubmitEntry {
        entry: Vec<u8>,
        reply: oneshot::Sender<Submitted>,
    },
    Lookup {
        id: TxId,
        reply: oneshot::Sender<Lookup>,
    },
    Block {
        height: u64,
        reply: oneshot::Sender<Option<BlockId>>,
    },
    SubmitMany {
        txs: Vec<Vec<u8>>,
        reply: oneshot::Sender<Vec<Submitted>>,
    },
    Samples {
        drain: bool,
        reply: oneshot::Sender<Value>,
    },
    /// D-131: an order-book read; the answer's status and body.
    Read {
        read: crate::reads::Read,
        reply: oneshot::Sender<(u16, Value)>,
    },
    /// D-205: a state proof or epoch links for a light client.
    Proof {
        query: crate::proofs::Query,
        reply: oneshot::Sender<(u16, Value)>,
    },
    /// D-173: a set-change entry; what the node did with it, and its next
    /// epoch, or why it was refused.
    SetChange {
        entry: Vec<u8>,
        reply: oneshot::Sender<Result<(crate::set_change::Admission, u64), String>>,
    },
    /// D-173: the executed epoch and its sets; `None` without epochs.
    Validators {
        reply: oneshot::Sender<Option<Value>>,
    },
    /// D-127: the stored state certificate at a height under a commitment
    /// (canonical bytes).
    Certificate {
        height: u64,
        commitment: u8,
        reply: oneshot::Sender<Option<Vec<u8>>>,
    },
}

#[derive(Clone)]
struct Api {
    requests: mpsc::Sender<ApiRequest>,
    status: watch::Receiver<Status>,
    /// D-107: signatures are checked here, off the runtime loop.
    pre: crate::preverify::Preverify,
}

/// A receipt as JSON: its kind and bytes, for the exchange (D-124) the
/// expected and received nonces or one result per action, and for a set
/// change its `outcome` (D-162).
pub fn receipt_json(exchange: bool, receipt: &[u8]) -> Value {
    use sagittarius_orderbook::ExchangeReceipt;
    if !exchange {
        let decoded = sagittarius_execution::Receipt::from_bytes(receipt);
        let kind = decoded.as_ref().map_or("undecodable", |r| r.kind());
        let mut out = json!({ "kind": kind, "bytes": hex(receipt) });
        if let Ok(sagittarius_execution::Receipt::SetChange(outcome)) = decoded {
            out["outcome"] = json!(outcome.name());
        }
        return out;
    }
    let Ok(decoded) = ExchangeReceipt::from_bytes(receipt) else {
        return json!({ "kind": "undecodable", "bytes": hex(receipt) });
    };
    let mut out = json!({ "kind": decoded.kind(), "bytes": hex(receipt) });
    match decoded {
        ExchangeReceipt::Applied(results) => {
            out["actions"] = results.iter().map(action_json).collect();
        }
        ExchangeReceipt::StaleNonce { expected, got }
        | ExchangeReceipt::GappedNonce { expected, got } => {
            out["expected"] = json!(expected);
            out["got"] = json!(got);
        }
        ExchangeReceipt::BadSignature | ExchangeReceipt::Malformed => {}
        // D-162: what became of a set change.
        ExchangeReceipt::SetChange(outcome) => out["outcome"] = json!(outcome.name()),
        // D-212: an agent transaction refused, or what a wallet action did.
        ExchangeReceipt::AgentRefused(refusal) => out["refusal"] = json!(refusal.name()),
        ExchangeReceipt::Wallet(outcome) => out["outcome"] = json!(outcome.name()),
        // D-220: what a registration did.
        ExchangeReceipt::Registration(outcome) => out["outcome"] = json!(outcome.name()),
        // D-220: what evidence did, and when it slashed, how much at what
        // rate (parts per billion).
        ExchangeReceipt::Evidence(outcome) => {
            out["outcome"] = json!(outcome.name());
            if let sagittarius_orderbook::EvidenceOutcome::Slashed { amount, rate_ppb } = outcome {
                out["slashed"] = json!(amount);
                out["rate_ppb"] = json!(rate_ppb);
            }
        }
    }
    out
}

fn order_json(id: sagittarius_orderbook::OrderId) -> Value {
    json!({ "height": id.height, "tx_index": id.tx_index, "action_index": id.action_index })
}

fn action_json(result: &sagittarius_orderbook::ActionResult) -> Value {
    use sagittarius_orderbook::{ActionResult, End, Reason};
    match result {
        ActionResult::Done => json!({ "result": "done" }),
        ActionResult::Rejected(reason) => json!({
            "result": "rejected",
            "reason": match reason {
                Reason::UnknownMarket => "unknown_market",
                Reason::UnknownAsset => "unknown_asset",
                Reason::TooSmall => "too_small",
                Reason::Overflow => "overflow",
                Reason::TooManyOrders => "too_many_orders",
                Reason::BookFull => "book_full",
                Reason::WouldTake => "would_take",
                Reason::InsufficientBalance => "insufficient_balance",
                Reason::UnknownOrder => "unknown_order",
                Reason::NotOwner => "not_owner",
                Reason::Unauthorized => "unauthorized",
                Reason::ZeroAmount => "zero_amount",
                Reason::NotOperator => "not_operator",
                Reason::InsufficientBond => "insufficient_bond",
                Reason::KeyRemoved => "key_removed",
            },
        }),
        ActionResult::Placed {
            order,
            filled,
            rested,
            fills,
            end,
        } => json!({
            "result": "placed",
            "order": order_json(*order),
            "filled": filled,
            "rested": rested,
            "end": match end {
                End::Done => "done",
                End::IocCancelled => "ioc_cancelled",
                End::MatchLimit => "match_limit",
            },
            "fills": fills.iter().map(|f| json!({
                "maker_order": order_json(f.maker_order),
                "maker": hex(f.maker.as_bytes()),
                "price": f.price,
                "size": f.size,
                "taker_fee": f.taker_fee,
                "maker_fee": f.maker_fee,
            })).collect::<Vec<_>>(),
        }),
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(2 * bytes.len()), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn error(code: StatusCode, message: &str) -> Response {
    (code, Json(json!({ "error": message }))).into_response()
}

async fn submit(State(api): State<Api>, Json(body): Json<Value>) -> Response {
    let Some(bytes) = body.get("tx").and_then(Value::as_str).and_then(unhex) else {
        return error(StatusCode::BAD_REQUEST, "expected {\"tx\": \"<hex>\"}");
    };
    let mut bytes = api.pre.warm_off_loop(vec![bytes]).await;
    let bytes = bytes.pop().unwrap_or_default();
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::Submit { bytes, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    match answer.await {
        Ok(Submitted::Admitted { id, fresh }) => Json(json!({
            "id": hex(id.as_bytes()),
            "status": if fresh { "admitted" } else { "known" },
        }))
        .into_response(),
        Ok(Submitted::Rejected { reason, .. }) => error(StatusCode::BAD_REQUEST, &reason),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

/// D-214: `{"entry": "<hex>"}`, a wallet action (`0x02 ‖ …`) or an agent
/// transaction (`0x03 ‖ …`); answered as `/tx` is.
async fn submit_entry(State(api): State<Api>, Json(body): Json<Value>) -> Response {
    let Some(entry) = body.get("entry").and_then(Value::as_str).and_then(unhex) else {
        return error(StatusCode::BAD_REQUEST, "expected {\"entry\": \"<hex>\"}");
    };
    // Checked off the loop (D-107): one that does not verify never reaches
    // the runtime.
    let (mut entry, bad) = api.pre.warm_entries_off_loop(vec![entry]).await;
    if bad > 0 {
        return error(
            StatusCode::BAD_REQUEST,
            "not a wallet action, agent transaction, evidence or registration of this chain, or its signature does not verify",
        );
    }
    let entry = entry.pop().unwrap_or_default();
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::SubmitEntry { entry, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    match answer.await {
        Ok(Submitted::Admitted { id, fresh }) => Json(json!({
            "id": hex(id.as_bytes()),
            "status": if fresh { "admitted" } else { "known" },
        }))
        .into_response(),
        Ok(Submitted::Rejected { reason, .. }) => error(StatusCode::BAD_REQUEST, &reason),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

async fn set_change(State(api): State<Api>, Json(body): Json<Value>) -> Response {
    let Some(entry) = body.get("entry").and_then(Value::as_str).and_then(unhex) else {
        return error(StatusCode::BAD_REQUEST, "expected {\"entry\": \"<hex>\"}");
    };
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::SetChange { entry, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    match answer.await {
        Ok(Ok((admission, next_epoch))) => Json(json!({
            "status": admission.name(),
            "next_epoch": next_epoch,
        }))
        .into_response(),
        Ok(Err(reason)) => error(StatusCode::BAD_REQUEST, &reason),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

async fn validators(State(api): State<Api>) -> Response {
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::Validators { reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    match answer.await {
        Ok(Some(value)) => Json(value).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "this chain has no epochs"),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

async fn lookup(State(api): State<Api>, Path(id): Path<String>) -> Response {
    let Some(raw) = unhex(&id).and_then(|b| <[u8; 32]>::try_from(b).ok()) else {
        return error(
            StatusCode::BAD_REQUEST,
            "expected a 32-byte hex transaction ID",
        );
    };
    let id = TxId::new(Digest::new(raw));
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::Lookup { id, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    let id = hex(id.as_bytes());
    match answer.await {
        Ok(Lookup::Pending { in_flight }) => Json(json!({
            "id": id,
            "status": if in_flight { "in_flight" } else { "pending" },
        }))
        .into_response(),
        Ok(Lookup::Committed {
            height,
            time,
            receipt,
        }) => Json(json!({
            "id": id,
            "status": "committed",
            "height": height,
            "time": time,
            "receipt": receipt_json(api.pre.exchange(), &receipt),
        }))
        .into_response(),
        Ok(Lookup::Unknown) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "id": id, "status": "unknown" })),
        )
            .into_response(),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

async fn status(State(api): State<Api>) -> Response {
    let s = api.status.borrow().clone();
    Json(json!({
        "started": s.started,
        "view": s.view.get(),
        "next_leader": s.next_leader.map(|id| hex(id.as_bytes())),
        "committed": s.committed.get(),
        "committed_id": s.committed_id.map(|id| hex(id.as_bytes())),
        "applied": s.applied.get(),
        "state_root": s.state_root.map(|r| hex(r.as_bytes())),
        "tree_root": s.tree_root.map(|r| hex(r.as_bytes())),
        "last_voted": s.last_voted.get(),
        "locked_view": s.locked_view.get(),
        "replayed": s.replayed,
        "checkpoint": s.checkpoint,
        "peers_connected": s.peers_connected,
        "halted": s.halted,
        "journal_failed": s.journal_failed,
        "mempool": { "txs": s.mempool_txs, "bytes": s.mempool_bytes },
        "txs_committed": s.txs_committed,
        "certified": s.certified,
        "state_certs": s.state_certs,
        "tree_certified": s.tree_certified,
        "tree_certs": s.tree_certs,
        "synced_from": s.synced_from,
        "epoch": s.epoch,
        "follower": s.follower,
        "proposals_sent": s.proposals_sent,
        // D-221, D-222: accountability, as the runtime counts it.
        "evidence": {
            "detected": s.evidence_detected,
            "admitted": s.evidence_admitted,
            "held": s.evidence_held,
            "refused": s.evidence_refused,
        },
        "registrations": {
            "admitted": s.registrations_admitted,
            "held": s.registrations_held,
            "refused": s.registrations_refused,
        },
        "claims_refused": s.claims_refused,
    }))
    .into_response()
}

async fn block(State(api): State<Api>, Path(height): Path<u64>) -> Response {
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::Block { height, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    match answer.await {
        Ok(Some(id)) => Json(json!({ "height": height, "id": hex(id.as_bytes()) })).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "height": height, "status": "not finalized" })),
        )
            .into_response(),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

/// D-127: the state certificate at a certified height: its claim, its
/// signers by canonical index, and its canonical bytes; under commitment 1,
/// or 2 when asked (D-203).
async fn certificate(
    State(api): State<Api>,
    Path(height): Path<u64>,
    RawQuery(query): RawQuery,
) -> Response {
    let commitment = match param(query.as_deref(), "commitment") {
        None | Some("1") => sagittarius_types::COMMITMENT_LTHASH,
        Some("2") => sagittarius_types::COMMITMENT_TREE,
        Some(_) => return error(StatusCode::BAD_REQUEST, "commitment is 1 or 2"),
    };
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::Certificate {
            height,
            commitment,
            reply,
        })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    let wire = *api.pre.wire();
    let decoded = |bytes: &[u8]| {
        sagittarius_types::decode_exact_with::<sagittarius_types::StateCertificate>(bytes, &wire)
            .ok()
    };
    match answer.await {
        Ok(Some(bytes)) => match decoded(&bytes) {
            Some(cert) => Json(json!({
                "height": cert.claim.height.get(),
                "block_id": hex(cert.claim.block_id.as_bytes()),
                "commitment": cert.claim.commitment,
                "state_root": hex(cert.claim.state_root.as_bytes()),
                "next_set_hash": cert.claim.next_set_hash.map(|h| hex(h.as_bytes())),
                "signers": cert.signers.iter().collect::<Vec<_>>(),
                "bytes": hex(&bytes),
            }))
            .into_response(),
            None => error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "stored certificate undecodable",
            ),
        },
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "height": height, "status": "not certified here" })),
        )
            .into_response(),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

/// The value of `key` in a raw query string.
fn param<'q>(query: Option<&'q str>, key: &str) -> Option<&'q str> {
    query?
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

/// A bounded count from `key`, `default` when absent.
fn count(
    query: Option<&str>,
    key: &str,
    default: usize,
    max: usize,
) -> Result<usize, Box<Response>> {
    match param(query, key) {
        None => Ok(default),
        Some(v) => v
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .map(|n| n.min(max))
            .ok_or_else(|| Box::new(error(StatusCode::BAD_REQUEST, &format!("bad {key}")))),
    }
}

fn account_param(text: &str) -> Result<sagittarius_types::AccountId, Box<Response>> {
    unhex(text)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .map(|b| sagittarius_types::AccountId::new(Digest::new(b)))
        .ok_or_else(|| {
            Box::new(error(
                StatusCode::BAD_REQUEST,
                "expected a 32-byte hex account ID",
            ))
        })
}

async fn proof(api: &Api, query: crate::proofs::Query) -> Response {
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::Proof { query, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    match answer.await {
        Ok((code, body)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(body),
        )
            .into_response(),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

async fn proof_account(State(api): State<Api>, Path(id): Path<String>) -> Response {
    match account_param(&id) {
        Ok(account) => proof(&api, crate::proofs::Query::Account(account)).await,
        Err(e) => *e,
    }
}

/// D-214: an agent's record for an account, proven, or proven absent.
async fn proof_agent(
    State(api): State<Api>,
    Path((account, agent)): Path<(String, String)>,
) -> Response {
    let account = match account_param(&account) {
        Ok(a) => a,
        Err(e) => return *e,
    };
    let Some(agent) = unhex(&agent).and_then(|b| <[u8; 32]>::try_from(b).ok()) else {
        return error(StatusCode::BAD_REQUEST, "expected a 32-byte hex agent key");
    };
    let agent = sagittarius_types::PublicKeyBytes::new(agent);
    proof(&api, crate::proofs::Query::Agent { account, agent }).await
}

fn validator_param(text: &str) -> Result<sagittarius_types::ValidatorId, Box<Response>> {
    unhex(text)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .map(|b| sagittarius_types::ValidatorId::new(Digest::new(b)))
        .ok_or_else(|| {
            Box::new(error(
                StatusCode::BAD_REQUEST,
                "expected a 32-byte hex validator ID",
            ))
        })
}

/// D-222: a validator's stake, from the executed state.
async fn validator(State(api): State<Api>, Path(id): Path<String>) -> Response {
    match validator_param(&id) {
        Ok(v) => read(&api, crate::reads::Read::Validator(v)).await,
        Err(e) => *e,
    }
}

/// D-222: a validator's stake elements, proven or proven absent, with the
/// unbonding funds asked at each time in `?unbonding=T1,T2`.
async fn proof_validator(
    State(api): State<Api>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    let validator = match validator_param(&id) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let unbonding: Result<Vec<u64>, _> = param(query.as_deref(), "unbonding")
        .filter(|t| !t.is_empty())
        .map_or(Ok(Vec::new()), |text| {
            text.split(',').map(str::parse::<u64>).collect()
        });
    match unbonding {
        Ok(times) if times.len() <= crate::proofs::MAX_UNBONDING_PROOFS => {
            proof(
                &api,
                crate::proofs::Query::Validator {
                    validator,
                    unbonding: times,
                },
            )
            .await
        }
        Ok(_) => error(StatusCode::BAD_REQUEST, "at most 16 unbonding times"),
        Err(_) => error(
            StatusCode::BAD_REQUEST,
            "unbonding is a comma-separated list of times",
        ),
    }
}

async fn proof_order(
    State(api): State<Api>,
    Path((market, order)): Path<(u32, String)>,
) -> Response {
    let Some(id) = crate::reads::parse_order_id(&order) else {
        return error(StatusCode::BAD_REQUEST, "expected an order ID as h.t.a");
    };
    let market = sagittarius_orderbook::MarketId(market);
    proof(&api, crate::proofs::Query::Order { market, id }).await
}

async fn epochs(State(api): State<Api>, RawQuery(query): RawQuery) -> Response {
    let from = match param(query.as_deref(), "from") {
        None => 0,
        Some(text) => match text.parse::<u64>() {
            Ok(n) => n,
            Err(_) => return error(StatusCode::BAD_REQUEST, "from is an epoch number"),
        },
    };
    let from = sagittarius_types::EpochNumber::new(from);
    proof(&api, crate::proofs::Query::Epochs { from }).await
}

async fn read(api: &Api, read: crate::reads::Read) -> Response {
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::Read { read, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    match answer.await {
        Ok((code, body)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(body),
        )
            .into_response(),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

async fn markets(State(api): State<Api>) -> Response {
    read(&api, crate::reads::Read::Markets).await
}

async fn book(
    State(api): State<Api>,
    Path(market): Path<u32>,
    RawQuery(query): RawQuery,
) -> Response {
    use crate::reads::{DEFAULT_DEPTH, MAX_DEPTH};
    match count(query.as_deref(), "depth", DEFAULT_DEPTH, MAX_DEPTH) {
        Ok(depth) => {
            let market = sagittarius_orderbook::MarketId(market);
            read(&api, crate::reads::Read::Book { market, depth }).await
        }
        Err(e) => *e,
    }
}

async fn order(State(api): State<Api>, Path((h, t, a)): Path<(u64, u32, u16)>) -> Response {
    let id = sagittarius_orderbook::OrderId::new(h, t, a);
    read(&api, crate::reads::Read::Order(id)).await
}

async fn account(State(api): State<Api>, Path(id): Path<String>) -> Response {
    match account_param(&id) {
        Ok(account) => read(&api, crate::reads::Read::Account(account)).await,
        Err(e) => *e,
    }
}

async fn account_orders(
    State(api): State<Api>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    use crate::reads::{DEFAULT_PAGE, MAX_PAGE, parse_order_id};
    let account = match account_param(&id) {
        Ok(a) => a,
        Err(e) => return *e,
    };
    let limit = match count(query.as_deref(), "limit", DEFAULT_PAGE, MAX_PAGE) {
        Ok(n) => n,
        Err(e) => return *e,
    };
    let after = match param(query.as_deref(), "after") {
        None => None,
        Some(text) => match parse_order_id(text) {
            Some(id) => Some(id),
            None => return error(StatusCode::BAD_REQUEST, "bad after: expected H.T.A"),
        },
    };
    read(
        &api,
        crate::reads::Read::AccountOrders {
            account,
            after,
            limit,
        },
    )
    .await
}

async fn account_trades(
    State(api): State<Api>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    use crate::reads::{DEFAULT_PAGE, MAX_PAGE};
    let account = match account_param(&id) {
        Ok(a) => a,
        Err(e) => return *e,
    };
    match count(query.as_deref(), "limit", DEFAULT_PAGE, MAX_PAGE) {
        Ok(limit) => read(&api, crate::reads::Read::AccountTrades { account, limit }).await,
        Err(e) => *e,
    }
}

async fn trades(
    State(api): State<Api>,
    Path(market): Path<u32>,
    RawQuery(query): RawQuery,
) -> Response {
    use crate::reads::{DEFAULT_PAGE, MAX_PAGE};
    let limit = match count(query.as_deref(), "limit", DEFAULT_PAGE, MAX_PAGE) {
        Ok(n) => n,
        Err(e) => return *e,
    };
    let after = match param(query.as_deref(), "after") {
        None => None,
        Some(text) => match text.parse::<sagittarius_orderbook::Cursor>() {
            Ok(c) => Some(c),
            Err(()) => return error(StatusCode::BAD_REQUEST, "bad after: expected H.T.A.F"),
        },
    };
    let market = sagittarius_orderbook::MarketId(market);
    read(
        &api,
        crate::reads::Read::Trades {
            market,
            after,
            limit,
        },
    )
    .await
}

/// Most transactions accepted by one `POST /txs`.
const MAX_BATCH: usize = 10_000;

async fn submit_many(State(api): State<Api>, Json(body): Json<Value>) -> Response {
    let Some(list) = body.get("txs").and_then(Value::as_array) else {
        return error(
            StatusCode::BAD_REQUEST,
            "expected {\"txs\": [\"<hex>\", ...]}",
        );
    };
    if list.len() > MAX_BATCH {
        return error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "at most 10000 transactions per batch",
        );
    }
    let Some(txs) = list
        .iter()
        .map(|v| v.as_str().and_then(unhex))
        .collect::<Option<Vec<_>>>()
    else {
        return error(StatusCode::BAD_REQUEST, "every entry must be hex");
    };
    let txs = api.pre.warm_off_loop(txs).await;
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::SubmitMany { txs, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    let Ok(results) = answer.await else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    };
    let (mut admitted, mut known, mut rejected) = (0u64, 0u64, 0u64);
    let mut errors = Vec::new();
    let mut retry = Vec::new();
    for (i, r) in results.into_iter().enumerate() {
        match r {
            Submitted::Admitted { fresh: true, .. } => admitted += 1,
            Submitted::Admitted { fresh: false, .. } => known += 1,
            Submitted::Rejected {
                reason,
                retry: again,
            } => {
                rejected += 1;
                if again {
                    retry.push(i);
                }
                if errors.len() < 5 {
                    errors.push(reason);
                }
            }
        }
    }
    Json(json!({
        "admitted": admitted,
        "known": known,
        "rejected": rejected,
        "retry": retry,
        "errors": errors,
    }))
    .into_response()
}

async fn samples(api: Api, drain: bool) -> Response {
    let (reply, answer) = oneshot::channel();
    if api
        .requests
        .send(ApiRequest::Samples { drain, reply })
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "node stopped");
    }
    match answer.await {
        Ok(v) => Json(v).into_response(),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "node stopped"),
    }
}

async fn get_samples(State(api): State<Api>) -> Response {
    samples(api, false).await
}

async fn drain_samples(State(api): State<Api>) -> Response {
    samples(api, true).await
}

/// The node's status in Prometheus text exposition format (D-92).
#[allow(clippy::too_many_lines)] // one table row per metric
pub fn render_metrics(s: &Status) -> String {
    let rows: [(&str, &str, &str, u64); 35] = [
        ("view", "gauge", "Current view.", s.view.get()),
        (
            "finalized_height",
            "gauge",
            "Height of the finalized tip.",
            s.committed.get(),
        ),
        (
            "applied_height",
            "gauge",
            "Height executed.",
            s.applied.get(),
        ),
        (
            "last_voted_view",
            "gauge",
            "Durable last voted view.",
            s.last_voted.get(),
        ),
        (
            "locked_view",
            "gauge",
            "View of the durable locked QC.",
            s.locked_view.get(),
        ),
        (
            "commits_total",
            "counter",
            "Finality batches persisted.",
            s.commits,
        ),
        (
            "signature_cache_hits_total",
            "counter",
            "Signature checks answered from memory (D-106).",
            s.signature_cache_hits,
        ),
        (
            "signature_checks_total",
            "counter",
            "Signature checks that ran the curve arithmetic.",
            s.signature_checks,
        ),
        (
            "signature_batched_total",
            "counter",
            "Signature checks run in batches (D-137).",
            s.signature_batched,
        ),
        (
            "signature_batch_fallbacks_total",
            "counter",
            "Batch chunks checked one by one because a signature in them was bad.",
            s.signature_fallbacks,
        ),
        (
            "gossip_bad_entries_total",
            "counter",
            "Gossiped transactions that did not decode or verify (D-146).",
            s.gossip_bad_entries,
        ),
        (
            "gossip_peer_mutes_total",
            "counter",
            "Times a peer's gossip was ignored for carrying them (D-146).",
            s.gossip_mutes,
        ),
        (
            "gossip_dropped_total",
            "counter",
            "Gossip messages dropped: faulty ones and those of muted peers (D-146).",
            s.gossip_dropped,
        ),
        (
            "checkpoints_total",
            "counter",
            "Executor snapshots written (D-100).",
            s.checkpoints_written,
        ),
        (
            "txs_committed_total",
            "counter",
            "Transactions executed in finalized blocks.",
            s.txs_committed,
        ),
        (
            "txs_submitted_total",
            "counter",
            "Transactions admitted from clients.",
            s.txs_submitted,
        ),
        (
            "txs_gossiped_in_total",
            "counter",
            "Transactions admitted from gossip.",
            s.txs_gossiped_in,
        ),
        (
            "mempool_txs",
            "gauge",
            "Transactions in the mempool.",
            s.mempool_txs as u64,
        ),
        (
            "mempool_bytes",
            "gauge",
            "Bytes in the mempool.",
            s.mempool_bytes as u64,
        ),
        (
            "proposals_sent_total",
            "counter",
            "Proposals broadcast.",
            s.proposals_sent,
        ),
        (
            "timeouts_sent_total",
            "counter",
            "Timeouts broadcast.",
            s.timeouts_sent,
        ),
        (
            "set_changes_admitted_total",
            "counter",
            "Set-change entries held for proposing, from operators or gossip (D-173).",
            s.set_changes_admitted,
        ),
        (
            "set_changes_refused_total",
            "counter",
            "Set-change entries refused by execution's checks (D-173).",
            s.set_changes_refused,
        ),
        (
            "range_fetches_total",
            "counter",
            "Committed-range fetches sent.",
            s.range_fetches,
        ),
        (
            "link_fetches_total",
            "counter",
            "Fetches of a missing epoch link (D-206).",
            s.link_fetches,
        ),
        (
            "ranges_served_total",
            "counter",
            "Committed ranges served.",
            s.ranges_served,
        ),
        (
            "fetches_failed_total",
            "counter",
            "Fetches that failed.",
            s.fetches_failed,
        ),
        (
            "sync_dropped_total",
            "counter",
            "Sync answers refused.",
            s.sync_dropped,
        ),
        (
            "peers_connected",
            "gauge",
            "Validators with an open session.",
            s.peers_connected as u64,
        ),
        (
            "peer_queue_dropped_total",
            "counter",
            "Frames dropped on full peer queues.",
            s.queue_dropped,
        ),
        (
            "certified_height",
            "gauge",
            "Highest height with a state certificate (D-127).",
            s.certified,
        ),
        (
            "state_certificates_total",
            "counter",
            "State certificates formed.",
            s.state_certs,
        ),
        (
            "tree_certified_height",
            "gauge",
            "Highest height with a commitment 2 certificate (D-203).",
            s.tree_certified,
        ),
        (
            "tree_certificates_total",
            "counter",
            "Commitment 2 certificates formed.",
            s.tree_certs,
        ),
        (
            "unhealthy",
            "gauge",
            "1 if halted or the journal failed.",
            u64::from(s.halted || s.journal_failed),
        ),
    ];
    let mut out = String::new();
    for (name, kind, help, value) in rows {
        let _ = writeln!(out, "# HELP sagittarius_{name} {help}");
        let _ = writeln!(out, "# TYPE sagittarius_{name} {kind}");
        let _ = writeln!(out, "sagittarius_{name} {value}");
    }
    out
}

async fn metrics(State(api): State<Api>) -> Response {
    let body = render_metrics(&api.status.borrow());
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4",
        )],
        body,
    )
        .into_response()
}

/// Binds the endpoint and serves it until `stop` changes.
pub(crate) async fn serve(
    addr: SocketAddr,
    requests: mpsc::Sender<ApiRequest>,
    status: watch::Receiver<Status>,
    mut stop: watch::Receiver<bool>,
    pre: crate::preverify::Preverify,
) -> std::io::Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(addr).await?;
    let local = listener.local_addr()?;
    let app = Router::new()
        .route("/tx", post(submit))
        .route("/entry", post(submit_entry))
        .route("/tx/{id}", get(lookup))
        .route("/status", get(self::status))
        .route("/block/{height}", get(block))
        .route("/certificate/{height}", get(certificate))
        .route("/markets", get(markets))
        .route("/book/{market}", get(book))
        .route("/order/{height}/{tx}/{action}", get(order))
        .route("/account/{id}", get(account))
        .route("/proof/account/{id}", get(proof_account))
        .route("/proof/order/{market}/{order}", get(proof_order))
        .route("/proof/agent/{account}/{agent}", get(proof_agent))
        .route("/validator/{id}", get(validator))
        .route("/proof/validator/{id}", get(proof_validator))
        .route("/epochs", get(epochs))
        .route("/account/{id}/orders", get(account_orders))
        .route("/account/{id}/trades", get(account_trades))
        .route("/trades/{market}", get(trades))
        .route("/metrics", get(metrics))
        .route("/txs", post(submit_many))
        .route("/samples", get(get_samples))
        .route("/samples/drain", post(drain_samples))
        .route("/validators", get(validators))
        .route("/set-change", post(set_change))
        .layer(axum::extract::DefaultBodyLimit::max(16 << 20))
        .with_state(Api {
            requests,
            status,
            pre,
        });
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = stop.changed().await;
            })
            .await;
    });
    Ok((local, task))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_are_prometheus_text() {
        let status = Status {
            committed: sagittarius_types::Height::new(7),
            halted: true,
            ..Status::default()
        };
        let text = render_metrics(&status);
        assert!(text.contains(
            "# TYPE sagittarius_finalized_height gauge\nsagittarius_finalized_height 7\n"
        ));
        assert!(text.contains("sagittarius_unhealthy 1\n"));
        assert_eq!(text.lines().count(), 3 * 35);
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let (name, value) = line.split_once(' ').unwrap();
            assert!(
                name.starts_with("sagittarius_") && value.parse::<u64>().is_ok(),
                "{line}"
            );
        }
    }

    #[test]
    fn hex_round_trips_and_rejects_junk() {
        assert_eq!(hex(&[0, 0xab, 0xff]), "00abff");
        assert_eq!(unhex("00abff"), Some(vec![0, 0xab, 0xff]));
        assert_eq!(unhex("0x0A"), Some(vec![10]));
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
    }
}
