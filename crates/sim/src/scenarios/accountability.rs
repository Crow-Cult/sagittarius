//! E9.5 (D-218, D-221, D-223): accountability in the simulator.
//!
//! Every node runs the D-221 detector over what it receives: the first
//! proposal, vote and state claim each member sent it for each slot, and a
//! second, different one sent by the same member, when both verify, is a
//! catch. The scenarios then check, over the whole catalogue (crashes,
//! restarts, partitions, Byzantine behaviors):
//!
//! - no honest node ever catches an honest validator: an honest key is
//!   never slashable, state claims included across restarts;
//! - every equivocation Twins sign is caught by some honest node whenever
//!   one received both halves in one incarnation, and reported per run.
//!   Whether a node received both halves is kept apart from the detector:
//!   every distinct statement per slot, each signature checked on its own.
//!
//! The slashing that follows a catch is execution's, tested in
//! `orderbook/tests/accountability`.

use std::collections::{BTreeMap, BTreeSet};

use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    ClaimBody, ClaimOrBlock, ConsensusMsg, EpochNumber, SignatureBytes, Slot, ValidatorId,
};

/// A catch: the offender, the statement kind and its epoch and slot.
pub(crate) type Catch = (ValidatorId, Slot, u64);

/// One node's detector (D-221), with no memory cap: runs are short.
#[derive(Debug, Default)]
pub(crate) struct Detector {
    seen: BTreeMap<(u64, ValidatorId, Slot), (ClaimOrBlock, SignatureBytes)>,
    /// What this node caught, across incarnations.
    pub(crate) caught: BTreeSet<Catch>,
    /// The ground truth, kept apart from the detector: every distinct
    /// statement received per slot this incarnation, and the slots where
    /// two that verify arrived, across incarnations.
    received: BTreeMap<(u64, ValidatorId, Slot), Vec<(ClaimOrBlock, SignatureBytes)>>,
    pub(crate) catchable: BTreeSet<Catch>,
    /// Every statement that verifies this node ever received from its
    /// signer, by slot: across honest nodes, what a relay could have
    /// brought together.
    pub(crate) ever: BTreeSet<(Catch, String)>,
}

/// The signed statement a message carries: epoch, signer, slot, what it
/// names and its signature.
fn statement(
    msg: &ConsensusMsg,
    net: &TestNetwork,
) -> Option<(u64, ValidatorId, Slot, ClaimOrBlock, SignatureBytes)> {
    Some(match msg {
        ConsensusMsg::Proposal(p) => {
            let h = &p.block.header;
            (
                h.epoch.get(),
                h.proposer,
                Slot::Proposal(h.round),
                ClaimOrBlock::Block(h.id(&Blake3Hasher, net.context())),
                p.signature,
            )
        }
        ConsensusMsg::Vote(v) => (
            v.epoch.get(),
            v.voter,
            Slot::Vote(v.view),
            ClaimOrBlock::Block(v.block_id),
            v.signature,
        ),
        ConsensusMsg::StateVote(v) => (
            v.epoch.get(),
            v.voter,
            Slot::State(v.claim.height, v.claim.commitment),
            ClaimOrBlock::Claim(ClaimBody {
                block_id: v.claim.block_id,
                state_root: v.claim.state_root,
                next_set_hash: v.claim.next_set_hash,
            }),
            v.signature,
        ),
        _ => return None,
    })
}

/// Whether `signature` signs the statement of `slot` naming `what`.
fn verify_one(
    net: &TestNetwork,
    public: &sagittarius_types::PublicKeyBytes,
    epoch: EpochNumber,
    slot: Slot,
    what: ClaimOrBlock,
    signature: SignatureBytes,
) -> bool {
    use sagittarius_types::{
        Domain, Encode, ProposalStatement, StateClaim, StateStatement, Verifier, VoteStatement,
    };
    let context = *net.context();
    let (domain, bytes) = match (slot, what) {
        (Slot::Proposal(round), ClaimOrBlock::Block(block_id)) => (
            Domain::ProposalSignature,
            ProposalStatement {
                context,
                epoch,
                round,
                block_id,
            }
            .to_canonical_bytes(),
        ),
        (Slot::Vote(view), ClaimOrBlock::Block(block_id)) => (
            Domain::VoteSignature,
            VoteStatement {
                context,
                epoch,
                view,
                block_id,
            }
            .to_canonical_bytes(),
        ),
        (Slot::State(height, commitment), ClaimOrBlock::Claim(c)) => (
            Domain::StateSignature,
            StateStatement {
                context,
                epoch,
                claim: StateClaim {
                    height,
                    block_id: c.block_id,
                    commitment,
                    state_root: c.state_root,
                    next_set_hash: c.next_set_hash,
                },
            }
            .to_canonical_bytes(),
        ),
        _ => return false,
    };
    Ed25519Verifier
        .verify(public, domain, &bytes, &signature)
        .is_ok()
}

impl Detector {
    /// Records `what` for the ground truth; marks the slot catchable once
    /// two distinct statements that each verify have arrived.
    fn truth(
        &mut self,
        net: &TestNetwork,
        epoch: u64,
        signer: ValidatorId,
        slot: Slot,
        what: ClaimOrBlock,
        signature: SignatureBytes,
    ) {
        let list = self.received.entry((epoch, signer, slot)).or_default();
        if list.iter().any(|(w, s)| *w == what && *s == signature) {
            return;
        }
        list.push((what, signature));
        let Some(index) = net.member_of(&signer) else {
            return;
        };
        let public = net.signer(index).public_key();
        if verify_one(net, &public, EpochNumber::new(epoch), slot, what, signature) {
            self.ever
                .insert(((signer, slot, epoch), format!("{what:?}")));
        }
        if list.len() < 2 || self.catchable.contains(&(signer, slot, epoch)) {
            return;
        }
        let genuine: BTreeSet<Vec<u8>> = list
            .iter()
            .filter(|(w, s)| verify_one(net, &public, EpochNumber::new(epoch), slot, *w, *s))
            .map(|(w, _)| format!("{w:?}").into_bytes())
            .collect();
        if genuine.len() >= 2 {
            self.catchable.insert((signer, slot, epoch));
        }
    }

    /// Forgets what a crash loses: the remembered statements (the catches
    /// were already reported).
    pub(crate) fn crash(&mut self) {
        self.seen.clear();
        self.received.clear();
    }

    /// `msg` arrived from a node holding `sender`'s key.
    pub(crate) fn observe(&mut self, net: &TestNetwork, sender: ValidatorId, msg: &ConsensusMsg) {
        let Some((epoch, signer, slot, what, signature)) = statement(msg, net) else {
            return;
        };
        // D-221: only statements a member sends itself.
        if signer != sender {
            return;
        }
        self.truth(net, epoch, signer, slot, what, signature);
        let key = (epoch, signer, slot);
        let Some(&(earlier, earlier_sig)) = self.seen.get(&key) else {
            self.seen.insert(key, (what, signature));
            return;
        };
        if earlier == what || self.caught.contains(&(signer, slot, epoch)) {
            return;
        }
        let Some(index) = net.member_of(&signer) else {
            return;
        };
        let public = net.signer(index).public_key();
        let verifies = |w: ClaimOrBlock, s: SignatureBytes| {
            verify_one(net, &public, EpochNumber::new(epoch), slot, w, s)
        };
        if !verifies(what, signature) {
            return;
        }
        if !verifies(earlier, earlier_sig) {
            // The remembered one was forged: remember the genuine one.
            self.seen.insert(key, (what, signature));
            return;
        }
        self.caught.insert((signer, slot, epoch));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_types::{BlockId, Digest, Round};

    fn vote(net: &TestNetwork, signer: usize, b: u8) -> ConsensusMsg {
        ConsensusMsg::Vote(net.vote(signer, Round::new(5), BlockId::new(Digest::new([b; 32]))))
    }

    fn catch(net: &TestNetwork, signer: usize) -> Catch {
        (net.id(signer), Slot::Vote(Round::new(5)), 0)
    }

    #[test]
    fn a_member_s_own_conflicting_pair_is_caught_and_catchable() {
        let net = TestNetwork::new(&[1; 4]);
        let mut d = Detector::default();
        d.observe(&net, net.id(1), &vote(&net, 1, 1));
        d.observe(&net, net.id(1), &vote(&net, 1, 1));
        assert!(d.caught.is_empty(), "the same statement twice");
        d.observe(&net, net.id(1), &vote(&net, 1, 2));
        assert_eq!(d.caught, BTreeSet::from([catch(&net, 1)]));
        assert_eq!(d.catchable, d.caught);
    }

    #[test]
    fn a_pair_relayed_by_another_is_not_the_relay_s_to_report() {
        let net = TestNetwork::new(&[1; 4]);
        let mut d = Detector::default();
        d.observe(&net, net.id(2), &vote(&net, 1, 1));
        d.observe(&net, net.id(2), &vote(&net, 1, 2));
        assert!(d.caught.is_empty() && d.catchable.is_empty());
    }

    #[test]
    fn a_forged_first_statement_does_not_hide_the_genuine_pair() {
        let net = TestNetwork::new(&[1; 4]);
        let mut d = Detector::default();
        let ConsensusMsg::Vote(mut forged) = vote(&net, 1, 9) else {
            unreachable!()
        };
        let ConsensusMsg::Vote(genuine) = vote(&net, 1, 1) else {
            unreachable!()
        };
        forged.signature = genuine.signature;
        d.observe(&net, net.id(1), &ConsensusMsg::Vote(forged));
        d.observe(&net, net.id(1), &vote(&net, 1, 1));
        assert!(d.caught.is_empty(), "a forgery is no conflict");
        assert!(d.catchable.is_empty(), "nor in the ground truth");
        d.observe(&net, net.id(1), &vote(&net, 1, 2));
        assert_eq!(d.caught, BTreeSet::from([catch(&net, 1)]));
    }

    #[test]
    fn a_crash_forgets_the_first_half() {
        let net = TestNetwork::new(&[1; 4]);
        let mut d = Detector::default();
        d.observe(&net, net.id(1), &vote(&net, 1, 1));
        d.crash();
        d.observe(&net, net.id(1), &vote(&net, 1, 2));
        assert!(d.caught.is_empty() && d.catchable.is_empty());
        // Both halves were still seen, by this node, over its lifetime.
        assert_eq!(d.ever.len(), 2);
    }
}
