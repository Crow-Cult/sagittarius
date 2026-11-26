//! W4.4 (D-209, D-212): wallet accounts and agent keys in the exchange.
//! The vectors of `vectors/wallets.txt` (from `tools/vectors/gen.py`)
//! recomputed in Rust and run through admission; approvals, revocations,
//! expiry, scope, the bound on agents; version gates; snapshots.

use std::collections::BTreeMap;

use ed25519_dalek::Signer as _;
use sagittarius_config::Application;
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer, Ed25519Verifier, WalletChecks};
use sagittarius_execution::SystemState;
use sagittarius_orderbook::element;
use sagittarius_orderbook::wallet::{
    AGENT_LIFETIME_MS, AgentRefusal, AgentTransaction, MAX_AGENTS, Proof, SolanaFormat, Wallet,
    WalletAction, WalletOp, WalletOutcome,
};
use sagittarius_orderbook::{
    Action, ActionResult, Body, DEVNET_MARKET, ExchangeExecutor, ExchangeGenesis, ExchangeReceipt,
    SNAPSHOT_VERSION_AGENTS, Side, Tif,
};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    AccountId, ChainId, Digest, ENTRY_AGENT_TRANSACTION, ENTRY_WALLET_ACTION, Encode,
    ExecutionResult, Executor, Millis, ParentCertificate, Payload, ProtocolContext, ProtocolLimits,
    PublicKeyBytes, Round, SignatureBytes, Timing, ValidatedBlock, account_id,
};

type Exec = ExchangeExecutor<Blake3Hasher, Ed25519Verifier, WalletChecks>;

const VECTORS: &str = include_str!("vectors/wallets.txt");
/// The time of the vectors' approval.
const T0: u64 = 1_764_000_000_000;
const FUNDS: u64 = 1_000_000_000;

fn vectors() -> BTreeMap<&'static str, Vec<u8>> {
    VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let (name, hex) = l.split_once(' ').expect("name hex");
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
                .collect();
            (name, bytes)
        })
        .collect()
}

/// The vectors' context: chain `0x44 × 32`, version 4.
fn vector_context() -> ProtocolContext {
    ProtocolContext::new(ChainId::new(Digest::new([0x44; 32])), 4)
}

fn eth_wallet(v: &BTreeMap<&str, Vec<u8>>) -> Wallet {
    Wallet::Ethereum(v["eth.address"].as_slice().try_into().unwrap())
}

fn sol_key() -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&[0x21; 32])
}

fn sol_wallet() -> Wallet {
    Wallet::Solana(PublicKeyBytes::new(sol_key().verifying_key().to_bytes()))
}

fn agent_signer(seed: u8) -> Ed25519Signer {
    Ed25519Signer::from_seed([seed; 32])
}

fn decode_action(entry: &[u8]) -> WalletAction {
    assert_eq!(entry[0], ENTRY_WALLET_ACTION);
    WalletAction::from_entry(&entry[1..], 65_536).expect("decodes")
}

fn network(version: u16, funded: &[AccountId]) -> (TestNetwork, ExchangeGenesis) {
    let genesis = ExchangeGenesis::devnet(funded.iter().copied(), FUNDS, None);
    let net = TestNetwork::with_version(
        &[1, 1, 1, 1],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(genesis.clone()),
        Some(version),
    );
    (net, genesis)
}

fn executor(net: &TestNetwork, genesis: &ExchangeGenesis, context: ProtocolContext) -> Exec {
    ExchangeExecutor::new(
        Blake3Hasher,
        Ed25519Verifier,
        WalletChecks,
        context,
        ProtocolLimits::DEFAULT,
        genesis,
    )
    .unwrap()
    .with_system(SystemState::genesis(
        &Blake3Hasher,
        1_000,
        net.genesis().config().validators.clone(),
    ))
}

/// Builds and applies blocks with the proposer times given.
struct Chain {
    net: TestNetwork,
    parent: sagittarius_types::ParentRef,
    justify: ParentCertificate,
    round: u64,
}

impl Chain {
    fn new(net: TestNetwork) -> Self {
        let parent = net.genesis_parent();
        Self {
            net,
            parent,
            justify: ParentCertificate::Genesis,
            round: 0,
        }
    }

    fn block(&mut self, time: u64, entries: Vec<Vec<u8>>) -> ValidatedBlock {
        self.round += 1;
        let block = self.net.block_at(
            &self.parent,
            self.justify.clone(),
            Round::new(self.round),
            Payload::new(entries),
            Millis::new(time),
        );
        let block = self
            .net
            .block_validator()
            .validate_block(block, &self.parent)
            .expect("fixture block is valid");
        self.parent = block.as_parent();
        self.justify = ParentCertificate::Quorum(self.net.full_qc(block.round(), block.id()));
        block
    }

    fn run(&mut self, exec: &mut Exec, time: u64, entries: Vec<Vec<u8>>) -> Vec<ExchangeReceipt> {
        let block = self.block(time, entries);
        receipts(&exec.apply_committed(&block).unwrap())
    }
}

fn receipts(result: &ExecutionResult) -> Vec<ExchangeReceipt> {
    result
        .receipts
        .iter()
        .map(|r| ExchangeReceipt::from_bytes(r).unwrap())
        .collect()
}

/// A Solana wallet action signed in `format` over its canonical text.
fn sol_action(
    context: &ProtocolContext,
    nonce: u64,
    op: WalletOp,
    format: SolanaFormat,
) -> Vec<u8> {
    let mut action = WalletAction {
        wallet: sol_wallet(),
        nonce,
        op,
        proof: Proof::Solana {
            format,
            signature: SignatureBytes::new([0; 64]),
        },
    };
    let signature = sol_key().sign(&action.solana_message(context, format));
    action.proof = Proof::Solana {
        format,
        signature: SignatureBytes::new(signature.to_bytes()),
    };
    let mut entry = vec![ENTRY_WALLET_ACTION];
    action.encode(&mut entry);
    entry
}

fn approve(context: &ProtocolContext, nonce: u64, agent: &Ed25519Signer, name: &str) -> Vec<u8> {
    let op = WalletOp::Approve {
        agent: agent.public_key(),
        name: name.as_bytes().to_vec(),
    };
    sol_action(context, nonce, op, SolanaFormat::RawText)
}

fn revoke(context: &ProtocolContext, nonce: u64, agent: &Ed25519Signer) -> Vec<u8> {
    let op = WalletOp::Revoke {
        agent: agent.public_key(),
    };
    sol_action(context, nonce, op, SolanaFormat::OffchainV1)
}

fn agent_tx(
    context: &ProtocolContext,
    agent: &Ed25519Signer,
    account: AccountId,
    approval: u64,
    nonce: u64,
    actions: Vec<Action>,
) -> Vec<u8> {
    let body = Body::new(actions).to_canonical_bytes();
    let tx = AgentTransaction::sign(agent, context, account, approval, nonce, body);
    let mut entry = vec![ENTRY_AGENT_TRANSACTION];
    tx.encode(&mut entry);
    entry
}

fn bid(price: u64, lots: u64) -> Action {
    Action::Place {
        market: DEVNET_MARKET,
        side: Side::Bid,
        price,
        size: lots,
        tif: Tif::Gtc,
    }
}

#[test]
fn rust_matches_the_wallet_vectors() {
    let v = vectors();
    let ctx = vector_context();
    assert_eq!(ctx.to_canonical_bytes(), v["context"]);
    let h = Blake3Hasher;
    // Accounts: the wallet domain, never a key account's.
    assert_eq!(
        eth_wallet(&v).account(&h).as_bytes().as_slice(),
        v["eth.account"]
    );
    assert_eq!(
        sol_wallet().account(&h).as_bytes().as_slice(),
        v["sol.account"]
    );
    let Wallet::Solana(sol) = sol_wallet() else {
        unreachable!()
    };
    assert_eq!(
        account_id(&h, &sol).as_bytes().as_slice(),
        v["sol.key_account"]
    );

    // Ethereum: typed data digests, signatures, IDs, exact encodings.
    for (entry, digest, id) in [
        ("eth.approve.entry", "eth.approve.digest", "eth.approve.id"),
        ("eth.revoke.entry", "eth.revoke.digest", "eth.revoke.id"),
    ] {
        let action = decode_action(&v[entry]);
        assert_eq!(action.wallet, eth_wallet(&v));
        let mut again = vec![ENTRY_WALLET_ACTION];
        action.encode(&mut again);
        assert_eq!(again, v[entry], "{entry}");
        assert_eq!(
            action.eip712_digest(&ctx, &WalletChecks).as_slice(),
            v[digest]
        );
        assert_eq!(action.verify(&ctx, &WalletChecks), Ok(()), "{entry}");
        assert_eq!(action.id(&h, &ctx).as_bytes().as_slice(), v[id]);
    }

    // Solana: the canonical texts, the envelope, both formats.
    let ocms = decode_action(&v["sol.approve.ocms.entry"]);
    assert_eq!(ocms.solana_text(&ctx).as_bytes(), v["sol.approve.text"]);
    assert_eq!(
        ocms.solana_message(&ctx, SolanaFormat::OffchainV1),
        v["sol.approve.envelope"]
    );
    assert_eq!(ocms.verify(&ctx, &WalletChecks), Ok(()));
    assert_eq!(ocms.id(&h, &ctx).as_bytes().as_slice(), v["sol.approve.id"]);
    let raw = decode_action(&v["sol.approve.raw.entry"]);
    assert_eq!(raw.verify(&ctx, &WalletChecks), Ok(()));
    let revoked = decode_action(&v["sol.revoke.ocms.entry"]);
    assert_eq!(revoked.solana_text(&ctx).as_bytes(), v["sol.revoke.text"]);
    assert_eq!(revoked.verify(&ctx, &WalletChecks), Ok(()));
}

#[test]
fn rust_matches_the_agent_vectors() {
    let v = vectors();
    let ctx = vector_context();
    let h = Blake3Hasher;
    // The agent transaction.
    let entry = &v["agent_tx.entry"];
    assert_eq!(entry[0], ENTRY_AGENT_TRANSACTION);
    let tx = AgentTransaction::from_entry(&entry[1..], 65_536).unwrap();
    assert_eq!(tx.body, v["agent_tx.body"]);
    assert_eq!(tx.preimage(&ctx), v["agent_tx.preimage"]);
    assert_eq!(tx.id(&h, &ctx).as_bytes().as_slice(), v["agent_tx.id"]);
    assert_eq!(tx.agent.as_bytes().as_slice(), v["agent.key"]);
    let mut again = vec![ENTRY_AGENT_TRANSACTION];
    tx.encode(&mut again);
    assert_eq!(&again, entry);

    // The agent's record, its tree key, path and leaf.
    let eth_account = eth_wallet(&v).account(&h);
    let record = element::agent(
        &eth_account,
        &tx.agent,
        0,
        T0 + AGENT_LIFETIME_MS,
        1,
        b"Laptop",
    );
    assert_eq!(record, v["agent.record"]);
    let key = element::agent_key(&eth_account, &tx.agent);
    assert_eq!(key, v["agent.key_v2"]);
    assert_eq!(element::key(&record), Some(key.as_slice()));
    let path = sagittarius_execution::tree::path(&h, &key);
    assert_eq!(path.as_bytes().as_slice(), v["agent.path"]);
    assert_eq!(
        sagittarius_execution::tree::leaf(&h, &path, &record)
            .as_bytes()
            .as_slice(),
        v["agent.leaf"]
    );

    // Receipts.
    for (receipt, name) in [
        (
            ExchangeReceipt::AgentRefused(AgentRefusal::NotPermitted),
            "receipt.not_permitted",
        ),
        (
            ExchangeReceipt::Wallet(WalletOutcome::Approved),
            "receipt.approved",
        ),
        (
            ExchangeReceipt::Wallet(WalletOutcome::TooManyAgents),
            "receipt.too_many_agents",
        ),
    ] {
        assert_eq!(receipt.to_canonical_bytes(), v[name]);
        assert_eq!(ExchangeReceipt::from_bytes(&v[name]), Ok(receipt));
    }

    // Forgeries: each decodes but fails its check, or does not decode.
    for name in [
        "forged.eth.high_s",
        "forged.eth.other_chain",
        "forged.eth.other_address",
        "forged.sol.raw_as_envelope",
    ] {
        assert!(
            decode_action(&v[name]).verify(&ctx, &WalletChecks).is_err(),
            "{name}"
        );
    }
    assert!(WalletAction::from_entry(&v["forged.name_newline"][1..], 65_536).is_err());
}

#[test]
fn the_vectors_run_through_admission_in_block_order() {
    let v = vectors();
    let ctx = vector_context();
    let eth_account = eth_wallet(&v).account(&Blake3Hasher);
    let sol_account = sol_wallet().account(&Blake3Hasher);
    let (net, genesis) = network(4, &[eth_account, sol_account]);
    let mut exec = executor(&net, &genesis, ctx);
    let mut chain = Chain::new(net);
    let r = chain.run(
        &mut exec,
        T0,
        vec![
            v["eth.approve.entry"].clone(),
            v["agent_tx.entry"].clone(),
            v["refused.agent_tx.other_approval"].clone(),
            v["forged.eth.high_s"].clone(),
            v["forged.eth.other_chain"].clone(),
            v["forged.eth.other_address"].clone(),
            v["forged.name_newline"].clone(),
            v["forged.sol.raw_as_envelope"].clone(),
            v["sol.approve.ocms.entry"].clone(),
            v["sol.approve.raw.entry"].clone(),
        ],
    );
    assert_eq!(r[0], ExchangeReceipt::Wallet(WalletOutcome::Approved));
    let ExchangeReceipt::Applied(results) = &r[1] else {
        panic!("the agent's bid is applied: {:?}", r[1]);
    };
    assert!(matches!(results[0], ActionResult::Placed { rested: 2, .. }));
    assert_eq!(
        r[2],
        ExchangeReceipt::AgentRefused(AgentRefusal::OtherApproval)
    );
    for (i, receipt) in r.iter().enumerate().take(8).skip(3) {
        let expected = if i == 6 {
            ExchangeReceipt::Malformed
        } else {
            ExchangeReceipt::BadSignature
        };
        assert_eq!(*receipt, expected, "entry {i}");
    }
    assert_eq!(r[8], ExchangeReceipt::Wallet(WalletOutcome::Approved));
    // The same approval in the other format: the nonce is used.
    assert_eq!(
        r[9],
        ExchangeReceipt::StaleNonce {
            expected: 1,
            got: 0
        }
    );

    // The agent's record is the vector's element, in the tree.
    let agent = agent_signer(0x31).public_key();
    let state = exec.state();
    let record = state.agent(&eth_account, &agent).unwrap();
    let element = element::agent(
        &eth_account,
        &agent,
        record.approval,
        record.expires_at,
        record.nonce,
        &record.name,
    );
    assert_eq!(element, v["agent.record"]);
    assert_eq!(
        state.tree().get(&Blake3Hasher, &v["agent.key_v2"]),
        Some(v["agent.record"].as_slice())
    );
    // The bid is the wallet account's.
    assert_eq!(state.open_orders(&eth_account), 1);
    assert_eq!(exec.nonce(&eth_account), 1);

    // An agent's transfer is out of scope; its nonce still advances.
    let r = chain.run(
        &mut exec,
        T0 + 1,
        vec![v["refused.agent_tx.transfer"].clone()],
    );
    assert_eq!(
        r[0],
        ExchangeReceipt::AgentRefused(AgentRefusal::NotPermitted)
    );
    assert_eq!(exec.state().agent(&eth_account, &agent).unwrap().nonce, 2);

    // Revoked: its next transaction names an agent the account no longer has.
    let after_revoke = agent_tx(
        &ctx,
        &agent_signer(0x31),
        eth_account,
        0,
        2,
        vec![bid(6_000_000, 1)],
    );
    let r = chain.run(
        &mut exec,
        T0 + 2,
        vec![v["eth.revoke.entry"].clone(), after_revoke],
    );
    assert_eq!(r[0], ExchangeReceipt::Wallet(WalletOutcome::Revoked));
    assert_eq!(
        r[1],
        ExchangeReceipt::AgentRefused(AgentRefusal::UnknownAgent)
    );
    assert_eq!(
        exec.state().tree().get(&Blake3Hasher, &v["agent.key_v2"]),
        None
    );
}

#[test]
fn agents_expire_by_block_time_and_trade_only_for_their_account() {
    let sol_account = sol_wallet().account(&Blake3Hasher);
    let (net, genesis) = network(4, &[sol_account]);
    let ctx = *net.context();
    let mut exec = executor(&net, &genesis, ctx);
    let mut chain = Chain::new(net);
    let (a, b) = (agent_signer(0x41), agent_signer(0x42));
    let r = chain.run(
        &mut exec,
        T0,
        vec![
            approve(&ctx, 0, &a, "Laptop"),
            approve(&ctx, 1, &b, "Phone"),
            agent_tx(&ctx, &a, sol_account, 0, 0, vec![bid(6_000_000, 1)]),
        ],
    );
    assert_eq!(
        r[..2].to_vec(),
        vec![ExchangeReceipt::Wallet(WalletOutcome::Approved); 2]
    );
    let ExchangeReceipt::Applied(placed) = &r[2] else {
        panic!("applied");
    };
    let ActionResult::Placed { order, .. } = placed[0] else {
        panic!("placed");
    };
    // Another agent of the same account cancels it: the order is the account's.
    let cancel = Action::Cancel {
        market: DEVNET_MARKET,
        order,
    };
    let r = chain.run(
        &mut exec,
        T0 + 1,
        vec![agent_tx(&ctx, &b, sol_account, 1, 0, vec![cancel])],
    );
    assert_eq!(r[0], ExchangeReceipt::Applied(vec![ActionResult::Done]));
    assert_eq!(exec.state().open_orders(&sol_account), 0);

    // An agent's mint is out of scope too.
    let mint = Action::Mint {
        asset: sagittarius_orderbook::DEVNET_BTC,
        to: sol_account,
        amount: 1,
    };
    let r = chain.run(
        &mut exec,
        T0 + 2,
        vec![agent_tx(&ctx, &a, sol_account, 0, 1, vec![mint])],
    );
    assert_eq!(
        r[0],
        ExchangeReceipt::AgentRefused(AgentRefusal::NotPermitted)
    );

    // Valid until 30 days after the approving block, by block time.
    let last = T0 + AGENT_LIFETIME_MS - 1;
    let r = chain.run(
        &mut exec,
        last,
        vec![agent_tx(
            &ctx,
            &a,
            sol_account,
            0,
            2,
            vec![bid(6_000_000, 1)],
        )],
    );
    assert!(matches!(r[0], ExchangeReceipt::Applied(_)), "{:?}", r[0]);
    let r = chain.run(
        &mut exec,
        T0 + AGENT_LIFETIME_MS,
        vec![agent_tx(
            &ctx,
            &a,
            sol_account,
            0,
            3,
            vec![bid(6_000_000, 1)],
        )],
    );
    assert_eq!(r[0], ExchangeReceipt::AgentRefused(AgentRefusal::Expired));
    // Nothing advanced for the expired agent.
    assert_eq!(
        exec.state()
            .agent(&sol_account, &a.public_key())
            .unwrap()
            .nonce,
        3
    );
}

#[test]
fn re_approval_starts_fresh_and_old_transactions_stay_dead() {
    let sol_account = sol_wallet().account(&Blake3Hasher);
    let (net, genesis) = network(4, &[sol_account]);
    let ctx = *net.context();
    let mut exec = executor(&net, &genesis, ctx);
    let mut chain = Chain::new(net);
    let a = agent_signer(0x41);
    let old = agent_tx(&ctx, &a, sol_account, 0, 0, vec![bid(6_000_000, 1)]);
    let r = chain.run(
        &mut exec,
        T0,
        vec![approve(&ctx, 0, &a, "Laptop"), old.clone()],
    );
    assert!(matches!(r[1], ExchangeReceipt::Applied(_)));
    // Revoked, then approved again under wallet nonce 2: a fresh record.
    let r = chain.run(
        &mut exec,
        T0 + 1,
        vec![
            revoke(&ctx, 1, &a),
            approve(&ctx, 2, &a, "Laptop"),
            old,
            agent_tx(&ctx, &a, sol_account, 2, 0, vec![bid(6_000_000, 1)]),
        ],
    );
    assert_eq!(r[0], ExchangeReceipt::Wallet(WalletOutcome::Revoked));
    assert_eq!(r[1], ExchangeReceipt::Wallet(WalletOutcome::Approved));
    // The transaction signed under the first approval does not come back.
    assert_eq!(
        r[2],
        ExchangeReceipt::AgentRefused(AgentRefusal::OtherApproval)
    );
    assert!(matches!(r[3], ExchangeReceipt::Applied(_)));
    // Replaying a used wallet action, or revoking an unknown agent.
    let r = chain.run(
        &mut exec,
        T0 + 2,
        vec![
            approve(&ctx, 2, &a, "Laptop"),
            revoke(&ctx, 3, &agent_signer(0x77)),
        ],
    );
    assert_eq!(
        r[0],
        ExchangeReceipt::StaleNonce {
            expected: 3,
            got: 2
        }
    );
    assert_eq!(r[1], ExchangeReceipt::Wallet(WalletOutcome::UnknownAgent));
    // A gapped agent nonce.
    let r = chain.run(
        &mut exec,
        T0 + 3,
        vec![agent_tx(&ctx, &a, sol_account, 2, 5, vec![])],
    );
    assert_eq!(
        r[0],
        ExchangeReceipt::GappedNonce {
            expected: 1,
            got: 5
        }
    );
    // Re-approved while live and used (nonce 1 under approval 2): the record
    // is replaced, its nonce starts again at 0 under approval 4, and the
    // next transaction under approval 2 is dead.
    let r = chain.run(
        &mut exec,
        T0 + 4,
        vec![
            approve(&ctx, 4, &a, "Laptop"),
            agent_tx(&ctx, &a, sol_account, 2, 1, vec![]),
            agent_tx(&ctx, &a, sol_account, 4, 0, vec![]),
        ],
    );
    assert_eq!(r[0], ExchangeReceipt::Wallet(WalletOutcome::Approved));
    assert_eq!(
        r[1],
        ExchangeReceipt::AgentRefused(AgentRefusal::OtherApproval)
    );
    assert_eq!(r[2], ExchangeReceipt::Applied(vec![]));
    let record = exec.state().agent(&sol_account, &a.public_key()).unwrap();
    assert_eq!((record.approval, record.nonce), (4, 1));
    assert_eq!(record.expires_at, T0 + 4 + AGENT_LIFETIME_MS);
}

#[test]
fn an_account_holds_at_most_8_live_agents_and_expired_ones_make_room() {
    let sol_account = sol_wallet().account(&Blake3Hasher);
    let (net, genesis) = network(4, &[sol_account]);
    let ctx = *net.context();
    let mut exec = executor(&net, &genesis, ctx);
    let mut chain = Chain::new(net);
    let agents: Vec<Ed25519Signer> = (0x50..0x50 + 10).map(agent_signer).collect();
    let mut nonce = 0;
    let mut entries = Vec::new();
    for agent in &agents[..MAX_AGENTS] {
        entries.push(approve(&ctx, nonce, agent, "Device"));
        nonce += 1;
    }
    let r = chain.run(&mut exec, T0, entries);
    assert!(
        r.iter()
            .all(|r| *r == ExchangeReceipt::Wallet(WalletOutcome::Approved))
    );
    // A ninth is refused; re-approving one already there is not a ninth.
    let r = chain.run(
        &mut exec,
        T0 + 1,
        vec![
            approve(&ctx, nonce, &agents[8], "Device"),
            approve(&ctx, nonce + 1, &agents[0], "Renamed"),
        ],
    );
    nonce += 2;
    assert_eq!(r[0], ExchangeReceipt::Wallet(WalletOutcome::TooManyAgents));
    assert_eq!(r[1], ExchangeReceipt::Wallet(WalletOutcome::Approved));
    assert_eq!(exec.state().agents_of(&sol_account).len(), MAX_AGENTS);
    // Once the first seven expire (the renamed one lives a block longer),
    // a new approval prunes them and fits.
    let r = chain.run(
        &mut exec,
        T0 + AGENT_LIFETIME_MS,
        vec![approve(&ctx, nonce, &agents[9], "Device")],
    );
    assert_eq!(r[0], ExchangeReceipt::Wallet(WalletOutcome::Approved));
    let kept: Vec<PublicKeyBytes> = exec
        .state()
        .agents_of(&sol_account)
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    let mut expected = vec![agents[0].public_key(), agents[9].public_key()];
    expected.sort();
    assert_eq!(kept, expected);
    assert_eq!(
        exec.state().recompute_tree(&Blake3Hasher).root(),
        exec.state().tree().root()
    );
    // Commitment 1 holds the same agents.
    assert_eq!(
        exec.state().recompute(&Blake3Hasher).to_bytes(),
        exec.state().accumulator().to_bytes()
    );
    exec.state().audit().unwrap();
}

#[test]
fn keys_that_cannot_verify_do_not_decode() {
    let sol_account = sol_wallet().account(&Blake3Hasher);
    let (net, genesis) = network(4, &[sol_account]);
    let ctx = *net.context();
    let mut exec = executor(&net, &genesis, ctx);
    let mut chain = Chain::new(net);
    // The identity point, a small-order key, as an agent.
    let mut weak = [0u8; 32];
    weak[0] = 1;
    let op = WalletOp::Approve {
        agent: PublicKeyBytes::new(weak),
        name: b"Weak".to_vec(),
    };
    let r = chain.run(
        &mut exec,
        T0,
        vec![
            sol_action(&ctx, 0, op, SolanaFormat::RawText),
            vec![ENTRY_WALLET_ACTION, 9],
        ],
    );
    assert_eq!(r, vec![ExchangeReceipt::Malformed; 2]);
    assert_eq!(exec.nonce(&sol_account), 0);
}

#[test]
fn before_version_4_wallet_entries_are_malformed() {
    let v = vectors();
    let (net, genesis) = network(3, &[]);
    let v3 = ProtocolContext::new(ChainId::new(Digest::new([0x44; 32])), 3);
    let mut exec = executor(&net, &genesis, v3);
    let mut chain = Chain::new(net);
    let r = chain.run(
        &mut exec,
        T0,
        vec![v["eth.approve.entry"].clone(), v["agent_tx.entry"].clone()],
    );
    assert_eq!(r, vec![ExchangeReceipt::Malformed; 2]);
}

#[test]
fn snapshots_carry_the_agents_and_restore_the_same_root() {
    let sol_account = sol_wallet().account(&Blake3Hasher);
    let (net, genesis) = network(4, &[sol_account]);
    let ctx = *net.context();
    let mut exec = executor(&net, &genesis, ctx);
    let mut chain = Chain::new(network(4, &[sol_account]).0);
    let (a, b) = (agent_signer(0x41), agent_signer(0x42));
    chain.run(
        &mut exec,
        T0,
        vec![
            approve(&ctx, 0, &a, "Laptop"),
            approve(&ctx, 1, &b, "Phone"),
            agent_tx(&ctx, &a, sol_account, 0, 0, vec![bid(6_000_000, 2)]),
        ],
    );
    let snapshot = exec.snapshot().unwrap();
    assert_eq!(snapshot.state[0], SNAPSHOT_VERSION_AGENTS);
    let mut restored = executor(&net, &genesis, ctx);
    restored.restore(&snapshot).unwrap();
    assert_eq!(
        restored.state().agents_of(&sol_account),
        exec.state().agents_of(&sol_account)
    );
    assert_eq!(restored.state().tree().root(), exec.state().tree().root());
    assert_eq!(restored.snapshot().unwrap().state, snapshot.state);

    // The same contents without the agents section, or under the version 3
    // format byte, are refused.
    let mut old_format = snapshot.clone();
    old_format.state[0] = sagittarius_orderbook::SNAPSHOT_VERSION_SYSTEM;
    assert!(executor(&net, &genesis, ctx).restore(&old_format).is_err());
    // An agent changed in the snapshot no longer recomputes the root.
    let record = exec
        .state()
        .agent(&sol_account, &a.public_key())
        .unwrap()
        .clone();
    let needle = element::agent(
        &sol_account,
        &a.public_key(),
        record.approval,
        record.expires_at,
        record.nonce,
        &record.name,
    )[1..]
        .to_vec();
    let at = snapshot
        .state
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("the agent is in the snapshot");
    let mut tampered = snapshot.clone();
    tampered.state[at + 64 + 8 + 8 + 7] ^= 1; // its nonce
    assert!(executor(&net, &genesis, ctx).restore(&tampered).is_err());
}
