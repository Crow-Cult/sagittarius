//! Stake, evidence and slashing in the exchange's state (M9, D-217 to
//! D-220; `docs/orderbook.md`, "Stake, evidence and slashing").
//!
//! E9.3 runs what evidence needs: genesis bonds and registrations, epoch
//! records, catching a key, the correlated rate, freezing and burning, and
//! closing an epoch. E9.4 adds registration entries, Bond, Unbond and the
//! release of unbonding funds (D-222).

use std::collections::BTreeMap;

use sagittarius_types::{
    AccountId, Decode, DecodeError, Digest, EpochNumber, Hasher, Reader, ValidatorId,
};

use super::{Exchange, Key};
use crate::element;
use crate::types::AssetId;

/// Parts per billion (D-220).
pub const PPB: u64 = 1_000_000_000;
/// The least penalty, 5% (D-219).
pub const FLOOR_PPB: u64 = 50_000_000;
/// The share of power caught is tripled (D-219).
pub const MULTIPLIER: u64 = 3;

/// A key caught by evidence: removed for good (D-219).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caught {
    /// The epoch its offence was signed in.
    pub epoch: u64,
    /// Its power in that epoch's set, and the set's total.
    pub power: u64,
    pub total: u64,
    /// The end of that epoch; 0 while it is current (D-220).
    pub offence_time: u64,
    /// Its bond and unbonding funds when caught.
    pub base: u64,
    pub rate_ppb: u32,
    pub slashed: u64,
}

impl Caught {
    /// Rounded up (D-224), so caught keys holding a third of a set's power
    /// together always reach the cap.
    fn share(&self) -> u128 {
        (u128::from(self.power) * u128::from(PPB)).div_ceil(u128::from(self.total.max(1)))
    }
}

/// An epoch within the evidence window: its set hash and total power, and
/// its end; `ended_at` 0 while it is current (D-220).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpochTimes {
    pub set_hash: Digest,
    pub total_power: u64,
    pub ended_at: u64,
}

/// Version 5's stake state (D-220).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Stake {
    pub(super) registrations: BTreeMap<ValidatorId, AccountId>,
    pub(super) bonds: BTreeMap<ValidatorId, u64>,
    pub(super) unbonding: BTreeMap<(ValidatorId, u64), u64>,
    pub(super) caught: BTreeMap<ValidatorId, Caught>,
    pub(super) served: BTreeMap<ValidatorId, u64>,
    pub(super) burnt: BTreeMap<AssetId, u64>,
    pub(super) epochs: BTreeMap<u64, EpochTimes>,
}

/// What became of a registration (D-220), receipt code 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationOutcome {
    Registered,
    AlreadyRegistered,
    /// The key was caught: it may never return (D-219).
    Removed,
}

impl RegistrationOutcome {
    pub fn code(self) -> u8 {
        match self {
            Self::Registered => 0,
            Self::AlreadyRegistered => 1,
            Self::Removed => 2,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Registered,
            1 => Self::AlreadyRegistered,
            2 => Self::Removed,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::AlreadyRegistered => "already-registered",
            Self::Removed => "removed",
        }
    }
}

/// Why a Bond or Unbond changed nothing (D-220), in the order they are
/// checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StakeRefusal {
    NotOperator,
    KeyRemoved,
    ZeroAmount,
    InsufficientBalance,
    InsufficientBond,
}

/// One genesis validator's registration and bond (D-217).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenesisStake {
    pub validator: ValidatorId,
    pub operator: AccountId,
    pub bond: u64,
}

impl Exchange {
    /// The bond asset and the windows, on version 5 chains.
    fn window(&self) -> u64 {
        self.config
            .bonding()
            .map_or(u64::MAX, |b| b.evidence_window_ms)
    }

    /// Genesis registrations and bonds; the bonds count towards the bond
    /// asset's supply.
    pub fn genesis_stake(&mut self, stakes: &[GenesisStake]) -> Result<(), DecodeError> {
        let asset = self
            .config
            .bonding()
            .ok_or(DecodeError::Invalid("genesis bonds without bonding"))?
            .asset;
        for s in stakes {
            let total = self
                .supply_of(asset)
                .checked_add(s.bond)
                .ok_or(DecodeError::Invalid("genesis supply exceeds u64"))?;
            self.set_supply(asset, total);
            self.touch(Key::Registration(s.validator));
            self.stake.registrations.insert(s.validator, s.operator);
            self.set_bond(s.validator, s.bond);
        }
        Ok(())
    }

    fn set_bond(&mut self, validator: ValidatorId, amount: u64) {
        self.touch(Key::Bond(validator));
        if amount == 0 {
            self.stake.bonds.remove(&validator);
        } else {
            self.stake.bonds.insert(validator, amount);
        }
    }

    /// What `validator` has bonded.
    pub fn bonded(&self, validator: &ValidatorId) -> u64 {
        self.stake.bonds.get(validator).copied().unwrap_or(0)
    }

    /// What a registration of `validator` naming `operator` would do now,
    /// without doing it.
    pub fn check_registration(&self, validator: &ValidatorId) -> RegistrationOutcome {
        if self.is_caught(validator) {
            RegistrationOutcome::Removed
        } else if self.stake.registrations.contains_key(validator) {
            RegistrationOutcome::AlreadyRegistered
        } else {
            RegistrationOutcome::Registered
        }
    }

    /// Registers `validator` to `operator`, once (D-217, D-220).
    pub fn register(&mut self, validator: ValidatorId, operator: AccountId) -> RegistrationOutcome {
        let outcome = self.check_registration(&validator);
        if outcome == RegistrationOutcome::Registered {
            self.touch(Key::Registration(validator));
            self.stake.registrations.insert(validator, operator);
        }
        outcome
    }

    /// Bond (D-220): `amount` of `sender`'s available bond asset to
    /// `validator`'s bond. Checked in order: the sender operates it, the key
    /// was not caught, a positive amount, the balance.
    ///
    /// # Panics
    ///
    /// Never: a bond is part of the bond asset's supply, which fits `u64`.
    pub fn bond(
        &mut self,
        sender: AccountId,
        validator: ValidatorId,
        amount: u64,
    ) -> Result<(), StakeRefusal> {
        let Some(asset) = self.config.bonding().map(|b| b.asset) else {
            return Err(StakeRefusal::NotOperator);
        };
        if self.operator(&validator) != Some(sender) {
            return Err(StakeRefusal::NotOperator);
        }
        if self.is_caught(&validator) {
            return Err(StakeRefusal::KeyRemoved);
        }
        if amount == 0 {
            return Err(StakeRefusal::ZeroAmount);
        }
        if self.balance(&sender, asset).available < amount {
            return Err(StakeRefusal::InsufficientBalance);
        }
        self.debit(sender, asset, amount);
        let bonded = self
            .bonded(&validator)
            .checked_add(amount)
            .expect("bonds stay within the asset's supply");
        self.set_bond(validator, bonded);
        Ok(())
    }

    /// Unbond (D-220) at block time `now`: `amount` of `validator`'s bond to
    /// its unbonding funds asked at `now`, added to any asked in the same
    /// block. Checked in order: the sender operates it, a positive amount,
    /// the bond. Allowed while frozen; the funds stay frozen.
    ///
    /// # Panics
    ///
    /// Never: unbonding funds are part of the bond asset's supply.
    pub fn unbond(
        &mut self,
        sender: AccountId,
        validator: ValidatorId,
        amount: u64,
        now: u64,
    ) -> Result<(), StakeRefusal> {
        if self.operator(&validator) != Some(sender) {
            return Err(StakeRefusal::NotOperator);
        }
        if amount == 0 {
            return Err(StakeRefusal::ZeroAmount);
        }
        let bonded = self.bonded(&validator);
        if bonded < amount {
            return Err(StakeRefusal::InsufficientBond);
        }
        self.set_bond(validator, bonded - amount);
        self.touch(Key::Unbonding(validator, now));
        let funds = self.stake.unbonding.entry((validator, now)).or_insert(0);
        *funds = funds
            .checked_add(amount)
            .expect("unbonding funds stay within the asset's supply");
        Ok(())
    }

    /// When unbonding funds asked at `requested_at` may return:
    /// `max(requested_at, served_until) + U` (D-220).
    pub fn release_time(&self, validator: &ValidatorId, requested_at: u64) -> u64 {
        let unbonding = self.config.bonding().map_or(u64::MAX, |b| b.unbonding_ms);
        requested_at
            .max(self.served_until(validator))
            .saturating_add(unbonding)
    }

    /// Before a block's entries at time `now` (D-220): every unbonding entry,
    /// in key order, whose validator is in neither `member`'s sets, is not
    /// frozen, and whose release time has come returns to its operator's
    /// available balance. Returns what was released.
    ///
    /// # Panics
    ///
    /// Never: only a registered validator's operator unbonds.
    pub fn release_unbonded(
        &mut self,
        now: u64,
        member: impl Fn(&ValidatorId) -> bool,
    ) -> Vec<(ValidatorId, u64, u64)> {
        let Some(asset) = self.config.bonding().map(|b| b.asset) else {
            return Vec::new();
        };
        let due: Vec<(ValidatorId, u64, u64)> = self
            .stake
            .unbonding
            .iter()
            .filter(|&(&(v, at), _)| {
                !member(&v)
                    && !self.caught(&v).is_some_and(|c| self.frozen(c, now))
                    && now >= self.release_time(&v, at)
            })
            .map(|(&(v, at), &amount)| (v, at, amount))
            .collect();
        for &(v, at, amount) in &due {
            let operator = self
                .operator(&v)
                .expect("only a registered validator's operator unbonds");
            self.touch(Key::Unbonding(v, at));
            self.stake.unbonding.remove(&(v, at));
            self.credit(operator, asset, amount);
        }
        due
    }

    /// `validator`'s operator account, if registered.
    pub fn operator(&self, validator: &ValidatorId) -> Option<AccountId> {
        self.stake.registrations.get(validator).copied()
    }

    /// `validator`'s unbonding funds, by request time.
    pub fn unbonding_of(&self, validator: &ValidatorId) -> Vec<(u64, u64)> {
        self.stake
            .unbonding
            .range((*validator, 0)..=(*validator, u64::MAX))
            .map(|(&(_, at), &amount)| (at, amount))
            .collect()
    }

    /// Whether `validator` was caught: removed for good (D-219).
    pub fn is_caught(&self, validator: &ValidatorId) -> bool {
        self.stake.caught.contains_key(validator)
    }

    pub fn caught(&self, validator: &ValidatorId) -> Option<&Caught> {
        self.stake.caught.get(validator)
    }

    /// Every registered validator and its operator, in key order.
    pub fn registrations(&self) -> Vec<(ValidatorId, AccountId)> {
        self.stake
            .registrations
            .iter()
            .map(|(&v, &o)| (v, o))
            .collect()
    }

    /// Every caught key, in key order.
    pub fn caught_keys(&self) -> Vec<(ValidatorId, Caught)> {
        self.stake.caught.iter().map(|(&v, &c)| (v, c)).collect()
    }

    /// The bond asset's burnt total.
    pub fn burnt(&self, asset: AssetId) -> u64 {
        self.stake.burnt.get(&asset).copied().unwrap_or(0)
    }

    /// The end of the last epoch `validator` served.
    pub fn served_until(&self, validator: &ValidatorId) -> u64 {
        self.stake.served.get(validator).copied().unwrap_or(0)
    }

    /// An epoch's record, while within the evidence window.
    pub fn epoch_times(&self, epoch: EpochNumber) -> Option<&EpochTimes> {
        self.stake.epochs.get(&epoch.get())
    }

    /// The oldest epoch whose record is kept: evidence of anything older
    /// is refused (D-221: the claim journal keeps back to it).
    pub fn oldest_epoch(&self) -> Option<EpochNumber> {
        self.stake
            .epochs
            .keys()
            .next()
            .map(|&e| EpochNumber::new(e))
    }

    /// Writes the record of an epoch that just began (D-220).
    pub fn open_epoch(&mut self, epoch: EpochNumber, set_hash: Digest, total_power: u64) {
        self.touch(Key::Epoch(epoch.get()));
        self.stake.epochs.insert(
            epoch.get(),
            EpochTimes {
                set_hash,
                total_power,
                ended_at: 0,
            },
        );
    }

    /// Before a block at time `now`: drops records of epochs that ended more
    /// than the evidence window ago (D-220).
    pub fn prune_epochs(&mut self, now: u64) {
        let window = self.window();
        let stale: Vec<u64> = self
            .stake
            .epochs
            .iter()
            .filter(|(_, e)| e.ended_at != 0 && now.saturating_sub(e.ended_at) > window)
            .map(|(&e, _)| e)
            .collect();
        for e in stale {
            self.touch(Key::Epoch(e));
            self.stake.epochs.remove(&e);
        }
    }

    /// Catches `validator`, whose offence was signed in `epoch` with
    /// `power` of `total`, at block time `now`, and slashes every frozen
    /// key to its rate. Returns this key's slash and rate.
    pub fn catch(
        &mut self,
        validator: ValidatorId,
        epoch: EpochNumber,
        power: u64,
        total: u64,
        now: u64,
    ) -> (u64, u32) {
        let offence_time = self.epoch_times(epoch).map_or(0, |e| e.ended_at);
        let base = self
            .bonded(&validator)
            .saturating_add(self.unbonding_of(&validator).iter().map(|&(_, a)| a).sum());
        self.touch(Key::Caught(validator));
        self.stake.caught.insert(
            validator,
            Caught {
                epoch: epoch.get(),
                power,
                total,
                offence_time,
                base,
                rate_ppb: 0,
                slashed: 0,
            },
        );
        let slashed = self.raise(now);
        let rate = self.stake.caught[&validator].rate_ppb;
        (slashed.get(&validator).copied().unwrap_or(0), rate)
    }

    /// At the boundary block of `epoch`, at time `now` (D-220): the epoch
    /// ends, its members served until now, its offences get their time,
    /// and rates are raised.
    pub fn close_epoch(&mut self, epoch: EpochNumber, now: u64, members: &[ValidatorId]) {
        if let Some(mut times) = self.stake.epochs.get(&epoch.get()).copied() {
            self.touch(Key::Epoch(epoch.get()));
            times.ended_at = now;
            self.stake.epochs.insert(epoch.get(), times);
        }
        for &v in members {
            self.touch(Key::Served(v));
            self.stake.served.insert(v, now);
        }
        let open: Vec<ValidatorId> = self
            .stake
            .caught
            .iter()
            .filter(|(_, c)| c.epoch == epoch.get() && c.offence_time == 0)
            .map(|(&v, _)| v)
            .collect();
        for v in open {
            self.touch(Key::Caught(v));
            if let Some(c) = self.stake.caught.get_mut(&v) {
                c.offence_time = now;
            }
        }
        self.raise(now);
    }

    /// Whether a caught key is still frozen at `now` (D-220): its epoch is
    /// current, or it ended less than twice the window ago.
    pub fn frozen(&self, c: &Caught, now: u64) -> bool {
        c.offence_time == 0 || now < c.offence_time.saturating_add(2 * self.window())
    }

    /// Raises every frozen key's rate to its correlated rate, never lower,
    /// in key order, and burns what each owes (D-219, D-220). Returns each
    /// slash.
    fn raise(&mut self, now: u64) -> BTreeMap<ValidatorId, u64> {
        let window = self.window();
        let time = |c: &Caught| {
            if c.offence_time == 0 {
                now
            } else {
                c.offence_time
            }
        };
        let all: Vec<(ValidatorId, Caught)> = self.caught_keys();
        let mut slashed = BTreeMap::new();
        for &(v, c) in &all {
            if !self.frozen(&c, now) {
                continue;
            }
            let s: u128 = all
                .iter()
                .filter(|(_, o)| time(o).abs_diff(time(&c)) <= window)
                .map(|(_, o)| o.share())
                .sum();
            let rate = (s * u128::from(MULTIPLIER)).clamp(u128::from(FLOOR_PPB), u128::from(PPB));
            let rate = u32::try_from(rate)
                .expect("at most a billion")
                .max(c.rate_ppb);
            let target = u64::try_from(u128::from(c.base) * u128::from(rate) / u128::from(PPB))
                .expect("at most the base");
            let owed = target.saturating_sub(c.slashed);
            self.touch(Key::Caught(v));
            if let Some(entry) = self.stake.caught.get_mut(&v) {
                entry.rate_ppb = rate;
                entry.slashed = target;
            }
            if owed > 0 {
                self.burn_from(v, owed);
            }
            slashed.insert(v, owed);
        }
        slashed
    }

    /// Takes `amount` from `validator`'s bond, then from its unbonding funds
    /// oldest first, and burns it (D-220).
    fn burn_from(&mut self, validator: ValidatorId, amount: u64) {
        let Some(asset) = self.config.bonding().map(|b| b.asset) else {
            return;
        };
        let bond = self.bonded(&validator);
        let first = bond.min(amount);
        self.set_bond(validator, bond - first);
        let mut left = amount - first;
        for (at, funds) in self.unbonding_of(&validator) {
            if left == 0 {
                break;
            }
            let cut = funds.min(left);
            left -= cut;
            self.touch(Key::Unbonding(validator, at));
            if funds == cut {
                self.stake.unbonding.remove(&(validator, at));
            } else {
                self.stake.unbonding.insert((validator, at), funds - cut);
            }
        }
        let taken = amount - left;
        let supply = self.supply_of(asset).saturating_sub(taken);
        self.set_supply(asset, supply);
        self.touch(Key::Burnt(asset));
        *self.stake.burnt.entry(asset).or_insert(0) += taken;
    }

    // ---- elements and snapshot ----

    pub(super) fn stake_element(&self, key: Key) -> Option<Vec<u8>> {
        let s = &self.stake;
        match key {
            Key::Registration(v) => s
                .registrations
                .get(&v)
                .map(|o| element::stake(element::REGISTRATION, &[&v, o])),
            Key::Bond(v) => s
                .bonds
                .get(&v)
                .map(|b| element::stake(element::BOND, &[&v, b])),
            Key::Unbonding(v, at) => s
                .unbonding
                .get(&(v, at))
                .map(|a| element::stake(element::UNBONDING, &[&v, &at, a])),
            Key::Caught(v) => s.caught.get(&v).map(|c| {
                element::stake(
                    element::CAUGHT,
                    &[
                        &v,
                        &c.epoch,
                        &c.power,
                        &c.total,
                        &c.offence_time,
                        &c.base,
                        &c.rate_ppb,
                        &c.slashed,
                    ],
                )
            }),
            Key::Served(v) => s
                .served
                .get(&v)
                .map(|t| element::stake(element::SERVED, &[&v, t])),
            Key::Burnt(asset) => s
                .burnt
                .get(&asset)
                .map(|b| element::stake(element::BURNT, &[&asset, b])),
            Key::Epoch(e) => s.epochs.get(&e).map(|t| {
                element::stake(
                    element::EPOCH,
                    &[&e, &t.set_hash, &t.total_power, &t.ended_at],
                )
            }),
            _ => None,
        }
    }

    /// Every stake key, in snapshot order (tag order, then key order).
    pub(super) fn stake_keys(&self) -> Vec<Key> {
        let s = &self.stake;
        let mut keys: Vec<Key> = Vec::new();
        keys.extend(s.registrations.keys().map(|&v| Key::Registration(v)));
        keys.extend(s.bonds.keys().map(|&v| Key::Bond(v)));
        keys.extend(s.unbonding.keys().map(|&(v, at)| Key::Unbonding(v, at)));
        keys.extend(s.caught.keys().map(|&v| Key::Caught(v)));
        keys.extend(s.served.keys().map(|&v| Key::Served(v)));
        keys.extend(s.burnt.keys().map(|&a| Key::Burnt(a)));
        keys.extend(s.epochs.keys().map(|&e| Key::Epoch(e)));
        keys
    }

    /// The stake section of a version 5 snapshot (D-220): the seven kinds in
    /// tag order, each `u32`-counted in key order, each element without its
    /// tag.
    ///
    /// # Panics
    ///
    /// If a count exceeds `u32::MAX`, which state never reaches.
    pub fn encode_stake(&self, out: &mut Vec<u8>) {
        let keys = self.stake_keys();
        for tag in element::REGISTRATION..=element::EPOCH {
            let items: Vec<Vec<u8>> = keys
                .iter()
                .filter_map(|&k| self.stake_element(k))
                .filter(|e| e[0] == tag)
                .collect();
            u32::try_from(items.len())
                .expect("state counts fit u32")
                .encode_into(out);
            for item in items {
                out.extend_from_slice(&item[1..]);
            }
        }
    }

    /// Reads [`Exchange::encode_stake`] into this state, before its
    /// accumulator is recomputed.
    pub(super) fn decode_stake(&mut self, r: &mut Reader<'_>) -> Result<(), DecodeError> {
        let bad = || DecodeError::Invalid("stake not canonical");
        let s = &mut self.stake;
        for _ in 0..r.seq_len()? {
            let v = ValidatorId::decode(r)?;
            let o = AccountId::decode(r)?;
            if s.registrations
                .last_key_value()
                .is_some_and(|(l, _)| *l >= v)
            {
                return Err(bad());
            }
            s.registrations.insert(v, o);
        }
        for _ in 0..r.seq_len()? {
            let v = ValidatorId::decode(r)?;
            let b = u64::decode(r)?;
            if b == 0 || s.bonds.last_key_value().is_some_and(|(l, _)| *l >= v) {
                return Err(bad());
            }
            s.bonds.insert(v, b);
        }
        for _ in 0..r.seq_len()? {
            let k = (ValidatorId::decode(r)?, u64::decode(r)?);
            let a = u64::decode(r)?;
            if a == 0 || s.unbonding.last_key_value().is_some_and(|(l, _)| *l >= k) {
                return Err(bad());
            }
            s.unbonding.insert(k, a);
        }
        for _ in 0..r.seq_len()? {
            let v = ValidatorId::decode(r)?;
            let c = Caught {
                epoch: u64::decode(r)?,
                power: u64::decode(r)?,
                total: u64::decode(r)?,
                offence_time: u64::decode(r)?,
                base: u64::decode(r)?,
                rate_ppb: u32::decode(r)?,
                slashed: u64::decode(r)?,
            };
            if c.total == 0
                || c.slashed > c.base
                || u64::from(c.rate_ppb) > PPB
                || s.caught.last_key_value().is_some_and(|(l, _)| *l >= v)
            {
                return Err(bad());
            }
            s.caught.insert(v, c);
        }
        for _ in 0..r.seq_len()? {
            let v = ValidatorId::decode(r)?;
            let t = u64::decode(r)?;
            if s.served.last_key_value().is_some_and(|(l, _)| *l >= v) {
                return Err(bad());
            }
            s.served.insert(v, t);
        }
        for _ in 0..r.seq_len()? {
            let a = AssetId::decode(r)?;
            let b = u64::decode(r)?;
            if b == 0 || s.burnt.last_key_value().is_some_and(|(l, _)| *l >= a) {
                return Err(bad());
            }
            s.burnt.insert(a, b);
        }
        for _ in 0..r.seq_len()? {
            let e = u64::decode(r)?;
            let t = EpochTimes {
                set_hash: Digest::decode(r)?,
                total_power: u64::decode(r)?,
                ended_at: u64::decode(r)?,
            };
            if t.total_power == 0 || s.epochs.last_key_value().is_some_and(|(l, _)| *l >= e) {
                return Err(bad());
            }
            s.epochs.insert(e, t);
        }
        Ok(())
    }

    /// What the bond asset's conservation counts beyond balances: bonds and
    /// unbonding funds (D-220).
    pub(super) fn stake_held(&self) -> Option<(AssetId, u128)> {
        let asset = self.config.bonding()?.asset;
        let held: u128 = self
            .stake
            .bonds
            .values()
            .map(|&b| u128::from(b))
            .sum::<u128>()
            + self
                .stake
                .unbonding
                .values()
                .map(|&a| u128::from(a))
                .sum::<u128>();
        Some((asset, held))
    }

    /// Hash of a set's entries for an epoch record, from the executor.
    pub fn set_hash_of(
        hasher: &impl Hasher,
        epoch: EpochNumber,
        entries: &[sagittarius_types::ValidatorEntry],
    ) -> Digest {
        sagittarius_types::entries_hash(hasher, epoch, entries)
    }
}

/// Encodes into an existing buffer (a short name for `Encode::encode`).
trait EncodeInto {
    fn encode_into(&self, out: &mut Vec<u8>);
}

impl<T: sagittarius_types::Encode> EncodeInto for T {
    fn encode_into(&self, out: &mut Vec<u8>) {
        self.encode(out);
    }
}
