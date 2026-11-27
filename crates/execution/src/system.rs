//! The system section of executed state (E6.3, D-161 to D-164): the current
//! epoch's validator set and the set pending for the next epoch, on protocol
//! version 2 chains, for both applications.
//!
//! Two kinds of state element join the application's in the root's
//! multiset hash (D-99):
//!
//! ```text
//! 0x10 ‖ epoch u64 ‖ validators          the current epoch's set
//! 0x11 ‖ next_epoch u64 ‖ validators     the pending set (at most one)
//! ```
//!
//! The epoch follows from the height: epoch(h) = (h − 1) / L for h ≥ 1, which
//! the boundary rules make exact for finalized blocks (D-151). Executing the
//! first block of an epoch moves the pending set, or with none the same
//! validators, into the current one (D-161). A set change (D-149) is checked
//! cheap rules first (D-162): the epoch it names, an already pending change,
//! the set itself (with the D-142 key rule, D-163), the signers' power, and
//! last the signatures as one batch.

use std::fmt;

use sagittarius_types::{
    Decode, DecodeError, DecodeLimits, Digest, Encode, EpochNumber, Hasher, Height,
    ProtocolContext, Reader, SetChange, SignatureCheck, Statement, ValidatorEntry, ValidatorSet,
    Verifier, decode_exact, entries_hash,
};

use crate::state::LtHash16;

/// Element tag of the current epoch's set.
pub const CURRENT_SET: u8 = 0x10;
/// Element tag of the pending set.
pub const PENDING_SET: u8 = 0x11;

/// What became of a set-change entry (D-162). Encoded as one byte, in this
/// order from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SetChangeOutcome {
    /// Valid: the set runs the next epoch.
    Pending,
    /// It names an epoch other than the next one.
    WrongEpoch,
    /// A change for the next epoch is already pending.
    AlreadyPending,
    /// The set is empty, too large, out of order, has a zero power, an ID
    /// that is not its key's, or a key a validator may not hold.
    InvalidSet,
    /// Signers outside the current set, or below quorum power.
    NoQuorum,
    /// A signature does not verify.
    BadSignature,
    /// It names a key caught by evidence, removed for good (version 5,
    /// D-219); checked after `InvalidSet`.
    RemovedKey,
}

impl SetChangeOutcome {
    pub const ALL: [Self; 7] = [
        Self::Pending,
        Self::WrongEpoch,
        Self::AlreadyPending,
        Self::InvalidSet,
        Self::NoQuorum,
        Self::BadSignature,
        Self::RemovedKey,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::WrongEpoch => "wrong-epoch",
            Self::AlreadyPending => "already-pending",
            Self::InvalidSet => "invalid-set",
            Self::NoQuorum => "no-quorum",
            Self::BadSignature => "bad-signature",
            Self::RemovedKey => "removed-key",
        }
    }
}

impl fmt::Display for SetChangeOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl Encode for SetChangeOutcome {
    fn encode(&self, out: &mut Vec<u8>) {
        let tag = Self::ALL.iter().position(|o| o == self).unwrap_or(0);
        out.push(u8::try_from(tag).unwrap_or(0));
    }
}

impl Decode for SetChangeOutcome {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let tag = u8::decode(reader)?;
        Self::ALL
            .get(usize::from(tag))
            .copied()
            .ok_or(DecodeError::InvalidTag {
                type_name: "SetChangeOutcome",
                tag,
            })
    }
}

/// The body of a set-change entry (`ENTRY_SET_CHANGE ‖ body`) on a version 2
/// chain; `None` for any other entry.
pub fn set_change_body<'a>(entry: &'a [u8], context: &ProtocolContext) -> Option<&'a [u8]> {
    match entry.split_first() {
        Some((&sagittarius_types::ENTRY_SET_CHANGE, body)) if context.is_v2() => Some(body),
        _ => None,
    }
}

fn set_element(tag: u8, epoch: EpochNumber, validators: &[ValidatorEntry]) -> Vec<u8> {
    let mut out = vec![tag];
    epoch.encode(&mut out);
    validators.to_vec().encode(&mut out);
    out
}

fn decode_validators(reader: &mut Reader<'_>) -> Result<Vec<ValidatorEntry>, DecodeError> {
    let count = u32::decode(reader)?;
    let max = u32::try_from(sagittarius_types::MAX_VALIDATORS).unwrap_or(u32::MAX);
    if count == 0 || count > max {
        return Err(DecodeError::Invalid("validator count out of bounds"));
    }
    (0..count).map(|_| ValidatorEntry::decode(reader)).collect()
}

/// The validator sets execution keeps on a version 2 chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemState {
    epoch_length: u64,
    epoch: EpochNumber,
    current: Vec<ValidatorEntry>,
    pending: Option<Vec<ValidatorEntry>>,
    acc: LtHash16,
}

impl SystemState {
    /// Epoch 0 with the genesis validators and nothing pending.
    ///
    /// # Panics
    ///
    /// If `epoch_length` is zero; genesis validation refuses that.
    pub fn genesis(
        hasher: &impl Hasher,
        epoch_length: u64,
        validators: Vec<ValidatorEntry>,
    ) -> Self {
        assert!(epoch_length > 0, "a positive epoch length");
        let mut state = Self {
            epoch_length,
            epoch: EpochNumber::ZERO,
            current: validators,
            pending: None,
            acc: LtHash16::default(),
        };
        state.acc = state.recompute(hasher);
        state
    }

    /// The epoch the block at `height` belongs to (D-150).
    pub fn epoch_of(&self, height: Height) -> EpochNumber {
        EpochNumber::new(height.get().saturating_sub(1) / self.epoch_length)
    }

    pub fn epoch_length(&self) -> u64 {
        self.epoch_length
    }

    /// The epoch of the last block executed.
    pub fn epoch(&self) -> EpochNumber {
        self.epoch
    }

    pub fn current(&self) -> &[ValidatorEntry] {
        &self.current
    }

    pub fn pending(&self) -> Option<&[ValidatorEntry]> {
        self.pending.as_deref()
    }

    /// The validators of the next epoch: the pending set, or the same ones
    /// (D-161).
    pub fn next_validators(&self) -> &[ValidatorEntry] {
        self.pending.as_deref().unwrap_or(&self.current)
    }

    /// The multiset hash of the two elements, added to the application's.
    pub fn accumulator(&self) -> &LtHash16 {
        &self.acc
    }

    /// The accumulator recomputed from the contents.
    pub fn recompute(&self, hasher: &impl Hasher) -> LtHash16 {
        let mut acc = LtHash16::default();
        acc.add(hasher, &set_element(CURRENT_SET, self.epoch, &self.current));
        if let Some(pending) = &self.pending {
            acc.add(
                hasher,
                &set_element(PENDING_SET, self.next_epoch(), pending),
            );
        }
        acc
    }

    fn next_epoch(&self) -> EpochNumber {
        EpochNumber::new(self.epoch.get().saturating_add(1))
    }

    /// Before executing the block at `height`: enters its epoch, moving the
    /// pending set (or the same validators) into the current one (D-161).
    pub fn enter(&mut self, hasher: &impl Hasher, height: Height) {
        let target = self.epoch_of(height);
        while self.epoch < target {
            self.acc
                .remove(hasher, &set_element(CURRENT_SET, self.epoch, &self.current));
            let next = self.next_epoch();
            if let Some(pending) = self.pending.take() {
                self.acc
                    .remove(hasher, &set_element(PENDING_SET, next, &pending));
                self.current = pending;
            }
            self.epoch = next;
            self.acc
                .add(hasher, &set_element(CURRENT_SET, self.epoch, &self.current));
        }
    }

    /// At a boundary height of the current epoch, the hash of the set that
    /// runs the next one (D-152, D-159): the pending set, or the same
    /// validators. `None` elsewhere.
    pub fn boundary_set_hash(&self, hasher: &impl Hasher, height: Height) -> Option<Digest> {
        let boundary = height.get() > 0 && height.get().is_multiple_of(self.epoch_length);
        if !boundary || self.epoch_of(height) != self.epoch {
            return None;
        }
        Some(entries_hash(
            hasher,
            self.next_epoch(),
            self.next_validators(),
        ))
    }

    /// Executes the body of a set-change entry (D-149, D-162). `Err` if it
    /// does not decode: the entry is `Malformed`.
    ///
    /// # Errors
    ///
    /// If `body` is not one canonical [`SetChange`].
    pub fn apply_set_change(
        &mut self,
        body: &[u8],
        context: &ProtocolContext,
        hasher: &impl Hasher,
        verifier: &impl Verifier,
    ) -> Result<SetChangeOutcome, DecodeError> {
        self.apply_set_change_removing(body, context, hasher, verifier, &|_| false)
    }

    /// [`SystemState::apply_set_change`] on a version 5 chain, where a set
    /// naming a key `removed` says was caught is refused (`RemovedKey`,
    /// D-219).
    ///
    /// # Errors
    ///
    /// If `body` is not one canonical [`SetChange`].
    pub fn apply_set_change_removing(
        &mut self,
        body: &[u8],
        context: &ProtocolContext,
        hasher: &impl Hasher,
        verifier: &impl Verifier,
        removed: &dyn Fn(&sagittarius_types::ValidatorId) -> bool,
    ) -> Result<SetChangeOutcome, DecodeError> {
        let change: SetChange = decode_exact(body, DecodeLimits::new(0, 0))?;
        Ok(self
            .check(&change, context, hasher, verifier, removed)
            .unwrap_or_else(|| {
                let next = self.next_epoch();
                self.acc
                    .add(hasher, &set_element(PENDING_SET, next, &change.validators));
                self.pending = Some(change.validators);
                SetChangeOutcome::Pending
            }))
    }

    /// D-173: what executing the set-change `body` now would refuse it
    /// for, without executing it: `Ok(None)` if it would become pending.
    ///
    /// # Errors
    ///
    /// If `body` is not one canonical [`SetChange`].
    pub fn check_set_change(
        &self,
        body: &[u8],
        context: &ProtocolContext,
        hasher: &impl Hasher,
        verifier: &impl Verifier,
    ) -> Result<Option<SetChangeOutcome>, DecodeError> {
        self.check_set_change_removing(body, context, hasher, verifier, &|_| false)
    }

    /// [`SystemState::check_set_change`] on a version 5 chain (D-219).
    ///
    /// # Errors
    ///
    /// If `body` is not one canonical [`SetChange`].
    pub fn check_set_change_removing(
        &self,
        body: &[u8],
        context: &ProtocolContext,
        hasher: &impl Hasher,
        verifier: &impl Verifier,
        removed: &dyn Fn(&sagittarius_types::ValidatorId) -> bool,
    ) -> Result<Option<SetChangeOutcome>, DecodeError> {
        let change: SetChange = decode_exact(body, DecodeLimits::new(0, 0))?;
        Ok(self.check(&change, context, hasher, verifier, removed))
    }

    /// At the boundary block (version 5, D-219, D-220): the set that takes
    /// over becomes `validators`, which the caller filtered from
    /// [`SystemState::next_validators`].
    pub fn set_next(&mut self, hasher: &impl Hasher, validators: Vec<ValidatorEntry>) {
        let next = self.next_epoch();
        if let Some(pending) = &self.pending {
            self.acc
                .remove(hasher, &set_element(PENDING_SET, next, pending));
        }
        self.acc
            .add(hasher, &set_element(PENDING_SET, next, &validators));
        self.pending = Some(validators);
    }

    /// The refusal for `change`, if any.
    fn check(
        &self,
        change: &SetChange,
        context: &ProtocolContext,
        hasher: &impl Hasher,
        verifier: &impl Verifier,
        removed: &dyn Fn(&sagittarius_types::ValidatorId) -> bool,
    ) -> Option<SetChangeOutcome> {
        if change.next_epoch != self.next_epoch() {
            return Some(SetChangeOutcome::WrongEpoch);
        }
        if self.pending.is_some() {
            return Some(SetChangeOutcome::AlreadyPending);
        }
        let ids = sagittarius_types::HashedIds(hasher);
        if ValidatorSet::try_new(change.next_epoch, change.validators.clone(), &ids).is_err()
            || change
                .validators
                .iter()
                .any(|v| verifier.check_key(&v.public_key).is_err())
        {
            return Some(SetChangeOutcome::InvalidSet);
        }
        if change.validators.iter().any(|v| removed(&v.id)) {
            return Some(SetChangeOutcome::RemovedKey);
        }
        let Ok(current) = ValidatorSet::try_new(self.epoch, self.current.clone(), &ids) else {
            return Some(SetChangeOutcome::NoQuorum);
        };
        if change.signers.check_len(current.len()).is_err() {
            return Some(SetChangeOutcome::NoQuorum);
        }
        let power: u128 = change
            .signers
            .iter()
            .map(|i| u128::from(current.validators()[i].voting_power().get()))
            .sum();
        if power < current.quorum() {
            return Some(SetChangeOutcome::NoQuorum);
        }
        let statement = change
            .statement(*context, self.epoch, hasher)
            .to_canonical_bytes();
        let checks: Vec<SignatureCheck<'_>> = change
            .signers
            .iter()
            .zip(&change.signatures)
            .map(|(i, signature)| SignatureCheck {
                key: current.validators()[i].public_key(),
                domain: <sagittarius_types::SetChangeStatement as Statement>::DOMAIN,
                statement: &statement,
                signature,
            })
            .collect();
        if verifier.verify_batch(&checks).iter().any(Result::is_err) {
            return Some(SetChangeOutcome::BadSignature);
        }
        None
    }

    /// The snapshot section (D-164): `epoch u64 ‖ current validators ‖
    /// pending Option<validators>`.
    pub fn encode_section(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        self.current.encode(out);
        match &self.pending {
            None => out.push(0),
            Some(pending) => {
                out.push(1);
                pending.encode(out);
            }
        }
    }

    /// Decodes [`SystemState::encode_section`] and recomputes the
    /// accumulator. The caller checks the epoch against the snapshot height.
    ///
    /// # Errors
    ///
    /// On a set count of zero or above the validator limit, an unknown
    /// option tag, or truncated input.
    pub fn decode_section(
        hasher: &impl Hasher,
        epoch_length: u64,
        reader: &mut Reader<'_>,
    ) -> Result<Self, DecodeError> {
        let epoch = EpochNumber::decode(reader)?;
        let current = decode_validators(reader)?;
        let pending = match u8::decode(reader)? {
            0 => None,
            1 => Some(decode_validators(reader)?),
            tag => {
                return Err(DecodeError::InvalidTag {
                    type_name: "Option",
                    tag,
                });
            }
        };
        if epoch_length == 0 {
            return Err(DecodeError::Invalid("zero epoch length"));
        }
        let mut state = Self {
            epoch_length,
            epoch,
            current,
            pending,
            acc: LtHash16::default(),
        };
        state.acc = state.recompute(hasher);
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_have_one_byte_each() {
        for (i, outcome) in SetChangeOutcome::ALL.iter().enumerate() {
            let bytes = outcome.to_canonical_bytes();
            assert_eq!(bytes, [u8::try_from(i).unwrap()]);
            assert_eq!(
                decode_exact::<SetChangeOutcome>(&bytes, DecodeLimits::new(0, 0)),
                Ok(*outcome)
            );
        }
        assert!(decode_exact::<SetChangeOutcome>(&[7], DecodeLimits::new(0, 0)).is_err());
    }
}
