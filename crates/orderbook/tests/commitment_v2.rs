//! Recomputes `vectors/commitment_v2.txt`, which the independent Python
//! reference (`build_commitment_v2` in `tools/vectors/gen.py`) writes from
//! `docs/orderbook.md`, "Commitment version 2" (D-202): every key, path,
//! leaf, root and proof from the Rust tree, the proofs that must fail
//! refused by the Rust verifier, and the version 2 statement signed.

use sagittarius_crypto::{Blake3Hasher, Ed25519Signer};
use sagittarius_execution::tree::{self, ProofError, StateProof, StateTree};
use sagittarius_orderbook::{AssetId, MarketId, OrderId, Side, element};
use sagittarius_types::{
    AccountId, BlockId, ChainId, Decode, DecodeLimits, Digest, Domain, Encode, EpochNumber, Height,
    ProtocolContext, Reader, StateClaim, StateStatement, decode_exact,
};

const VECTORS: &str = include_str!("vectors/commitment_v2.txt");
const H: Blake3Hasher = Blake3Hasher;
const BTC: AssetId = AssetId(0);
const USDC: AssetId = AssetId(1);

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn account(bytes: [u8; 32]) -> AccountId {
    AccountId::new(Digest::new(bytes))
}

/// `i` as 32 big-endian bytes, as `account(i)` in the generator.
fn numbered(i: u32) -> AccountId {
    let mut bytes = [0u8; 32];
    bytes[28..].copy_from_slice(&i.to_be_bytes());
    account(bytes)
}

#[allow(clippy::too_many_arguments)]
fn order(
    market: u32,
    height: u64,
    tx: u32,
    action: u16,
    owner: &AccountId,
    side: Side,
    price: u64,
    remaining: u64,
) -> Vec<u8> {
    element::order(
        MarketId(market),
        OrderId::new(height, tx, action),
        owner,
        side,
        price,
        remaining,
    )
}

fn key(e: &[u8]) -> &[u8] {
    element::key(e).expect("a state element")
}

fn tree_of(elements: &[Vec<u8>]) -> StateTree {
    StateTree::build(&H, elements.iter().map(|e| (key(e), e.as_slice())))
}

fn bit(path: &Digest, i: usize) -> bool {
    (path.as_bytes()[i / 8] >> (7 - i % 8)) & 1 == 1
}

/// Follows `build_commitment_v2` in `gen.py` step for step.
#[allow(clippy::too_many_lines)]
fn compute() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut emit = |name: &str, value: Vec<u8>| out.push((name.to_owned(), value));
    let (a, b) = (account([0x0A; 32]), account([0x0B; 32]));

    let examples = [
        ("nonce", element::nonce(&a, 1)),
        ("balance", element::balance(&a, BTC, 970_000, 0)),
        ("supply", element::supply(BTC, 1_000_000)),
        ("order", order(0, 1, 2, 0, &b, Side::Bid, 6_520_000, 1)),
    ];
    emit(
        "cv2_empty_root",
        StateTree::new().root().as_bytes().to_vec(),
    );
    for (kind, e) in &examples {
        let path = tree::path(&H, key(e));
        emit(&format!("cv2_key_{kind}"), key(e).to_vec());
        emit(&format!("cv2_path_{kind}"), path.as_bytes().to_vec());
        emit(
            &format!("cv2_leaf_{kind}"),
            tree::leaf(&H, &path, e).as_bytes().to_vec(),
        );
    }
    let nonce_a = examples[0].1.clone();
    let order_b = examples[3].1.clone();
    emit(
        "cv2_root_single",
        tree_of(std::slice::from_ref(&nonce_a))
            .root()
            .as_bytes()
            .to_vec(),
    );

    // Two accounts of the first 300 whose USDC balance paths share the most
    // leading bits; ties go to the first pair.
    let paths: Vec<Digest> = (0..300)
        .map(|i| tree::path(&H, key(&element::balance(&numbered(i), USDC, 1, 0))))
        .collect();
    let shared = |x: &Digest, y: &Digest| (0..256).take_while(|&n| bit(x, n) == bit(y, n)).count();
    let mut best = (0, 0, 0);
    for i in 0..300 {
        for j in i + 1..300 {
            let n = shared(&paths[i], &paths[j]);
            if n > best.0 {
                best = (n, i, j);
            }
        }
    }
    let (prefix, deep_i, deep_j) = best;
    let deep_a = element::balance(
        &numbered(u32::try_from(deep_i).unwrap()),
        USDC,
        250_000_000,
        0,
    );
    let deep_b = element::balance(
        &numbered(u32::try_from(deep_j).unwrap()),
        USDC,
        125_000_000,
        5_000_000,
    );
    emit(
        "cv2_deep_prefix",
        u16::try_from(prefix).unwrap().to_be_bytes().to_vec(),
    );

    let state = vec![
        element::nonce(&a, 1),
        element::nonce(&b, 1),
        element::balance(&a, BTC, 970_000, 0),
        element::balance(&a, USDC, 19_520_000, 0),
        element::balance(&b, BTC, 30_000, 0),
        element::balance(&b, USDC, 80_440_000, 6_520_000),
        element::supply(BTC, 1_000_000),
        element::supply(USDC, 100_000_000),
        order_b.clone(),
        deep_a.clone(),
        deep_b,
    ];
    let mut tree = tree_of(&state);
    let root = tree.root();
    let in_path_order: Vec<Vec<u8>> = tree.elements().iter().map(|e| e.to_vec()).collect();
    emit("cv2_state", in_path_order.to_canonical_bytes());
    emit("cv2_root", root.as_bytes().to_vec());
    let mut reversed = state.clone();
    reversed.reverse();
    assert_eq!(tree_of(&reversed).root(), root);

    let proof_vectors = |emit: &mut dyn FnMut(&str, Vec<u8>),
                         name: &str,
                         k: &[u8],
                         expect: Option<&[u8]>|
     -> StateProof {
        let proof = tree.prove(&H, k);
        assert_eq!(
            tree::verify(&H, &root, k, &proof, element::key),
            Ok(expect),
            "{name}"
        );
        emit(&format!("cv2_{name}_key"), k.to_vec());
        emit(&format!("cv2_{name}_proof"), proof.to_canonical_bytes());
        proof
    };
    proof_vectors(&mut emit, "member_order", key(&order_b), Some(&order_b));
    let deep = proof_vectors(&mut emit, "member_deep", key(&deep_a), Some(&deep_a));
    assert!(deep.siblings.len() > prefix);

    let absent_ending = |want_empty: bool| -> Vec<u8> {
        (0x100..0x10000)
            .map(|i| key(&element::balance(&numbered(i), BTC, 1, 0)).to_vec())
            .find(|k| tree.prove(&H, k).terminal.is_none() == want_empty)
            .expect("such a key")
    };
    proof_vectors(&mut emit, "absent_empty", &absent_ending(true), None);
    let other = proof_vectors(&mut emit, "absent_leaf", &absent_ending(false), None);
    assert!(other.terminal.is_some());

    // Proofs that must fail.
    let order_key = key(&order_b).to_vec();
    let honest = tree.prove(&H, &order_key);
    let mut flipped = honest.clone();
    let mut first = *flipped.siblings[0].as_bytes();
    first[0] ^= 1;
    flipped.siblings[0] = Digest::new(first);
    let changed = StateProof {
        siblings: honest.siblings.clone(),
        terminal: Some(order(0, 1, 2, 0, &b, Side::Bid, 6_520_000, 2)),
    };
    let off_key = absent_ending(true);
    let off_path = StateProof {
        siblings: tree.prove(&H, &off_key).siblings,
        terminal: Some(deep_a.clone()),
    };
    for (name, k, proof, why) in [
        (
            "invalid_sibling",
            &order_key,
            flipped,
            ProofError::WrongRoot,
        ),
        ("invalid_value", &order_key, changed, ProofError::WrongRoot),
        ("invalid_off_path", &off_key, off_path, ProofError::OffPath),
    ] {
        assert_eq!(
            tree::verify(&H, &root, k, &proof, element::key),
            Err(why),
            "{name}"
        );
        emit(&format!("cv2_{name}_key"), k.clone());
        emit(&format!("cv2_{name}_proof"), proof.to_canonical_bytes());
    }

    // One block later, applied as a block's changes are.
    let removed_balance = element::balance(&a, BTC, 970_000, 0);
    let new_balance = element::balance(&a, BTC, 960_000, 10_000);
    let new_order = order(0, 2, 0, 0, &a, Side::Ask, 6_530_000, 1);
    let kept = tree.clone();
    tree.apply(
        &H,
        [
            (key(&removed_balance), Some(new_balance.as_slice())),
            (key(&order_b), None),
            (key(&new_order), Some(new_order.as_slice())),
        ],
    );
    let mut after: Vec<Vec<u8>> = state
        .iter()
        .filter(|e| **e != removed_balance && **e != order_b)
        .cloned()
        .collect();
    after.extend([new_balance, new_order]);
    assert_eq!(tree.root(), tree_of(&after).root());
    assert_eq!(kept.root(), root);
    emit("cv2_root_after", tree.root().as_bytes().to_vec());

    // The version 2 statement (protocol version 3, D-203).
    let statement = StateStatement {
        context: ProtocolContext::new(ChainId::new(Digest::new([0x33; 32])), 3),
        epoch: EpochNumber::ZERO,
        claim: StateClaim {
            height: Height::new(10),
            block_id: BlockId::new(Digest::new([0x44; 32])),
            commitment: 2,
            state_root: root,
            next_set_hash: None,
        },
    };
    let bytes = statement.to_canonical_bytes();
    let signer = Ed25519Signer::from_seed([1; 32]);
    emit("cv2_statement", bytes.clone());
    emit(
        "cv2_statement_digest",
        sagittarius_crypto::digest(Domain::StateSignature, &bytes)
            .as_bytes()
            .to_vec(),
    );
    let mut signature = signer.public_key().as_bytes().to_vec();
    signature.extend_from_slice(signer.sign(Domain::StateSignature, &bytes).as_bytes());
    emit("cv2_statement_signature", signature);
    out
}

fn vectors() -> Vec<(&'static str, &'static str)> {
    VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| l.split_once(' ').expect("name and value"))
        .collect()
}

#[test]
fn rust_matches_the_independent_reference() {
    let want = vectors();
    let got = compute();
    assert_eq!(
        got.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        want.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        "the same vectors in the same order"
    );
    for ((name, value), (_, hex_want)) in got.iter().zip(&want) {
        assert_eq!(&hex(value), hex_want, "{name}");
    }
}

#[test]
fn every_proof_vector_decodes_and_reencodes() {
    let limits = DecodeLimits::new(u32::MAX, u32::MAX);
    for (name, value) in vectors() {
        if !name.ends_with("_proof") {
            continue;
        }
        let bytes: Vec<u8> = (0..value.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
            .collect();
        let proof: StateProof = decode_exact(&bytes, limits).expect(name);
        assert_eq!(proof.to_canonical_bytes(), bytes, "{name}");
        let mut reader = Reader::new(&bytes, limits);
        assert!(StateProof::decode(&mut reader).is_ok());
    }
}
