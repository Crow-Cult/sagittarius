//! Frames (D-76): `u32` big-endian length, then one canonical
//! `ConsensusMsg`. The first body byte is the message tag, and each tag has
//! a cap derived from the genesis limits, checked before the body is
//! buffered. A frame that breaks its cap or does not decode exactly is a
//! protocol error, and the connection is dropped.

use std::fmt;

use sagittarius_types::{
    ConsensusMsg, DecodeError, Encode, MAX_EPOCH_LINKS, MAX_SNAPSHOT_BYTES, MAX_VALIDATORS,
    ProtocolLimits, Wire, decode_exact_with,
};

/// Largest TC: epoch, view, bitmap, proof tag, one signature per validator.
const MAX_TC_BYTES: u64 = ProtocolLimits::MAX_QC_BYTES - 32;
/// A state claim, with the next set's hash at a boundary height (D-152).
const STATE_CLAIM_BYTES: u64 = 8 + 32 + 1 + 32 + 32;
/// Largest state certificate: a QC with the claim in place of view and block.
const MAX_STATE_CERT_BYTES: u64 = ProtocolLimits::MAX_QC_BYTES - 8 - 32 + STATE_CLAIM_BYTES;

/// Largest epoch link (D-171): a boundary certificate and a full set of
/// entries (ID, key, power).
const MAX_EPOCH_LINK_BYTES: u64 = MAX_STATE_CERT_BYTES + 4 + MAX_VALIDATORS as u64 * (32 + 32 + 8);

/// Per-kind caps on a frame body, from genesis limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameLimits {
    caps: [u64; 13],
    wire: Wire,
}

impl FrameLimits {
    pub fn new(wire: Wire) -> Self {
        let limits = wire.limits;
        let qc = ProtocolLimits::MAX_QC_BYTES;
        let caps = [
            // Proposal: block, optional entry TC, signature.
            1 + limits.max_block_bytes() + 1 + MAX_TC_BYTES + 64,
            // Vote: epoch, view, block ID, voter, signature.
            1 + 8 + 8 + 32 + 32 + 64,
            // TimeoutMsg (D-69): timeout plus a parent certificate.
            1 + (8 + 8 + 32 + 64) + 1 + qc,
            // TimeoutCertificate.
            1 + MAX_TC_BYTES,
            // NewView: view and a parent certificate.
            1 + 8 + 1 + qc,
            // SyncRequest: ID, kind tag, then the larger body.
            1 + 8 + 1 + 32 + 4,
            // SyncResponse (D-76).
            1 + limits.max_sync_response_bytes(),
            // Transactions (D-87): a payload at its limits.
            1 + 4 + 4 * u64::from(limits.max_block_txs) + u64::from(limits.max_payload_bytes),
            // StateVote (D-127): epoch, claim, voter, signature.
            1 + 8 + STATE_CLAIM_BYTES + 32 + 64,
            // SnapshotRequest (D-130): ID, height, and from version 2 the
            // asker's epoch (D-171).
            1 + 8 + 8 + 8,
            // SnapshotResponse (D-130): a certificate, a snapshot, a
            // committed range, and from version 2 epoch links (D-171).
            1 + 8
                + 1
                + MAX_STATE_CERT_BYTES
                + 4
                + MAX_SNAPSHOT_BYTES
                + limits.max_sync_response_bytes()
                + 4
                + MAX_EPOCH_LINKS as u64 * MAX_EPOCH_LINK_BYTES,
            // SetChange (D-173, version 2): next epoch, the set, signers,
            // one signature per signer.
            1 + 8 + 4 + MAX_VALIDATORS as u64 * (32 + 32 + 8) + 16 + 4 + MAX_VALIDATORS as u64 * 64,
            // Entries (D-214, version 4): wallet actions and agent
            // transactions, a payload at its limits, as Transactions.
            1 + 4 + 4 * u64::from(limits.max_block_txs) + u64::from(limits.max_payload_bytes),
        ];
        Self { caps, wire }
    }

    /// The cap for a body starting with `tag`, or `None` for an unknown tag.
    pub fn cap(&self, tag: u8) -> Option<u64> {
        self.caps.get(usize::from(tag)).copied()
    }

    /// The largest cap of any kind.
    pub fn max(&self) -> u64 {
        self.caps.iter().copied().max().unwrap_or(0)
    }

    pub fn protocol(&self) -> &ProtocolLimits {
        &self.wire.limits
    }

    pub fn wire(&self) -> &Wire {
        &self.wire
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    Empty,
    UnknownTag(u8),
    TooLarge { tag: u8, len: u64, cap: u64 },
    Decode(DecodeError),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "empty frame"),
            Self::UnknownTag(t) => write!(f, "unknown message tag {t}"),
            Self::TooLarge { tag, len, cap } => {
                write!(f, "frame of {len} bytes for tag {tag} exceeds {cap}")
            }
            Self::Decode(e) => write!(f, "undecodable frame: {e}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// `len ‖ body` for one message.
pub fn encode(msg: &ConsensusMsg) -> Vec<u8> {
    let body = msg.to_canonical_bytes();
    let len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(body.len() + 4);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&body);
    out
}

/// Reassembles frames from a byte stream, enforcing the caps as soon as the
/// length and tag are known.
#[derive(Debug)]
pub struct Decoder {
    limits: FrameLimits,
    buf: Vec<u8>,
}

impl Decoder {
    pub fn new(limits: FrameLimits) -> Self {
        Self {
            limits,
            buf: Vec::new(),
        }
    }

    /// Appends received bytes.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Bytes buffered but not yet returned as frames.
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// The next complete message, `Ok(None)` if more bytes are needed.
    pub fn next_frame(&mut self) -> Result<Option<ConsensusMsg>, FrameError> {
        if self.buf.len() < 4 {
            return Ok(None);
        }
        let len = u64::from(u32::from_be_bytes([
            self.buf[0],
            self.buf[1],
            self.buf[2],
            self.buf[3],
        ]));
        if len == 0 {
            return Err(FrameError::Empty);
        }
        if self.buf.len() < 5 {
            return Ok(None);
        }
        let tag = self.buf[4];
        let cap = self.limits.cap(tag).ok_or(FrameError::UnknownTag(tag))?;
        if len > cap {
            return Err(FrameError::TooLarge { tag, len, cap });
        }
        let end = 4 + usize::try_from(len).unwrap_or(usize::MAX);
        if self.buf.len() < end {
            return Ok(None);
        }
        let msg = decode_exact_with::<ConsensusMsg>(&self.buf[4..end], self.limits.wire())
            .map_err(FrameError::Decode)?;
        self.buf.drain(..end);
        Ok(Some(msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::TestNetwork;
    use sagittarius_types::{
        ConsensusMsg, ParentCertificate, Payload, RequestId, Round, SyncKind, SyncRequest,
        SyncResponse, TimeoutMsg, ValidatedBlock,
    };

    fn messages(net: &TestNetwork) -> Vec<ConsensusMsg> {
        let chain = net.chain(3);
        let qc = net.full_qc(chain[1].round(), chain[1].id());
        let block = net.block(
            &chain[2].as_parent(),
            ParentCertificate::Quorum(net.full_qc(chain[2].round(), chain[2].id())),
            Round::new(5),
            Payload::new(vec![vec![1; 100]]),
        );
        vec![
            ConsensusMsg::Proposal(Box::new(
                net.proposal(block, Some(net.full_tc(Round::new(4)))),
            )),
            ConsensusMsg::Vote(net.vote(0, Round::new(1), chain[0].id())),
            ConsensusMsg::Timeout(TimeoutMsg {
                timeout: net.timeout(1, Round::new(4)),
                high_qc: ParentCertificate::Quorum(qc.clone()),
            }),
            ConsensusMsg::TimeoutCertificate(net.full_tc(Round::new(4))),
            ConsensusMsg::NewView(sagittarius_types::NewView {
                view: Round::new(5),
                high_qc: ParentCertificate::Quorum(qc.clone()),
            }),
            ConsensusMsg::SyncRequest(SyncRequest {
                request_id: RequestId::new(3),
                kind: SyncKind::Ancestors {
                    block_id: chain[2].id(),
                    max: 64,
                },
            }),
            ConsensusMsg::SyncResponse(SyncResponse {
                request_id: RequestId::new(3),
                blocks: chain.iter().map(ValidatedBlock::to_block).collect(),
                tip_qc: Some(qc),
                certificates: Vec::new(),
            }),
            ConsensusMsg::Transactions(Payload::new(vec![vec![7; 300], vec![8; 20]])),
            // D-127, D-130.
            ConsensusMsg::StateVote(sagittarius_types::StateVote::sign(
                net.signer(0),
                *net.context(),
                sagittarius_types::EpochNumber::ZERO,
                sagittarius_types::StateClaim {
                    height: sagittarius_types::Height::new(10),
                    block_id: chain[0].id(),
                    commitment: sagittarius_types::COMMITMENT_LTHASH,
                    state_root: sagittarius_types::Digest::new([4; 32]),
                    next_set_hash: None,
                },
                net.id(0),
            )),
            ConsensusMsg::SnapshotRequest(sagittarius_types::SnapshotRequest {
                request_id: RequestId::new(4),
                above: sagittarius_types::Height::new(1_000),
                epoch: None,
            }),
            ConsensusMsg::SnapshotResponse(sagittarius_types::SnapshotResponse {
                request_id: RequestId::new(4),
                offer: None,
            }),
        ]
    }

    #[test]
    fn every_kind_round_trips_byte_by_byte_within_its_cap() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let limits = FrameLimits::new(net.wire());
        let msgs = messages(&net);
        let stream: Vec<u8> = msgs.iter().flat_map(encode).collect();
        let mut d = Decoder::new(limits);
        let mut out = Vec::new();
        for byte in stream {
            d.push(&[byte]);
            while let Some(m) = d.next_frame().unwrap() {
                out.push(m);
            }
        }
        assert_eq!(out, msgs);
        assert_eq!(d.buffered(), 0);
        for m in &msgs {
            let body = m.to_canonical_bytes();
            assert!(body.len() as u64 <= limits.cap(body[0]).unwrap(), "{m:?}");
        }
        // Full-size QCs and TCs hit the 128-validator worst case exactly.
        assert_eq!(limits.cap(1), Some(145));
    }

    /// D-173: set-change gossip frames on version 2 only, within its cap.
    #[test]
    fn a_set_change_frame_is_version_2_only() {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let entry = net.set_change_entry(sagittarius_types::EpochNumber::ZERO, net.entries());
        let change = sagittarius_types::decode_exact::<sagittarius_types::SetChange>(
            &entry[1..],
            sagittarius_types::DecodeLimits::new(0, 0),
        )
        .unwrap();
        let msg = ConsensusMsg::SetChange(change);
        let limits = FrameLimits::new(net.wire());
        let mut d = Decoder::new(limits);
        d.push(&encode(&msg));
        assert_eq!(d.next_frame(), Ok(Some(msg.clone())));
        let body = msg.to_canonical_bytes();
        assert!(body.len() as u64 <= limits.cap(11).unwrap());
        let old = TestNetwork::new(&[1, 1, 1, 1]);
        let mut d = Decoder::new(FrameLimits::new(old.wire()));
        d.push(&encode(&msg));
        assert!(d.next_frame().is_err(), "not a version 0 message");
    }

    /// D-214: wallet entries travel in their own message, on version 4
    /// chains only.
    #[test]
    fn entries_gossip_is_a_version_4_message() {
        let wire = |version| sagittarius_types::Wire {
            protocol_version: version,
            limits: sagittarius_types::ProtocolLimits::DEFAULT,
            epoch_length: Some(1_000),
        };
        let msg = ConsensusMsg::Entries(Payload::new(vec![vec![2; 90], vec![3; 200]]));
        let limits = FrameLimits::new(wire(4));
        let mut d = Decoder::new(limits);
        d.push(&encode(&msg));
        assert_eq!(d.next_frame(), Ok(Some(msg.clone())));
        assert_eq!(limits.cap(12), limits.cap(7));
        let mut d = Decoder::new(FrameLimits::new(wire(3)));
        d.push(&encode(&msg));
        assert!(d.next_frame().is_err(), "not a version 3 message");
    }

    #[test]
    fn caps_unknown_tags_and_garbage_are_errors() {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let limits = FrameLimits::new(net.wire());
        let frame = |len: u32, body: &[u8]| {
            let mut v = len.to_be_bytes().to_vec();
            v.extend_from_slice(body);
            v
        };
        let mut d = Decoder::new(limits);
        d.push(&frame(0, &[]));
        assert_eq!(d.next_frame(), Err(FrameError::Empty));
        let mut d = Decoder::new(limits);
        d.push(&frame(10, &[13]));
        assert_eq!(d.next_frame(), Err(FrameError::UnknownTag(13)));
        // A transaction batch larger than a block payload is refused.
        let mut d = Decoder::new(limits);
        d.push(&frame(
            u32::try_from(limits.cap(7).unwrap() + 1).unwrap(),
            &[7],
        ));
        assert!(matches!(
            d.next_frame(),
            Err(FrameError::TooLarge { tag: 7, .. })
        ));
        // A vote frame claiming 1 MiB is refused from its first five bytes.
        let mut d = Decoder::new(limits);
        d.push(&frame(1 << 20, &[1]));
        assert!(matches!(
            d.next_frame(),
            Err(FrameError::TooLarge { tag: 1, .. })
        ));
        let mut d = Decoder::new(limits);
        d.push(&frame(3, &[1, 2, 3]));
        assert!(matches!(d.next_frame(), Err(FrameError::Decode(_))));
        // A sync response over 16 MiB is refused before it is buffered.
        let mut d = Decoder::new(limits);
        d.push(&frame(17 << 20, &[6]));
        assert!(matches!(
            d.next_frame(),
            Err(FrameError::TooLarge { tag: 6, .. })
        ));
    }
}
