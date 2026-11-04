//! E3.4: receipts for each transaction rule, the state root, and the commit
//! cursor.

use proptest::prelude::*;
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer, Ed25519Verifier};
use sagittarius_execution::{Body, BodyLimits, ExecutionError, KvExecutor, Op, Receipt};
use sagittarius_testkit::{TestNetwork, signer};
use sagittarius_types::{
    Encode, Executor, Height, Payload, ProtocolLimits, Round, Transaction, account_id,
};

type Exec = KvExecutor<Blake3Hasher, Ed25519Verifier>;

fn executor(net: &TestNetwork) -> Exec {
    KvExecutor::new(
        Blake3Hasher,
        Ed25519Verifier,
        *net.context(),
        ProtocolLimits::DEFAULT,
        BodyLimits::DEFAULT,
    )
}

fn put(key: &str, value: &str) -> Op {
    Op::Put {
        key: key.as_bytes().to_vec(),
        value: value.as_bytes().to_vec(),
    }
}

fn tx(net: &TestNetwork, who: &Ed25519Signer, nonce: u64, ops: Vec<Op>) -> Vec<u8> {
    let body = Body::new(ops).to_canonical_bytes();
    Transaction::sign(who, net.context(), nonce, body).to_canonical_bytes()
}

fn receipts(result: &sagittarius_types::ExecutionResult) -> Vec<Receipt> {
    result
        .receipts
        .iter()
        .map(|r| Receipt::from_bytes(r).unwrap())
        .collect()
}

#[test]
fn each_rule_yields_its_receipt_in_payload_order() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let (alice, bob) = (signer(101), signer(102));
    let tampered = {
        let mut t = Transaction::sign(&alice, net.context(), 2, b"x".to_vec());
        t.body = Body::default().to_canonical_bytes();
        t.to_canonical_bytes()
    };
    let block = vec![
        tx(&net, &alice, 0, vec![put("a", "1"), put("b", "2")]),
        tx(&net, &alice, 0, vec![put("a", "9")]), // duplicate nonce
        tx(&net, &alice, 3, vec![]),              // skips 1 and 2
        tx(&net, &alice, 1, vec![Op::Delete { key: b"b".to_vec() }]),
        tampered,
        b"not a transaction".to_vec(),
        Transaction::sign(&bob, net.context(), 0, vec![9, 9]).to_canonical_bytes(),
        tx(&net, &bob, 1, vec![put("a", "bob")]),
    ];
    let chain = net.chain_of([block]);
    let mut exec = executor(&net);
    let result = exec.apply_committed(&chain[0]).unwrap();
    assert_eq!(
        receipts(&result),
        [
            Receipt::Applied,
            Receipt::StaleNonce {
                expected: 1,
                got: 0
            },
            Receipt::GappedNonce {
                expected: 1,
                got: 3
            },
            Receipt::Applied,
            Receipt::BadSignature,
            Receipt::Malformed,
            Receipt::Malformed, // signed, in sequence, body garbage: nonce advances
            Receipt::Applied,
        ]
    );
    let a = account_id(&Blake3Hasher, &alice.public_key());
    let b = account_id(&Blake3Hasher, &bob.public_key());
    assert_eq!(exec.nonce(&a), 2);
    assert_eq!(exec.nonce(&b), 2);
    assert_eq!(exec.state().get(&a, b"a"), Some(&b"1"[..]));
    assert_eq!(exec.state().get(&a, b"b"), None, "deleted");
    assert_eq!(
        exec.state().get(&b, b"a"),
        Some(&b"bob"[..]),
        "keys are per sender"
    );
    assert_eq!(exec.state().len(), 2);
}

#[test]
fn the_cursor_replays_idempotently_and_refuses_conflicts_and_gaps() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let alice = signer(101);
    let chain = net.chain_of([
        vec![tx(&net, &alice, 0, vec![put("k", "1")])],
        vec![tx(&net, &alice, 1, vec![put("k", "2")])],
        vec![],
    ]);
    let mut exec = executor(&net);
    assert_eq!(exec.applied_height(), Height::ZERO);
    assert_eq!(
        exec.apply_committed(&chain[1]),
        Err(ExecutionError::OutOfOrder {
            expected: Height::new(1),
            found: Height::new(2)
        })
    );
    let first = exec.apply_committed(&chain[0]).unwrap();
    assert_eq!(exec.apply_committed(&chain[0]), Ok(first.clone()), "replay");
    let second = exec.apply_committed(&chain[1]).unwrap();
    assert_eq!(exec.apply_committed(&chain[1]), Ok(second.clone()));
    assert_ne!(first.state_root, second.state_root);
    assert_eq!(
        exec.apply_committed(&chain[0]),
        Err(ExecutionError::OutOfOrder {
            expected: Height::new(3),
            found: Height::new(1)
        }),
        "only the last block replays"
    );
    // A different block at the applied height: finality disagrees with
    // what execution saw.
    let parent = chain[0].as_parent();
    let other = net.block(
        &parent,
        chain[1].header().justify.clone(),
        Round::new(7),
        Payload::new(vec![]),
    );
    let other = net
        .block_validator()
        .validate_block(other, &parent)
        .unwrap();
    assert_ne!(other.id(), chain[1].id());
    assert_eq!(
        exec.apply_committed(&other),
        Err(ExecutionError::Conflict {
            height: Height::new(2)
        })
    );
    // An empty block still moves the root: it commits to height and ID.
    let third = exec.apply_committed(&chain[2]).unwrap();
    assert_ne!(third.state_root, second.state_root);
    assert!(third.receipts.is_empty());
    assert_eq!(exec.applied_height(), Height::new(3));
}

/// `LtHash16` of `elements`, computed independently with `blake3`.
fn lthash(elements: &[Vec<u8>]) -> Vec<u8> {
    let mut lanes = [0u16; 1024];
    for e in elements {
        let mut h = blake3::Hasher::new_derive_key("sagittarius 2026-11-04 v0 state-element");
        h.update(e);
        let mut out = [0u8; 2048];
        h.finalize_xof().fill(&mut out);
        for (lane, pair) in lanes.iter_mut().zip(out.chunks_exact(2)) {
            *lane = lane.wrapping_add(u16::from_le_bytes([pair[0], pair[1]]));
        }
    }
    lanes.iter().flat_map(|l| l.to_le_bytes()).collect()
}

#[test]
fn the_root_commits_to_height_block_and_the_multiset_of_entries_and_nonces() {
    let net = TestNetwork::new(&[1]);
    let alice = signer(101);
    let chain = net.chain_of([
        vec![tx(&net, &alice, 0, vec![put("k", "v"), put("gone", "x")])],
        vec![tx(
            &net,
            &alice,
            1,
            vec![
                Op::Delete {
                    key: b"gone".to_vec(),
                },
                put("k", "w"),
            ],
        )],
    ]);
    let mut exec = executor(&net);
    exec.apply_committed(&chain[0]).unwrap();
    let result = exec.apply_committed(&chain[1]).unwrap();
    let a = account_id(&Blake3Hasher, &alice.public_key());
    // Rebuild the preimage independently from the documented layout: only
    // the surviving entry and the current nonce remain in the multiset.
    let mut entry = vec![0u8];
    entry.extend(a.as_bytes());
    entry.extend([0, 0, 0, 1, b'k', 0, 0, 0, 1, b'w']);
    let mut nonce = vec![1u8];
    nonce.extend(a.as_bytes());
    nonce.extend(2u64.to_be_bytes());
    let mut pre = Vec::new();
    pre.extend(2u64.to_be_bytes());
    pre.extend(chain[1].id().as_bytes());
    pre.extend(lthash(&[entry, nonce]));
    assert_eq!(
        exec.state().root_preimage(Height::new(2), &chain[1].id()),
        pre
    );
    assert_eq!(
        result.state_root,
        sagittarius_types::Hasher::digest(
            &Blake3Hasher,
            sagittarius_types::Domain::StateRoot,
            &pre
        )
    );
    assert_eq!(
        exec.state().recompute(&Blake3Hasher),
        *exec.state().accumulator()
    );
}

fn script_chain(
    net: &TestNetwork,
    script: &[Vec<(u8, u64, u8, bool)>],
) -> Vec<sagittarius_types::ValidatedBlock> {
    let signers = [signer(101), signer(102), signer(103)];
    let payloads: Vec<Vec<Vec<u8>>> = script
        .iter()
        .map(|block| {
            block
                .iter()
                .map(|&(who, nonce, key, delete)| {
                    let key = vec![b'k', key];
                    let op = if delete {
                        Op::Delete { key }
                    } else {
                        Op::Put {
                            key,
                            value: vec![who],
                        }
                    };
                    tx(net, &signers[usize::from(who)], nonce, vec![op])
                })
                .collect()
        })
        .collect();
    net.chain_of(payloads)
}

#[test]
fn a_restored_snapshot_continues_with_the_same_roots_and_bad_ones_are_refused() {
    let net = TestNetwork::new(&[1]);
    let script: Vec<Vec<(u8, u64, u8, bool)>> = (0..6u64)
        .map(|n| {
            vec![
                (0, n, 1, n % 3 == 2),
                (1, n, 2, false),
                (2, n, (n % 4) as u8, false),
            ]
        })
        .collect();
    let chain = script_chain(&net, &script);
    let mut full = executor(&net);
    assert_eq!(full.snapshot(), None);
    for block in &chain[..3] {
        full.apply_committed(block).unwrap();
    }
    let snapshot = full.snapshot().unwrap();
    assert_eq!(snapshot.height, Height::new(3));
    let bytes = snapshot.to_bytes();
    let decoded = sagittarius_types::ExecutorSnapshot::from_bytes(&bytes).unwrap();
    assert_eq!(decoded, snapshot);

    let mut resumed = executor(&net);
    resumed.restore(&decoded).unwrap();
    assert_eq!(resumed.applied_height(), Height::new(3));
    assert_eq!(resumed.state(), full.state());
    // The snapshot's own block re-applies to its root, with no receipts.
    let again = resumed.apply_committed(&chain[2]).unwrap();
    assert_eq!(again.state_root, snapshot.state_root);
    for block in &chain[3..] {
        assert_eq!(
            resumed.apply_committed(block).unwrap(),
            full.apply_committed(block).unwrap()
        );
    }

    let mut fresh = executor(&net);
    let refused = |s: &sagittarius_types::ExecutorSnapshot, fresh: &mut Exec| {
        assert!(
            matches!(fresh.restore(s), Err(ExecutionError::BadSnapshot(_))),
            "{s:?}"
        );
        assert_eq!(fresh.applied_height(), Height::ZERO, "unchanged");
    };
    let mut wrong_root = snapshot.clone();
    wrong_root.state_root = full.state_root().unwrap();
    refused(&wrong_root, &mut fresh);
    let mut wrong_block = snapshot.clone();
    wrong_block.block_id = chain[1].id();
    refused(&wrong_block, &mut fresh);
    let mut wrong_height = snapshot.clone();
    wrong_height.height = Height::new(4);
    refused(&wrong_height, &mut fresh);
    for at in [0, 5, snapshot.state.len() - 1] {
        let mut flipped = snapshot.clone();
        flipped.state[at] ^= 1;
        refused(&flipped, &mut fresh);
    }
    let mut truncated = snapshot.clone();
    truncated.state.pop();
    refused(&truncated, &mut fresh);
    let mut trailing = snapshot.clone();
    trailing.state.push(0);
    refused(&trailing, &mut fresh);
    assert!(sagittarius_types::ExecutorSnapshot::from_bytes(&bytes[..71]).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Two executors fed the same chain agree on every root and receipt;
    /// executing from scratch equals executing with replays interleaved.
    #[test]
    fn execution_is_deterministic_under_replay(
        script in prop::collection::vec(
            prop::collection::vec((0u8..3, 0u64..4, 0u8..4, any::<bool>()), 0..5),
            1..6,
        )
    ) {
        let net = TestNetwork::new(&[1]);
        let chain = script_chain(&net, &script);
        let (mut a, mut b) = (executor(&net), executor(&net));
        for block in &chain {
            let ra = a.apply_committed(block).unwrap();
            prop_assert_eq!(b.apply_committed(block).unwrap(), ra.clone());
            prop_assert_eq!(b.apply_committed(block).unwrap(), ra.clone());
            prop_assert_eq!(ra.receipts.len(), block.payload().transactions().len());
        }
        prop_assert_eq!(a.state(), b.state());
        // D-99: the incremental accumulator equals the one recomputed from
        // the contents, and a snapshot restores to the same state.
        prop_assert_eq!(&a.state().recompute(&Blake3Hasher), a.state().accumulator());
        if let Some(snapshot) = a.snapshot() {
            let mut c = executor(&net);
            c.restore(&snapshot).unwrap();
            prop_assert_eq!(c.state(), a.state());
        }
    }
}
