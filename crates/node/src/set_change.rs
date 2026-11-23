//! D-173: preparing a set change offline and submitting it. An operator
//! proposes the next set from a node's view of the current one (`GET
//! /validators`); each validator of the current set checks the proposal
//! against the genesis and signs its statement with its own key; anyone
//! then assembles the signatures in set order and posts the entry to one
//! or more nodes (`POST /set-change`).
//!
//! The change file is JSON: the chain, the epoch, the current set as the
//! node reported it, the proposed set, and the statement's hex. A signature
//! file is `{"public_key", "signature"}`.

use std::net::SocketAddr;
use std::time::Duration;

use sagittarius_config::ValidatedGenesis;
use sagittarius_crypto::{Blake3Hasher, Blake3IdScheme, Ed25519Signer, Ed25519Verifier};
use sagittarius_types::{
    ENTRY_SET_CHANGE, Encode, EpochNumber, PublicKeyBytes, SetChange, SignatureBytes, SignerBitmap,
    Statement, ValidatorEntry, ValidatorIdScheme, VotingPower,
};
use serde_json::{Value, json};

use crate::api::{hex, unhex};

/// A proposed change, as the change file holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub epoch: EpochNumber,
    /// The current set's keys, in set order (the signer bitmap's order).
    pub current: Vec<PublicKeyBytes>,
    pub change: SetChange,
}

fn key(text: &str) -> Result<PublicKeyBytes, String> {
    unhex(text)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .map(PublicKeyBytes::new)
        .ok_or_else(|| format!("bad key {text:?}"))
}

fn str_field<'a>(v: &'a Value, name: &str) -> Result<&'a str, String> {
    v.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing {name}"))
}

/// The unsigned change to `next` (keys and powers) proposed in `epoch`.
pub fn propose(
    epoch: EpochNumber,
    current: Vec<PublicKeyBytes>,
    next: &[(PublicKeyBytes, u64)],
) -> Proposal {
    let mut validators: Vec<ValidatorEntry> = next
        .iter()
        .map(|(k, power)| ValidatorEntry {
            id: Blake3IdScheme.validator_id(k),
            public_key: *k,
            voting_power: VotingPower::new(*power),
        })
        .collect();
    validators.sort_by_key(|e| e.id);
    Proposal {
        epoch,
        current,
        change: SetChange {
            next_epoch: EpochNumber::new(epoch.get() + 1),
            validators,
            signers: SignerBitmap::default(),
            signatures: Vec::new(),
        },
    }
}

impl Proposal {
    /// The bytes every signer signs, under `genesis`'s context.
    pub fn statement(&self, genesis: &ValidatedGenesis) -> Vec<u8> {
        self.change
            .statement(*genesis.context(), self.epoch, &Blake3Hasher)
            .to_canonical_bytes()
    }

    pub fn to_json(&self, genesis: &ValidatedGenesis) -> Value {
        json!({
            "chain_id": hex(genesis.chain_id().as_bytes()),
            "epoch": self.epoch.get(),
            "next_epoch": self.change.next_epoch.get(),
            "current": self.current.iter().map(|k| hex(k.as_bytes())).collect::<Vec<_>>(),
            "validators": self.change.validators.iter().map(|v| json!({
                "public_key": hex(v.public_key.as_bytes()),
                "power": v.voting_power.get(),
            })).collect::<Vec<_>>(),
            "statement": hex(&self.statement(genesis)),
        })
    }

    /// Reads a change file, checking it against `genesis`: its chain, and
    /// that its statement is the one its fields give.
    ///
    /// # Errors
    ///
    /// A malformed file, another chain, or a statement that does not match.
    pub fn from_json(value: &Value, genesis: &ValidatedGenesis) -> Result<Self, String> {
        if str_field(value, "chain_id")? != hex(genesis.chain_id().as_bytes()) {
            return Err("the change is for another chain".into());
        }
        let epoch = value
            .get("epoch")
            .and_then(Value::as_u64)
            .ok_or("missing epoch")?;
        let current = value
            .get("current")
            .and_then(Value::as_array)
            .ok_or("missing current")?
            .iter()
            .map(|k| k.as_str().ok_or("bad current".to_string()).and_then(key))
            .collect::<Result<Vec<_>, _>>()?;
        let next = value
            .get("validators")
            .and_then(Value::as_array)
            .ok_or("missing validators")?
            .iter()
            .map(|v| {
                let k = key(str_field(v, "public_key")?)?;
                let power = v
                    .get("power")
                    .and_then(Value::as_u64)
                    .ok_or("missing power")?;
                Ok((k, power))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let proposal = propose(EpochNumber::new(epoch), current, &next);
        if value.get("next_epoch").and_then(Value::as_u64) != Some(epoch + 1)
            || str_field(value, "statement")? != hex(&proposal.statement(genesis))
        {
            return Err("the statement does not match the change".into());
        }
        Ok(proposal)
    }

    /// `signer`'s signature, if it is in the current set.
    ///
    /// # Errors
    ///
    /// If the key is not in the current set.
    pub fn sign(
        &self,
        genesis: &ValidatedGenesis,
        signer: &Ed25519Signer,
    ) -> Result<Value, String> {
        let key = signer.public_key();
        if !self.current.contains(&key) {
            return Err(format!("the key is not in epoch {}'s set", self.epoch));
        }
        let statement = self
            .change
            .statement(*genesis.context(), self.epoch, &Blake3Hasher);
        Ok(json!({
            "public_key": hex(key.as_bytes()),
            "signature": hex(statement.sign_with(signer).as_bytes()),
        }))
    }

    /// The payload entry (`0x01 ‖ SetChange`) with `signatures` (signature
    /// files' contents), each checked and placed in set order.
    ///
    /// # Errors
    ///
    /// A signature from outside the current set, a repeated signer, or one
    /// that does not verify.
    pub fn assemble(
        &self,
        genesis: &ValidatedGenesis,
        signatures: &[Value],
    ) -> Result<Vec<u8>, String> {
        let statement = self
            .change
            .statement(*genesis.context(), self.epoch, &Blake3Hasher);
        let mut by_index: Vec<(usize, SignatureBytes)> = Vec::new();
        for s in signatures {
            let k = key(str_field(s, "public_key")?)?;
            let sig = unhex(str_field(s, "signature")?)
                .and_then(|b| <[u8; 64]>::try_from(b).ok())
                .map(SignatureBytes::new)
                .ok_or("bad signature")?;
            let index = self.current.iter().position(|c| *c == k).ok_or_else(|| {
                format!("{} is not in epoch {}'s set", hex(k.as_bytes()), self.epoch)
            })?;
            if by_index.iter().any(|(i, _)| *i == index) {
                return Err(format!("{} signed twice", hex(k.as_bytes())));
            }
            statement
                .verify_with(&Ed25519Verifier, &k, &sig)
                .map_err(|_| format!("the signature of {} does not verify", hex(k.as_bytes())))?;
            by_index.push((index, sig));
        }
        by_index.sort_by_key(|(i, _)| *i);
        let signers =
            SignerBitmap::from_indices(by_index.iter().map(|(i, _)| *i), self.current.len())
                .map_err(|e| format!("signers: {e:?}"))?;
        let change = SetChange {
            signers,
            signatures: by_index.into_iter().map(|(_, s)| s).collect(),
            ..self.change.clone()
        };
        let mut entry = vec![ENTRY_SET_CHANGE];
        change.encode(&mut entry);
        Ok(entry)
    }
}

/// The current epoch and set, from a node's `GET /validators`.
///
/// # Errors
///
/// If the node is unreachable, has no epochs, or answers malformed JSON.
pub async fn current(api: SocketAddr) -> Result<(EpochNumber, Vec<PublicKeyBytes>), String> {
    let (code, body) =
        crate::client::request(api, "GET", "/validators", None, Duration::from_secs(10))
            .await
            .map_err(|e| format!("{api}: {e}"))?;
    if code != 200 {
        return Err(format!("{api}: {code} {body}"));
    }
    let epoch = body
        .get("epoch")
        .and_then(Value::as_u64)
        .ok_or("no epoch")?;
    let keys = body
        .get("validators")
        .and_then(Value::as_array)
        .ok_or("no validators")?
        .iter()
        .map(|v| key(str_field(v, "public_key")?))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((EpochNumber::new(epoch), keys))
}

/// The `next_epoch` a set-change entry (`0x01 ‖ SetChange`) names.
pub fn entry_next_epoch(entry: &[u8]) -> Option<u64> {
    entry
        .get(1..9)
        .and_then(|b| <[u8; 8]>::try_from(b).ok())
        .map(u64::from_be_bytes)
}

/// What a node did with a submitted or gossiped set-change entry (D-173,
/// D-176).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Checked and now held for proposing.
    Accepted,
    /// Already held.
    Known,
    /// Executed: the pending set is this entry's set.
    Pending,
}

impl Admission {
    pub fn name(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Known => "known",
            Self::Pending => "pending",
        }
    }
}

/// D-173: the set-change entries a node holds to propose, already checked
/// by execution's rules; at most [`Pool::MAX`], the oldest dropped first.
/// Entries this node's operator submitted are its own: it re-gossips them
/// (D-176).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pool {
    entries: Vec<(Vec<u8>, bool)>,
}

impl Pool {
    pub const MAX: usize = 8;

    /// Whether `entry` is held.
    pub fn contains(&self, entry: &[u8]) -> bool {
        self.entries.iter().any(|(e, _)| e == entry)
    }

    /// Holds `entry`, as this node's own if `own`; whether it was new.
    pub fn insert(&mut self, entry: &[u8], own: bool) -> bool {
        if let Some((_, held)) = self.entries.iter_mut().find(|(e, _)| e == entry) {
            *held |= own;
            return false;
        }
        if self.entries.len() >= Self::MAX {
            self.entries.remove(0);
        }
        self.entries.push((entry.to_vec(), own));
        true
    }

    /// The entries this node's operator submitted, oldest first.
    pub fn own(&self) -> impl Iterator<Item = &[u8]> {
        self.entries
            .iter()
            .filter(|(_, own)| *own)
            .map(|(e, _)| e.as_slice())
    }

    /// The entry to put first in a block while the executed epoch is
    /// `epoch`: one for the next epoch, and none while a set is pending
    /// (a second would be refused, D-162).
    pub fn for_block(&self, epoch: u64, pending: bool) -> Option<&[u8]> {
        if pending {
            return None;
        }
        self.entries
            .iter()
            .map(|(e, _)| e)
            .find(|e| entry_next_epoch(e).and_then(|n| n.checked_sub(1)) == Some(epoch))
            .map(Vec::as_slice)
    }

    /// After execution reaches `epoch`: keeps only entries for the next
    /// epoch, and none once a set is pending.
    pub fn prune(&mut self, epoch: u64, pending: bool) {
        self.entries
            .retain(|(e, _)| !pending && entry_next_epoch(e) == epoch.checked_add(1));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_testkit::{TestNetwork, signer};

    fn entry(next_epoch: u64, tag: u8) -> Vec<u8> {
        let mut e = vec![ENTRY_SET_CHANGE];
        e.extend_from_slice(&next_epoch.to_be_bytes());
        e.push(tag);
        e
    }

    #[test]
    fn the_pool_is_bounded_proposes_for_the_next_epoch_and_prunes() {
        let mut pool = Pool::default();
        assert!(pool.insert(&entry(1, 0), false));
        assert!(!pool.insert(&entry(1, 0), false), "known");
        assert!(pool.contains(&entry(1, 0)) && !pool.contains(&entry(1, 9)));
        // Gossiped first, then submitted here: now this node's own.
        assert_eq!(pool.own().count(), 0);
        assert!(!pool.insert(&entry(1, 0), true));
        assert_eq!(pool.own().collect::<Vec<_>>(), vec![entry(1, 0).as_slice()]);
        assert!(!pool.insert(&entry(1, 0), false), "stays own");
        assert_eq!(pool.own().count(), 1);
        assert_eq!(pool.for_block(0, false), Some(entry(1, 0).as_slice()));
        // Not while a set is pending, and not for another epoch.
        assert_eq!(pool.for_block(0, true), None);
        assert_eq!(pool.for_block(1, false), None);
        // Bounded: the oldest goes.
        for tag in 1..=8 {
            assert!(pool.insert(&entry(1, tag), false));
        }
        assert_eq!(pool.own().count(), 0, "the own entry was the oldest");
        assert_eq!(pool.len(), Pool::MAX);
        assert_eq!(pool.for_block(0, false), Some(entry(1, 1).as_slice()));
        // Pruned to the next epoch's entries, and to none once pending.
        pool.insert(&entry(2, 0), false);
        assert_eq!(pool.len(), Pool::MAX);
        pool.prune(0, false);
        assert_eq!(
            pool.len(),
            7,
            "the change for epoch 2 is dropped in epoch 0"
        );
        pool.insert(&entry(2, 0), false);
        pool.prune(1, false);
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.for_block(1, false), Some(entry(2, 0).as_slice()));
        pool.prune(1, true);
        assert!(pool.is_empty());
        assert_eq!(entry_next_epoch(&[1, 2]), None);
    }

    #[test]
    fn a_proposal_round_trips_signs_and_assembles_in_set_order() {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let genesis = net.genesis();
        let current: Vec<PublicKeyBytes> = net
            .set()
            .validators()
            .iter()
            .map(|v| *v.public_key())
            .collect();
        let proposed: Vec<(PublicKeyBytes, u64)> = current
            .iter()
            .take(3)
            .map(|k| (*k, 1))
            .chain([(signer(77).public_key(), 2)])
            .collect();
        let proposal = propose(EpochNumber::ZERO, current.clone(), &proposed);
        let file = proposal.to_json(genesis);
        let read = Proposal::from_json(&file, genesis).unwrap();
        assert_eq!(read, proposal);
        // A tampered set no longer matches its statement.
        let mut tampered = file.clone();
        tampered["validators"][0]["power"] = json!(9);
        assert!(Proposal::from_json(&tampered, genesis).is_err());

        // Signatures from three of four, given in any order.
        let sigs: Vec<Value> = [2, 0, 1]
            .iter()
            .map(|&i| proposal.sign(genesis, net.signer(i)).unwrap())
            .collect();
        assert!(
            proposal.sign(genesis, &signer(77)).is_err(),
            "not a signer yet"
        );
        let entry = proposal.assemble(genesis, &sigs).unwrap();
        // The entry is exactly the one the test network signs, but with
        // three signers.
        let mut exec = sagittarius_config::AppExecutor::new(genesis, Blake3Hasher, Ed25519Verifier);
        let system = exec.system().unwrap();
        assert_eq!(
            system.check_set_change(
                &entry[1..],
                genesis.context(),
                &Blake3Hasher,
                &Ed25519Verifier
            ),
            Ok(None)
        );
        let _ = &mut exec;
        // Two of four is no quorum; a repeated or foreign signature fails.
        let entry = proposal.assemble(genesis, &sigs[..2]).unwrap();
        assert_eq!(
            exec.system().unwrap().check_set_change(
                &entry[1..],
                genesis.context(),
                &Blake3Hasher,
                &Ed25519Verifier
            ),
            Ok(Some(sagittarius_execution::SetChangeOutcome::NoQuorum))
        );
        assert!(
            proposal
                .assemble(genesis, &[sigs[0].clone(), sigs[0].clone()])
                .is_err()
        );
        let mut forged = sigs[0].clone();
        forged["signature"] = sigs[1]["signature"].clone();
        assert!(proposal.assemble(genesis, &[forged]).is_err());
    }
}
