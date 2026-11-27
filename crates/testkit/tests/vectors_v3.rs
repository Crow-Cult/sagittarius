//! Recomputes `vectors/v3.txt`, which the independent Python generator
//! (`build_v3` in `tools/vectors/gen.py`) writes for protocol version 3
//! (D-203): the genesis, commitment 2 state votes and certificate, and a
//! snapshot response carrying the commitment 2 certificate.

use sagittarius_config::Application;
use sagittarius_crypto::Ed25519Verifier;
use sagittarius_orderbook::{Asset, AssetId, ExchangeGenesis, GenesisBalance, Market, MarketId};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    AccountId, BlockId, COMMITMENT_LTHASH, COMMITMENT_TREE, ConsensusMsg, Digest, Encode,
    EpochNumber, Height, ProtocolLimits, RequestId, Round, SnapshotOffer, SnapshotResponse,
    StateCertificate, StateClaim, StateStatement, StateVote, Timing, Wire, decode_exact_with,
};

const VECTORS: &str = include_str!("vectors/v3.txt");

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn account(byte: u8) -> AccountId {
    AccountId::new(Digest::new([byte; 32]))
}

/// `scenario_exchange_genesis` in `gen.py`.
fn exchange() -> ExchangeGenesis {
    ExchangeGenesis {
        assets: vec![
            Asset {
                id: AssetId(0),
                symbol: b"BTC".to_vec(),
                decimals: 8,
            },
            Asset {
                id: AssetId(1),
                symbol: b"USDC".to_vec(),
                decimals: 6,
            },
        ],
        markets: vec![Market {
            id: MarketId(0),
            base: AssetId(0),
            quote: AssetId(1),
            lot_size: 10_000,
            tick_value: 1,
            min_lots: 1,
            maker_fee_bps: 10,
            taker_fee_bps: 20,
        }],
        balances: vec![
            GenesisBalance {
                account: account(0x0A),
                asset: AssetId(0),
                amount: 1_000_000,
            },
            GenesisBalance {
                account: account(0x0B),
                asset: AssetId(1),
                amount: 100_000_000,
            },
        ],
        fee_account: account(0x0F),
        faucet: None,
        bonding: None,
    }
}

fn network() -> TestNetwork {
    TestNetwork::with_version(
        &[1, 2, 3, 4],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(exchange()),
        Some(3),
    )
}

/// Follows `build_v3` step for step.
fn compute(net: &TestNetwork) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut emit = |name: &str, value: &[u8]| out.push((name.to_owned(), value.to_vec()));
    let genesis = net.genesis();
    let context = *net.context();
    let wire = net.wire();
    assert!(context.is_v3());
    emit("genesis_config", &genesis.config().to_bytes());
    emit("chain_id", genesis.chain_id().as_bytes());
    emit("context", &context.to_canonical_bytes());

    let block = BlockId::new(Digest::new([0x44; 32]));
    let claim = |height: u64, commitment: u8, root: u8| StateClaim {
        height: Height::new(height),
        block_id: block,
        commitment,
        state_root: Digest::new([root; 32]),
        next_set_hash: genesis.unchanged_next_set_hash(Height::new(height)),
    };
    for height in [990, 1_000] {
        let c = claim(height, COMMITMENT_TREE, 0x55);
        assert!(c.fits(&wire));
        let statement = StateStatement {
            context,
            epoch: EpochNumber::ZERO,
            claim: c,
        };
        let vote = ConsensusMsg::StateVote(StateVote::sign(
            net.signer(0),
            context,
            EpochNumber::ZERO,
            c,
            net.id(0),
        ));
        let bytes = vote.to_canonical_bytes();
        assert_eq!(decode_exact_with::<ConsensusMsg>(&bytes, &wire), Ok(vote));
        emit(
            &format!("tree_statement_{height}"),
            &statement.to_canonical_bytes(),
        );
        emit(&format!("msg_tree_vote_{height}"), &bytes);
    }

    let certs = genesis.cert_verifier(&Ed25519Verifier);
    let certificate = |c: StateClaim| -> StateCertificate {
        let votes: Vec<_> = (0..net.len())
            .map(|i| {
                certs
                    .verify_state_vote(&StateVote::sign(
                        net.signer(i),
                        context,
                        EpochNumber::ZERO,
                        c,
                        net.id(i),
                    ))
                    .unwrap()
            })
            .collect();
        certs.assemble_state_cert(&votes).unwrap().cert().clone()
    };
    let lthash = certificate(claim(1_000, COMMITMENT_LTHASH, 0x33));
    let tree = certificate(claim(1_000, COMMITMENT_TREE, 0x55));
    emit("tree_certificate_1000", &tree.to_canonical_bytes());
    let response = ConsensusMsg::SnapshotResponse(SnapshotResponse {
        request_id: RequestId::new(6),
        offer: Some(Box::new(SnapshotOffer {
            certificate: lthash,
            snapshot: b"snapshot".to_vec(),
            blocks: Vec::new(),
            tip_qc: net.full_qc(Round::new(1), block),
            epochs: Some(Vec::new()),
            tree_certificate: Some(tree),
        })),
    });
    let bytes = response.to_canonical_bytes();
    assert_eq!(
        decode_exact_with::<ConsensusMsg>(&bytes, &wire),
        Ok(response)
    );
    // Version 2 has no such field: the certificate is trailing there.
    assert!(
        decode_exact_with::<ConsensusMsg>(
            &bytes,
            &Wire::with_epochs(2, ProtocolLimits::DEFAULT, 1_000)
        )
        .is_err()
    );
    emit("msg_snapshot_response_v3", &bytes);
    out
}

fn vectors() -> Vec<(&'static str, &'static str)> {
    VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| l.split_once(' ').expect("`name hex` line"))
        .collect()
}

#[test]
fn rust_matches_independent_python_v3_vectors() {
    let want = vectors();
    let got = compute(&network());
    assert_eq!(
        got.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        want.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        "vector names and order"
    );
    for ((name, value), (_, hex_want)) in got.iter().zip(&want) {
        assert_eq!(&hex(value), hex_want, "vector {name}");
    }
}

/// One encoding per value for the version 3 messages, the genesis and the
/// certificate: every single-byte change decodes to nothing or re-encodes
/// to the changed bytes, and an appended byte is refused.
#[test]
fn every_v3_golden_encoding_is_the_only_encoding_of_its_value() {
    let wire = network().wire();
    let mut checked = 0;
    for (name, value) in vectors() {
        let bytes = unhex(value);
        let reencode = |b: &[u8]| -> Option<Vec<u8>> {
            match name {
                n if n.starts_with("msg_") => decode_exact_with::<ConsensusMsg>(b, &wire)
                    .ok()
                    .map(|m| m.to_canonical_bytes()),
                "genesis_config" => sagittarius_config::GenesisConfig::from_bytes(b)
                    .ok()
                    .map(|g| g.to_bytes()),
                "tree_certificate_1000" => decode_exact_with::<StateCertificate>(b, &wire)
                    .ok()
                    .map(|c| c.to_canonical_bytes()),
                _ => None,
            }
        };
        if reencode(&bytes).is_none() {
            continue;
        }
        assert_eq!(reencode(&bytes).as_deref(), Some(&bytes[..]), "{name}");
        for i in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[i] ^= 0x01;
            if let Some(again) = reencode(&changed) {
                assert_eq!(again, changed, "{name}: byte {i}");
            }
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(reencode(&longer).is_none(), "{name}: an appended byte");
        checked += 1;
    }
    // The genesis, two votes, the certificate and the snapshot response.
    assert_eq!(checked, 5);
}
