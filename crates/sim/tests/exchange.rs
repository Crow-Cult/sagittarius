//! D-126: the exchange in the simulator. Clients trade on the devnet
//! market; every honest node's book is byte-for-byte the same at the end,
//! keeps the engine invariants, and has actually traded.

use sagittarius_sim::scenarios::{ClientConfig, Clients, Setup, check};
use sagittarius_sim::{FixedDelay, Stop};
use sagittarius_types::{Executor, Timing};

const FAST: Timing = Timing {
    delta_ms: 20,
    base_ms: 100,
    cap_ms: 2_000,
};

#[test]
fn clients_trade_and_every_node_holds_the_same_book() {
    let setup = Setup::exchange(&[1, 1, 1, 1], FAST, 8);
    assert!(setup.is_exchange());
    let parts = setup.parts();
    let mut c = parts.cluster(FixedDelay(5), 7).with_source(
        Clients::new(ClientConfig::valid(8).mixed(60), *parts.net.context()).for_exchange(),
    );
    for i in 0..c.len() {
        c.start(i);
    }
    let stop = c.run_while(60_000, |c| c.nodes().all(|n| n.ledger.len() >= 150));
    assert_eq!(stop, Stop::Done);
    assert!(check(&c).is_empty(), "{:?}", check(&c));

    let height = c.nodes().map(|n| n.ledger.len()).min().unwrap();
    // Replay every node's ledger up to a common height into a fresh executor.
    let books: Vec<Vec<u8>> = c
        .nodes()
        .map(|n| {
            let mut exec = sagittarius_sim::scenarios::Exec::new(
                parts.net.genesis(),
                sagittarius_crypto::Blake3Hasher,
                sagittarius_crypto::Ed25519Verifier,
            );
            for block in &n.ledger[..height] {
                exec.apply_committed(block).unwrap();
            }
            let book = exec.exchange().unwrap();
            book.audit().unwrap();
            book.to_bytes()
        })
        .collect();
    assert!(books.windows(2).all(|w| w[0] == w[1]));

    // D-127: every node certified the same claims, each its own root.
    let certified: Vec<usize> = c.nodes().map(|n| n.certified.len()).collect();
    assert!(certified.iter().all(|&n| n >= 10), "{certified:?}");
    for n in c.nodes() {
        for (height, claim) in &n.certified {
            let root = n.roots[usize::try_from(*height).unwrap() - 1];
            assert_eq!(claim.state_root, root, "node {} at {height}", n.index);
        }
    }

    let node = c.node(0);
    let book = node.executor.exchange().unwrap();
    let fees = book.balance(
        &book.config().fee_account(),
        sagittarius_orderbook::DEVNET_USDC,
    );
    assert!(fees.available > 0, "takers paid fees");
    assert!(
        node.receipts.get("applied").copied().unwrap_or(0) > 100,
        "{:?}",
        node.receipts
    );
    for kind in ["stale", "gapped", "bad-signature", "malformed"] {
        assert!(
            node.receipts.contains_key(kind),
            "{kind}: {:?}",
            node.receipts
        );
    }
}
