//! D-60, D-66, D-67: committed-range sync in the reducer. A node far behind
//! asks for committed ranges; a valid range with its commit proof commits
//! through the ordinary C1 check; anything else commits nothing and stops
//! range sync until a higher proposal arrives.

mod harness;
mod solo;

use harness::Leaders;
use sagittarius_consensus::{Effect, Input};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    ConsensusMsg, FetchId, Height, RequestId, SyncKind, SyncRequest, SyncResponse, ValidatedBlock,
};
use solo::{Solo, follower};

fn range_fetches(effects: &[Effect]) -> Vec<(FetchId, Height, u32)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::FetchCommitted {
                fetch,
                from_height,
                max,
            } => Some((*fetch, *from_height, *max)),
            _ => None,
        })
        .collect()
}

fn committed_blocks(effects: &[Effect]) -> Vec<ValidatedBlock> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::PersistFinality { record, .. } => Some(record.blocks.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// Blocks `from..=tip` (1-based heights) plus the tip's child, with the
/// child's QC: what storage serves (D-66).
fn range(net: &TestNetwork, chain: &[ValidatedBlock], from: usize, tip: usize) -> SyncResponse {
    let mut blocks: Vec<_> = chain[from - 1..tip]
        .iter()
        .map(ValidatedBlock::to_block)
        .collect();
    let child = &chain[tip];
    blocks.push(child.to_block());
    SyncResponse {
        request_id: RequestId::new(0),
        blocks,
        tip_qc: Some(net.full_qc(child.round(), child.id())),
        certificates: Vec::new(),
    }
}

fn respond(solo: &mut Solo<'_>, fetch: FetchId, mut response: SyncResponse) -> Vec<Effect> {
    response.request_id = RequestId::new(fetch.get());
    solo.deliver(ConsensusMsg::SyncResponse(response))
}

#[test]
fn a_far_proposal_starts_range_sync_and_ranges_commit_until_caught_up() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(200);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    let max = net.genesis().limits().max_sync_blocks;

    // Within half a window: ancestor fetching, no range sync.
    let near = solo.propose(&chain[30]);
    assert!(range_fetches(&near).is_empty());

    let effects = solo.propose(&chain[199]);
    let [(fetch, from, m)] = range_fetches(&effects)[..] else {
        panic!("{effects:?}");
    };
    assert_eq!((from, m), (Height::new(1), max));
    // One range at a time: another far proposal does not add a second.
    assert!(range_fetches(&solo.propose(&chain[198])).is_empty());

    // Heights 1..=63 and child 64: 63 blocks commit, and the next range
    // starts right above them.
    let effects = respond(&mut solo, fetch, range(&net, &chain, 1, 63));
    let committed = committed_blocks(&effects);
    assert_eq!(committed.len(), 63);
    assert_eq!(committed[62].id(), chain[62].id());
    let [(second, from, _)] = range_fetches(&effects)[..] else {
        panic!("{effects:?}");
    };
    assert_ne!(
        second, fetch,
        "a new fetch, so the runtime asks another peer"
    );
    assert_eq!(from, Height::new(64));

    // A late answer to the old fetch is just an unknown response.
    let stale = respond(&mut solo, fetch, range(&net, &chain, 64, 100));
    assert!(committed_blocks(&stale).is_empty());

    let mut fetch = second;
    let mut tip = 63;
    while let [(f, from, _)] = range_fetches(&{
        let next_tip = (tip + 63).min(198);
        let effects = respond(&mut solo, fetch, range(&net, &chain, tip + 1, next_tip));
        assert_eq!(committed_blocks(&effects).len(), next_tip - tip);
        tip = next_tip;
        effects
    })[..]
    {
        assert_eq!(from.get(), tip as u64 + 1);
        fetch = f;
    }
    // Within half a window of the newest proposal (height 200), range sync
    // stops and ordinary ancestor sync takes over.
    assert!(200 - tip <= max as usize / 2);
    solo.persist_finality();
    assert_eq!(solo.state.committed().height.get(), tip as u64);
}

#[test]
fn a_range_without_a_valid_proof_commits_nothing_and_stops() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(120);
    let start = || {
        let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
        let effects = solo.propose(&chain[119]);
        let [(fetch, ..)] = range_fetches(&effects)[..] else {
            panic!("{effects:?}");
        };
        (solo, fetch)
    };

    let mut no_qc = range(&net, &chain, 1, 10);
    no_qc.tip_qc = None;
    // Blocks that do not start at the finalized tip.
    let gap = range(&net, &chain, 5, 10);
    // A QC that does not certify the last block served.
    let mut forged = range(&net, &chain, 1, 10);
    if let Some(qc) = forged.tip_qc.as_mut() {
        qc.block_id = chain[3].id();
    }
    for (name, response) in [("no_qc", no_qc.clone()), ("gap", gap), ("forged", forged)] {
        let (mut solo, fetch) = start();
        let effects = respond(&mut solo, fetch, response);
        assert!(committed_blocks(&effects).is_empty(), "{name}: {effects:?}");
        assert!(
            range_fetches(&effects).is_empty(),
            "{name}: no progress, so range sync stops"
        );
    }

    let (mut solo, fetch) = start();
    respond(&mut solo, fetch, no_qc);
    // A higher proposal restarts it.
    let effects = solo.propose(&chain[119]);
    assert!(range_fetches(&effects).is_empty(), "not higher than before");
    let chain = net.chain(121);
    let effects = solo.propose(&chain[120]);
    let [(fetch, from, _)] = range_fetches(&effects)[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(from, Height::new(1));
    // Without the separate child, the last block's QC still proves its
    // parent final: every link is a verified certificate, so C1 applies.
    let mut shorter = range(&net, &chain, 1, 10);
    shorter.blocks.pop();
    shorter.tip_qc = Some(net.full_qc(chain[9].round(), chain[9].id()));
    let effects = respond(&mut solo, fetch, shorter);
    assert_eq!(committed_blocks(&effects).len(), 9);
}

#[test]
fn a_failed_range_fetch_is_retried_with_a_new_fetch() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let chain = net.chain(100);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    let effects = solo.propose(&chain[99]);
    let [(fetch, ..)] = range_fetches(&effects)[..] else {
        panic!("{effects:?}");
    };
    let effects = solo.input(Input::FetchFailed(fetch));
    let [(retry, from, _)] = range_fetches(&effects)[..] else {
        panic!("{effects:?}");
    };
    assert_ne!(retry, fetch);
    assert_eq!(from, Height::new(1));
    // An unrelated failure changes nothing.
    assert!(range_fetches(&solo.input(Input::FetchFailed(fetch))).is_empty());
}

#[test]
fn committed_range_requests_go_to_storage() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    let request = SyncRequest {
        request_id: RequestId::new(3),
        kind: SyncKind::Committed {
            from_height: Height::new(1),
            max: 64,
        },
    };
    let effects = solo.deliver(ConsensusMsg::SyncRequest(request));
    assert!(
        matches!(&effects[..], [Effect::ServeCommitted { request: r, .. }] if *r == request),
        "{effects:?}"
    );
}

/// D-76: an ancestors answer stops before it would pass the byte cap.
#[test]
fn sync_answers_fit_under_the_byte_cap() {
    use sagittarius_types::Encode;
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let validator = net.block_validator();
    let leaders = Leaders(&net);
    let limits = *net.genesis().limits();
    // Five blocks of nearly 4 MiB each: 20 MiB, over the 16 MiB cap.
    let entry = vec![7u8; usize::try_from(limits.max_tx_bytes).unwrap() - 64];
    let per_block = usize::try_from(limits.max_payload_bytes / limits.max_tx_bytes).unwrap();
    let chain = net.chain_of((0..5).map(|_| vec![entry.clone(); per_block]));
    let mut solo = Solo::new(&net, &validator, &leaders, follower(&net));
    for block in &chain {
        solo.propose(block);
    }
    let effects = solo.deliver(ConsensusMsg::SyncRequest(SyncRequest {
        request_id: RequestId::new(1),
        kind: SyncKind::Ancestors {
            block_id: chain[4].id(),
            max: 5,
        },
    }));
    let response = effects
        .iter()
        .find_map(|e| match e {
            Effect::Send {
                msg: ConsensusMsg::SyncResponse(r),
                ..
            } => Some(r.clone()),
            _ => None,
        })
        .expect("an answer");
    // Newest first, as many whole blocks as fit.
    let cap = limits.max_sync_response_bytes();
    let sizes: Vec<u64> = chain
        .iter()
        .rev()
        .map(|b| b.to_block().to_canonical_bytes().len() as u64)
        .collect();
    let fit = (1..=sizes.len())
        .take_while(|&k| sizes[..k].iter().sum::<u64>() <= cap)
        .last()
        .unwrap();
    assert!(fit < 5, "the cap binds");
    assert_eq!(response.blocks.len(), fit);
    let size = ConsensusMsg::SyncResponse(response)
        .to_canonical_bytes()
        .len() as u64;
    assert!(size <= limits.max_sync_response_bytes(), "{size}");
}
