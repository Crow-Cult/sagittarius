//! E5.3: the exchange behind the `Executor` interface (D-123, D-124).

use sagittarius_config::Application;
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer, Ed25519Verifier, WalletChecks};
use sagittarius_execution::ExecutionError;
use sagittarius_orderbook::{
    Action, ActionResult, Body, DEVNET_BTC, DEVNET_MARKET, DEVNET_USDC, End, ExchangeExecutor,
    ExchangeGenesis, ExchangeReceipt, OrderId, Reason, Side, Tif,
};
use sagittarius_testkit::{TestNetwork, signer};
use sagittarius_types::{
    AccountId, Encode, Executor, ProtocolLimits, Timing, Transaction, ValidatedBlock, account_id,
};

type Exec = ExchangeExecutor<Blake3Hasher, Ed25519Verifier, WalletChecks>;

const FUNDS: u64 = 1_000_000_000;

fn alice() -> Ed25519Signer {
    signer(31)
}

fn bob() -> Ed25519Signer {
    signer(32)
}

fn faucet() -> Ed25519Signer {
    signer(33)
}

fn id_of(who: &Ed25519Signer) -> AccountId {
    account_id(&Blake3Hasher, &who.public_key())
}

fn genesis() -> ExchangeGenesis {
    ExchangeGenesis::devnet(
        [id_of(&alice()), id_of(&bob())],
        FUNDS,
        Some(faucet().public_key()),
    )
}

fn network() -> TestNetwork {
    TestNetwork::with_application(
        &[1, 1, 1, 1],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(genesis()),
    )
}

fn executor(net: &TestNetwork) -> Exec {
    ExchangeExecutor::new(
        Blake3Hasher,
        Ed25519Verifier,
        WalletChecks,
        *net.context(),
        ProtocolLimits::DEFAULT,
        &genesis(),
    )
    .unwrap()
}

fn tx(net: &TestNetwork, who: &Ed25519Signer, nonce: u64, actions: Vec<Action>) -> Vec<u8> {
    let body = Body::new(actions).to_canonical_bytes();
    Transaction::sign(who, net.context(), nonce, body).to_canonical_bytes()
}

fn order(side: Side, price: u64, lots: u64, tif: Tif) -> Action {
    Action::Place {
        market: DEVNET_MARKET,
        side,
        price,
        size: lots,
        tif,
    }
}

fn receipts(result: &sagittarius_types::ExecutionResult) -> Vec<ExchangeReceipt> {
    result
        .receipts
        .iter()
        .map(|r| ExchangeReceipt::from_bytes(r).unwrap())
        .collect()
}

#[test]
fn admission_follows_d61_and_applied_receipts_carry_every_action() {
    let net = network();
    assert_eq!(net.context().protocol_version(), 1);
    let mut exec = executor(&net);
    let a = alice();
    let mut forged = Transaction::sign(&a, net.context(), 1, vec![]);
    forged.signature = Transaction::sign(&bob(), net.context(), 1, vec![]).signature;
    let block1 = vec![
        tx(&net, &a, 0, vec![order(Side::Ask, 100, 2, Tif::Gtc)]),
        b"not a transaction".to_vec(),
        forged.to_canonical_bytes(),
        tx(&net, &a, 0, vec![]),
        tx(&net, &a, 5, vec![]),
        Transaction::sign(&a, net.context(), 1, vec![9, 9]).to_canonical_bytes(),
        tx(
            &net,
            &bob(),
            0,
            vec![
                order(Side::Bid, 100, 1, Tif::Ioc),
                Action::Mint {
                    asset: DEVNET_BTC,
                    to: id_of(&bob()),
                    amount: 1,
                },
            ],
        ),
    ];
    let chain = net.chain_of([block1]);
    let result = exec.apply_committed(&chain[0]).unwrap();
    let r = receipts(&result);
    assert_eq!(r[1], ExchangeReceipt::Malformed);
    assert_eq!(r[2], ExchangeReceipt::BadSignature);
    assert_eq!(
        r[3],
        ExchangeReceipt::StaleNonce {
            expected: 1,
            got: 0
        }
    );
    assert_eq!(
        r[4],
        ExchangeReceipt::GappedNonce {
            expected: 1,
            got: 5
        }
    );
    // Signed and in sequence, but not a body: the nonce still advances.
    assert_eq!(r[5], ExchangeReceipt::Malformed);
    assert_eq!(exec.nonce(&id_of(&a)), 2);
    // The resting ask is entry 0's; bob's taker (entry 6) fills against it.
    let ExchangeReceipt::Applied(ask) = &r[0] else {
        panic!("applied");
    };
    assert!(matches!(ask[0], ActionResult::Placed { rested: 2, .. }));
    let ExchangeReceipt::Applied(bid) = &r[6] else {
        panic!("applied");
    };
    assert_eq!(bid.len(), 2);
    assert!(matches!(
        &bid[0],
        ActionResult::Placed { order, filled: 1, end: End::Done, fills, .. }
            if *order == OrderId::new(1, 6, 0) && fills[0].maker_order == OrderId::new(1, 0, 0)
    ));
    assert_eq!(bid[1], ActionResult::Rejected(Reason::Unauthorized));
    assert_eq!(
        result.state_root,
        exec.root_at(chain[0].height(), &chain[0].id())
    );
    let state = exec.state();
    state.audit().unwrap();
    assert_eq!(
        state.balance(&id_of(&bob()), DEVNET_USDC).available,
        FUNDS - 100
    );
    for (bytes, receipt) in result.receipts.iter().zip(&r) {
        assert_eq!(&receipt.to_canonical_bytes(), bytes);
    }
}

#[test]
fn the_faucet_mints_and_the_cursor_is_idempotent() {
    let net = network();
    let mut exec = executor(&net);
    let mint = Action::Mint {
        asset: DEVNET_USDC,
        to: id_of(&alice()),
        amount: 7,
    };
    let chain = net.chain_of([vec![tx(&net, &faucet(), 0, vec![mint])], vec![]]);
    let first = exec.apply_committed(&chain[0]).unwrap();
    assert_eq!(
        receipts(&first)[0],
        ExchangeReceipt::Applied(vec![ActionResult::Done])
    );
    assert_eq!(exec.apply_committed(&chain[0]).unwrap(), first);
    assert!(matches!(
        exec.apply_committed(&net.chain_of([vec![], vec![], vec![]])[2]),
        Err(ExecutionError::OutOfOrder { .. })
    ));
    let other = net.chain_of([vec![b"x".to_vec()]]);
    assert!(matches!(
        exec.apply_committed(&other[0]),
        Err(ExecutionError::Conflict { .. })
    ));
    assert_eq!(
        exec.state()
            .balance(&id_of(&alice()), DEVNET_USDC)
            .available,
        FUNDS + 7
    );
}

#[test]
fn restoring_a_snapshot_continues_exactly_like_replay() {
    let net = network();
    let blocks: Vec<Vec<Vec<u8>>> = (0..6u64)
        .map(|n| {
            vec![
                tx(
                    &net,
                    &alice(),
                    n,
                    vec![order(Side::Ask, 100 + n, 2, Tif::Gtc)],
                ),
                tx(&net, &bob(), n, vec![order(Side::Bid, 103, 1, Tif::Gtc)]),
            ]
        })
        .collect();
    let chain: Vec<ValidatedBlock> = net.chain_of(blocks);
    let mut full = executor(&net);
    let results: Vec<_> = chain
        .iter()
        .map(|b| full.apply_committed(b).unwrap())
        .collect();

    let mut first = executor(&net);
    for b in &chain[..3] {
        first.apply_committed(b).unwrap();
    }
    let snapshot = first.snapshot().unwrap();
    let mut restored = executor(&net);
    restored.restore(&snapshot).unwrap();
    assert_eq!(
        restored.apply_committed(&chain[2]).unwrap().state_root,
        results[2].state_root
    );
    for (b, want) in chain[3..].iter().zip(&results[3..]) {
        assert_eq!(&restored.apply_committed(b).unwrap(), want);
    }
    assert_eq!(restored.state().to_bytes(), full.state().to_bytes());

    let mut wrong = snapshot.clone();
    wrong.state_root = results[0].state_root;
    let mut refused = executor(&net);
    assert!(matches!(
        refused.restore(&wrong),
        Err(ExecutionError::BadSnapshot(_))
    ));
    let mut garbage = snapshot;
    garbage.state.push(0);
    assert!(refused.restore(&garbage).is_err());
}

/// A small deterministic generator for the crash test's blocks.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// `blocks` random blocks from alice, bob and the faucet: limit orders on
/// both sides, IOC takers, cancels of earlier orders, transfers and mints.
fn random_chain(
    net: &TestNetwork,
    seed: u64,
    blocks: u64,
) -> (Vec<ValidatedBlock>, Vec<Vec<Action>>) {
    let mut rng = Rng(seed | 1);
    let mut actions = Vec::new();
    let senders = [alice(), bob(), faucet()];
    let mut nonces = [0u64; 3];
    let mut placed: [Vec<OrderId>; 3] = Default::default();
    let payloads: Vec<Vec<Vec<u8>>> = (1..=blocks)
        .map(|height| {
            let mut entries = Vec::new();
            let mut block_actions = Vec::new();
            for _ in 0..=rng.below(4) {
                let who = usize::try_from(rng.below(3)).unwrap();
                let action = match rng.below(10) {
                    0..=3 => order(
                        if rng.below(2) == 0 {
                            Side::Bid
                        } else {
                            Side::Ask
                        },
                        95 + rng.below(10),
                        1 + rng.below(3),
                        if rng.below(3) == 0 {
                            Tif::Ioc
                        } else {
                            Tif::Gtc
                        },
                    ),
                    // One of the sender's own earlier orders, if any.
                    4..=5 if !placed[who].is_empty() => Action::Cancel {
                        market: DEVNET_MARKET,
                        order: placed[who]
                            [usize::try_from(rng.below(placed[who].len() as u64)).unwrap()],
                    },
                    6..=7 => Action::Transfer {
                        asset: if rng.below(2) == 0 {
                            DEVNET_BTC
                        } else {
                            DEVNET_USDC
                        },
                        to: id_of(&senders[usize::try_from(rng.below(3)).unwrap()]),
                        amount: 1 + rng.below(1_000_000),
                    },
                    _ => Action::Mint {
                        asset: DEVNET_USDC,
                        to: id_of(&senders[usize::try_from(rng.below(2)).unwrap()]),
                        amount: 1 + rng.below(1_000_000),
                    },
                };
                if let Action::Place { .. } = action {
                    let index = u32::try_from(entries.len()).unwrap();
                    placed[who].push(OrderId::new(height, index, 0));
                }
                entries.push(tx(net, &senders[who], nonces[who], vec![action.clone()]));
                block_actions.push(action);
                nonces[who] += 1;
            }
            actions.push(block_actions);
            entries
        })
        .collect();
    (net.chain_of(payloads), actions)
}

/// E8.2 (D-204): a node killed at any point loses its tree with the rest of
/// its memory and rebuilds it from the newest snapshot and the finalized
/// blocks above it (D-100, D-85). Restored at every height of a random
/// chain, or replayed from genesis, the tree's root equals the uninterrupted
/// run's at every later height, and equals a tree built from scratch.
#[test]
fn a_restored_executor_rebuilds_the_tree_to_the_same_root_at_every_height() {
    let net = network();
    // (fills, cancels that removed an order, transfers and mints applied)
    let mut seen = (0, 0, 0);
    for seed in 1..=6 {
        let (chain, actions) = random_chain(&net, seed, 30);
        let mut full = executor(&net);
        let mut roots = Vec::new();
        let mut snapshots = Vec::new();
        for (b, block_actions) in chain.iter().zip(&actions) {
            let result = full.apply_committed(b).unwrap();
            for (receipt, action) in receipts(&result).iter().zip(block_actions) {
                match (receipt, action) {
                    (ExchangeReceipt::Applied(r), Action::Place { .. }) => {
                        if let ActionResult::Placed { fills, .. } = &r[0] {
                            seen.0 += fills.len();
                        }
                    }
                    (ExchangeReceipt::Applied(r), Action::Cancel { .. })
                        if r[0] == ActionResult::Done =>
                    {
                        seen.1 += 1;
                    }
                    (ExchangeReceipt::Applied(r), _) if r[0] == ActionResult::Done => {
                        seen.2 += 1;
                    }
                    _ => {}
                }
            }
            let state = full.state();
            assert_eq!(state.tree(), &state.recompute_tree(&Blake3Hasher));
            roots.push(state.tree().root());
            snapshots.push(full.snapshot().unwrap());
        }
        assert!(full.state().tree().len() > 5, "seed {seed}: a busy chain");
        let mut from_genesis = executor(&net);
        for (b, root) in chain.iter().zip(&roots) {
            from_genesis.apply_committed(b).unwrap();
            assert_eq!(&from_genesis.state().tree().root(), root);
        }
        for (at, snapshot) in snapshots.iter().enumerate() {
            let mut restored = executor(&net);
            restored.restore(snapshot).unwrap();
            assert_eq!(
                restored.state().tree().root(),
                roots[at],
                "seed {seed} at {at}"
            );
            for (b, root) in chain[at + 1..].iter().zip(&roots[at + 1..]) {
                restored.apply_committed(b).unwrap();
                assert_eq!(
                    &restored.state().tree().root(),
                    root,
                    "seed {seed} from {at}"
                );
            }
        }
    }
    assert!(seen.0 > 20 && seen.1 > 10 && seen.2 > 20, "{seen:?}");
}
