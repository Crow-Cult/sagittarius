//! D-126: the exchange in the simulator. Clients trade on the devnet
//! market; every honest node's book is byte-for-byte the same at the end,
//! keeps the engine invariants, and has actually traded.

use sagittarius_sim::scenarios::{ClientConfig, Clients, Roles, Setup, Violation, check};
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

/// Four nodes on the version 3 exchange with clients, run to `height`;
/// `prepare` adjusts the nodes first.
fn run_v3<'a>(
    parts: &'a sagittarius_sim::scenarios::Parts<'a>,
    seed: u64,
    height: usize,
    prepare: impl FnOnce(
        &mut sagittarius_sim::Cluster<sagittarius_sim::scenarios::ConsensusNode<'a>, FixedDelay>,
    ),
) -> sagittarius_sim::Cluster<sagittarius_sim::scenarios::ConsensusNode<'a>, FixedDelay> {
    let mut c = parts.cluster(FixedDelay(5), seed).with_source(
        Clients::new(ClientConfig::valid(8).mixed(60), *parts.net.context()).for_exchange(),
    );
    prepare(&mut c);
    for i in 0..c.len() {
        c.start(i);
    }
    let stop = c.run_while(60_000, |c| {
        c.nodes()
            .filter(|n| !n.byzantine)
            .all(|n| n.ledger.len() >= height)
    });
    assert_eq!(stop, Stop::Done);
    c
}

/// D-203: on protocol version 3 every node certifies both roots at every
/// certified height, each its own, the same on every node.
#[test]
fn version_3_certifies_the_tree_root_beside_the_lthash_root() {
    let setup = Setup::exchange(&[1, 1, 1, 1], FAST, 8).at_version(&[1, 1, 1, 1], 3);
    let parts = setup.parts();
    let c = run_v3(&parts, 11, 120, |_| {});
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    for n in c.nodes() {
        assert!(n.tree_certified.len() >= 10, "node {}", n.index);
        assert!(n.certified.len() >= 10, "node {}", n.index);
        for (height, claim) in &n.tree_certified {
            let at = usize::try_from(*height).unwrap() - 1;
            assert_eq!(
                claim.state_root, n.tree_roots[at],
                "node {} at {height}",
                n.index
            );
            assert_eq!(claim.block_id, n.ledger[at].id());
            assert_eq!(n.certified[height].block_id, claim.block_id);
        }
    }
    let book = c.node(0).executor.exchange().unwrap();
    assert!(book.tree().len() > 10, "the clients traded");
}

/// D-203: a node whose tree root differs from everyone else's finds that
/// its own commitment 2 root disagrees with the certificate the others
/// form, while commitment 1 still agrees: the node would stop (D-127).
#[test]
fn a_node_with_a_wrong_tree_root_diverges_under_commitment_2_only() {
    let setup = Setup::exchange(&[1, 1, 1, 1], FAST, 8).at_version(&[1, 1, 1, 1], 3);
    let parts = setup.parts();
    let c = run_v3(&parts, 12, 60, |c| c.node_mut(2).tree_fault = true);
    let violations = check(&c);
    assert!(!violations.is_empty());
    for v in &violations {
        assert!(
            matches!(
                v,
                Violation::StateDiverged {
                    node: 2,
                    commitment: 2,
                    ..
                }
            ),
            "{violations:?}"
        );
    }
    // The others certified their trees without node 2's votes.
    for n in c.nodes().filter(|n| n.index != 2) {
        assert!(n.tree_certified.len() >= 4, "node {}", n.index);
        for (height, claim) in &n.tree_certified {
            assert_eq!(
                claim.state_root,
                n.tree_roots[usize::try_from(*height).unwrap() - 1]
            );
        }
    }
}

/// D-203: a Byzantine validator that signs a wrong tree root cannot get it
/// certified; honest nodes certify their own roots without its votes and
/// see no divergence.
#[test]
fn a_validator_that_signs_a_wrong_tree_root_is_outvoted() {
    let setup = Setup::exchange(&[1, 1, 1, 1], FAST, 8).at_version(&[1, 1, 1, 1], 3);
    let parts = setup.parts_with(Roles::honest(4).byzantine(3));
    let c = run_v3(&parts, 13, 80, |c| {
        c.node_mut(3).set_program("lie-tree".parse().unwrap());
    });
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    assert!(c.node(3).program.as_ref().unwrap().stats.lied >= 8);
    for n in c.nodes().filter(|n| !n.byzantine) {
        assert!(n.tree_certified.len() >= 6, "node {}", n.index);
        for (height, claim) in &n.tree_certified {
            assert_eq!(
                claim.state_root,
                n.tree_roots[usize::try_from(*height).unwrap() - 1]
            );
        }
    }
}

/// The checker itself (D-127, D-203): two honest nodes holding different
/// certified claims at one height are a conflict under either commitment.
#[test]
fn the_checker_finds_conflicting_certificates_under_either_commitment() {
    let setup = Setup::exchange(&[1, 1, 1, 1], FAST, 8).at_version(&[1, 1, 1, 1], 3);
    let parts = setup.parts();
    for commitment in [1u8, 2] {
        let mut c = run_v3(&parts, 14, 40, |_| {});
        assert!(check(&c).is_empty(), "{:?}", check(&c));
        let node = c.node_mut(1);
        let table = if commitment == 2 {
            &mut node.tree_certified
        } else {
            &mut node.certified
        };
        let (&height, claim) = table.iter_mut().next().expect("a certified height");
        let mut root = *claim.state_root.as_bytes();
        root[0] ^= 1;
        claim.state_root = sagittarius_types::Digest::new(root);
        let violations = check(&c);
        assert!(
            violations.contains(&Violation::CertificateConflict {
                height,
                commitment,
                a: 0,
                b: 1
            }),
            "{violations:?}"
        );
    }
}

/// E8.7 (D-203): on version 3 the checker also requires commitment 2
/// certificates to have formed, and both commitments at a height to name
/// one block.
#[test]
fn the_checker_requires_tree_certificates_naming_the_same_blocks() {
    let setup = Setup::exchange(&[1, 1, 1, 1], FAST, 8).at_version(&[1, 1, 1, 1], 3);
    let parts = setup.parts();
    let mut c = run_v3(&parts, 14, 40, |_| {});
    assert!(check(&c).is_empty(), "{:?}", check(&c));
    let node = c.node_mut(2);
    let (&height, claim) = node
        .tree_certified
        .iter_mut()
        .next()
        .expect("a certified height");
    let mut id = *claim.block_id.as_bytes();
    id[0] ^= 1;
    claim.block_id = sagittarius_types::BlockId::new(sagittarius_types::Digest::new(id));
    let violations = check(&c);
    assert!(
        violations.contains(&Violation::CommitmentsSplit { node: 2, height }),
        "{violations:?}"
    );
    c.node_mut(2).tree_certified.clear();
    let violations = check(&c);
    assert!(
        violations.contains(&Violation::NoTreeCertificates { node: 2 }),
        "{violations:?}"
    );
}
