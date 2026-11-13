//! E6.2: one encoding per protocol version (D-154). Version 0 and 1 chains
//! keep their bytes and still decode; version 2 adds block timestamps,
//! tagged payload entries (D-157) and the next set's hash in boundary state
//! claims (D-159), and its bytes do not decode under an older version.

use sagittarius_config::{AppExecutor, Application};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_execution::{Body, Op, Receipt};
use sagittarius_testkit::{TestNetwork, signer};
use sagittarius_types::{
    Block, COMMITMENT_LTHASH, ConsensusMsg, Digest, ENTRY_SET_CHANGE, ENTRY_TRANSACTION, Encode,
    EpochNumber, Executor, Height, ProtocolLimits, StateClaim, StateVote, Timing, Transaction,
    Wire, decode_exact_with,
};

fn exchange_v1() -> TestNetwork {
    let genesis = sagittarius_orderbook::ExchangeGenesis::devnet(
        [sagittarius_types::account_id(
            &Blake3Hasher,
            &signer(9).public_key(),
        )],
        1 << 40,
        None,
    );
    TestNetwork::with_application(
        &[1, 1, 1, 1],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(genesis),
    )
}

/// Every block of a short chain, alone and in a proposal, decodes to itself
/// under its own chain's wire, and nothing else.
fn round_trips(net: &TestNetwork) -> Vec<Vec<u8>> {
    let wire = net.wire();
    let chain = net.chain(3);
    chain
        .iter()
        .map(|b| {
            let block = b.to_block();
            let bytes = block.to_canonical_bytes();
            assert_eq!(decode_exact_with::<Block>(&bytes, &wire), Ok(block.clone()));
            let msg = ConsensusMsg::Proposal(Box::new(net.proposal(block, None)));
            let msg_bytes = msg.to_canonical_bytes();
            assert_eq!(
                decode_exact_with::<ConsensusMsg>(&msg_bytes, &wire),
                Ok(msg)
            );
            bytes
        })
        .collect()
}

#[test]
fn version_0_and_1_chains_keep_their_encoding() {
    for net in [TestNetwork::new(&[1, 1, 1, 1]), exchange_v1()] {
        let version = net.context().protocol_version();
        assert!(version < 2);
        for (bytes, block) in round_trips(&net).iter().zip(net.chain(3)) {
            assert_eq!(block.timestamp(), None);
            // No timestamp: the header is as long as before version 2.
            assert_eq!(
                block.header().to_canonical_bytes().len(),
                32 + 8 + 8 + 8 + 32 + 32 + 1 + qc_len(&block)
            );
            // The same bytes are not a version 2 block.
            let v2 = Wire::with_epochs(2, ProtocolLimits::DEFAULT, 1_000);
            assert_ne!(
                decode_exact_with::<Block>(bytes, &v2).ok(),
                Some(block.to_block()),
                "version {version}"
            );
        }
    }
}

fn qc_len(block: &sagittarius_types::ValidatedBlock) -> usize {
    block.header().justify.to_canonical_bytes().len() - 1
}

#[test]
fn version_2_blocks_carry_a_timestamp_and_need_a_version_2_decoder() {
    let net = TestNetwork::v2(&[1, 1, 1, 1]);
    for (bytes, block) in round_trips(&net).iter().zip(net.chain(3)) {
        let timestamp = block.timestamp().expect("version 2 headers are stamped");
        let header = block.header().to_canonical_bytes();
        assert_eq!(
            header.len(),
            32 + 8 + 8 + 8 + 8 + 32 + 32 + 1 + qc_len(&block)
        );
        assert_eq!(header[56..64], timestamp.get().to_be_bytes());
        let v1 = Wire::new(1, ProtocolLimits::DEFAULT);
        assert_ne!(
            decode_exact_with::<Block>(bytes, &v1).ok(),
            Some(block.to_block())
        );
    }
}

#[test]
fn boundary_state_claims_carry_the_next_set_hash() {
    let net = TestNetwork::v2(&[1, 1, 1, 1]);
    let wire = net.wire();
    let vote = |height: u64, next: Option<Digest>| {
        let claim = StateClaim {
            height: Height::new(height),
            block_id: net.genesis().genesis_id(),
            commitment: COMMITMENT_LTHASH,
            state_root: Digest::new([3; 32]),
            next_set_hash: next,
        };
        assert_eq!(
            claim.fits(&wire),
            next.is_some() == height.is_multiple_of(1_000)
        );
        let vote = StateVote::sign(
            net.signer(0),
            *net.context(),
            EpochNumber::ZERO,
            claim,
            net.id(0),
        );
        ConsensusMsg::StateVote(vote)
    };
    let hash = net.genesis().unchanged_next_set_hash(Height::new(1_000));
    assert!(hash.is_some());
    for msg in [vote(990, None), vote(1_000, hash), vote(2_000, hash)] {
        let bytes = msg.to_canonical_bytes();
        assert_eq!(decode_exact_with::<ConsensusMsg>(&bytes, &wire), Ok(msg));
        // Without the epoch length the hash is trailing bytes or missing.
        let v1 = Wire::new(1, ProtocolLimits::DEFAULT);
        let at_boundary = bytes.len() == 1 + 8 + 73 + 32 + 32 + 64;
        assert_eq!(
            decode_exact_with::<ConsensusMsg>(&bytes, &v1).is_ok(),
            !at_boundary
        );
    }
    // A boundary claim without the hash does not fit, and does not decode
    // as one.
    let short = vote(1_000, None).to_canonical_bytes();
    assert!(decode_exact_with::<ConsensusMsg>(&short, &wire).is_err());
}

#[test]
fn version_2_entries_are_tagged_and_only_transactions_execute() {
    let net = TestNetwork::v2(&[1, 1, 1, 1]);
    let context = net.context();
    let body = Body::new(vec![Op::Put {
        key: b"k".to_vec(),
        value: b"v".to_vec(),
    }])
    .to_canonical_bytes();
    let tx = Transaction::sign(&signer(9), context, 0, body).to_canonical_bytes();
    let tagged = Transaction::to_entry(&tx, context);
    assert_eq!(tagged[0], ENTRY_TRANSACTION);
    assert_eq!(Transaction::entry_body(&tagged, context), Some(&tx[..]));
    let mut set_change = vec![ENTRY_SET_CHANGE];
    set_change.extend_from_slice(&[0; 16]);
    assert_eq!(Transaction::entry_body(&set_change, context), None);
    assert_eq!(Transaction::entry_body(&[], context), None);
    // Before version 2 an entry is the transaction itself.
    let v0 = TestNetwork::new(&[1]);
    assert_eq!(Transaction::to_entry(&tx, v0.context()), tx);
    assert_eq!(Transaction::entry_body(&tx, v0.context()), Some(&tx[..]));

    // A version 2 block: the tagged transaction applies; the untagged copy,
    // the set change (executed from E6.3) and an unknown kind are malformed.
    let mut unknown = tagged.clone();
    unknown[0] = 0x02;
    let chain = net.chain_of([vec![tagged, tx, set_change, unknown]]);
    let mut exec = AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
    let result = exec.apply_committed(&chain[0]).unwrap();
    let receipts: Vec<Receipt> = result
        .receipts
        .iter()
        .map(|r| Receipt::from_bytes(r).unwrap())
        .collect();
    assert_eq!(
        receipts,
        vec![
            Receipt::Applied,
            Receipt::Malformed,
            Receipt::Malformed,
            Receipt::Malformed
        ]
    );
}

#[test]
fn a_maximal_transaction_still_fits_its_tagged_entry() {
    let net = TestNetwork::v2(&[1]);
    let limits = net.genesis().limits();
    let submission = Transaction::submission_limits(limits, net.context());
    assert_eq!(submission.max_tx_bytes, limits.max_tx_bytes - 1);
    let v1 = exchange_v1();
    assert_eq!(
        Transaction::submission_limits(v1.genesis().limits(), v1.context()),
        *v1.genesis().limits()
    );
}
