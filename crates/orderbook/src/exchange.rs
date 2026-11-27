//! The exchange state and its transitions (D-111 to D-118, D-120).
//!
//! Every change goes through a few helpers that record the element it
//! replaces; [`Exchange::commit`] then updates the accumulator once per
//! changed item, so an account touched a hundred times in a block costs two
//! element hashes, not two hundred.

use std::collections::{BTreeMap, BTreeSet};

mod stake;
pub use stake::{
    Caught, EpochTimes, FLOOR_PPB, GenesisStake, MULTIPLIER, PPB, RegistrationOutcome, StakeRefusal,
};

use sagittarius_execution::{LtHash16, StateTree};
use sagittarius_types::{
    AccountId, Decode, DecodeError, DecodeLimits, Encode, Hasher, PublicKeyBytes, Reader,
    ValidatorId,
};

use crate::action::{Action, Phase};
use crate::book::{Ladder, Resting};
use crate::config::{Config, Market, fee};
use crate::element;
use crate::receipt::{ActionResult, End, Fill, Reason};
use crate::types::{AssetId, MarketId, OrderId, Side, Tif};
use crate::wallet::{AGENT_LIFETIME_MS, AgentRecord, MAX_AGENTS, WalletOutcome, valid_name};

/// Snapshot format version (D-100; version 1 is the toy executor's).
pub const SNAPSHOT_VERSION: u8 = 2;
/// The same contents followed by the system section, on protocol version 2
/// chains (D-164; version 3 is the toy executor's).
pub const SNAPSHOT_VERSION_SYSTEM: u8 = 4;
/// The contents, the agents, then the system section, on protocol version 4
/// chains (D-212).
pub const SNAPSHOT_VERSION_AGENTS: u8 = 5;
/// The contents, the agents, the stake section, then the system section, on
/// protocol version 5 chains (D-220).
pub const SNAPSHOT_VERSION_STAKE: u8 = 6;

const SUPPLY_BOUND: &str = "supply bounds every balance";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Balance {
    pub available: u64,
    pub locked: u64,
}

impl Balance {
    fn is_zero(self) -> bool {
        self.available == 0 && self.locked == 0
    }
}

/// A resting order as the read API shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderView {
    pub market: MarketId,
    pub side: Side,
    pub owner: AccountId,
    pub price: u64,
    pub remaining: u64,
}

/// A transaction that passed admission (signature, nonce, body; D-61), with
/// its position in the block's payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admitted {
    pub tx_index: u32,
    pub sender: AccountId,
    pub actions: Vec<Action>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OrderRef {
    market: MarketId,
    side: Side,
    price: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Nonce(AccountId),
    Balance(AccountId, AssetId),
    Supply(AssetId),
    Order(OrderId),
    Agent(AccountId, PublicKeyBytes),
    // Version 5 (D-220), in tag order.
    Registration(ValidatorId),
    Bond(ValidatorId),
    Unbonding(ValidatorId, u64),
    Caught(ValidatorId),
    Served(ValidatorId),
    Burnt(AssetId),
    Epoch(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exchange {
    config: Config,
    nonces: BTreeMap<AccountId, u64>,
    balances: BTreeMap<(AccountId, AssetId), Balance>,
    supply: BTreeMap<AssetId, u64>,
    books: BTreeMap<MarketId, [Ladder; 2]>,
    index: BTreeMap<OrderId, OrderRef>,
    open: BTreeMap<AccountId, u32>,
    /// Resting orders by owner (D-132): a read index, not part of the state
    /// root.
    by_owner: BTreeSet<(AccountId, OrderId)>,
    /// Agent keys of wallet accounts (D-209, D-212), version 4.
    agents: BTreeMap<(AccountId, PublicKeyBytes), AgentRecord>,
    /// Bonds, caught keys and epoch records (D-220), version 5.
    stake: stake::Stake,
    acc: LtHash16,
    /// The commitment version 2 tree over the same elements (D-202,
    /// D-204), updated with the accumulator.
    tree: StateTree,
    /// Items changed since the last commit, with the element each had then.
    dirty: BTreeMap<Key, Option<Vec<u8>>>,
    /// The time of the block being executed (D-220: unbonding funds are
    /// dated by it). Not state.
    clock: Clock,
}

/// The block time execution runs at; not state, so it compares equal
/// whatever it holds (a restored exchange equals the one it came from).
#[derive(Clone, Copy, Debug, Default)]
struct Clock(u64);

impl PartialEq for Clock {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Clock {}

impl Exchange {
    /// An empty exchange: no balances, no orders.
    pub fn new(config: Config) -> Self {
        let books = config
            .markets()
            .map(|m| (m.id, [Ladder::default(), Ladder::default()]))
            .collect();
        Self {
            config,
            nonces: BTreeMap::new(),
            balances: BTreeMap::new(),
            supply: BTreeMap::new(),
            books,
            index: BTreeMap::new(),
            open: BTreeMap::new(),
            by_owner: BTreeSet::new(),
            agents: BTreeMap::new(),
            stake: stake::Stake::default(),
            acc: LtHash16::default(),
            tree: StateTree::new(),
            dirty: BTreeMap::new(),
            clock: Clock::default(),
        }
    }

    /// Sets the time of the block about to execute (D-220).
    pub fn set_time(&mut self, now: u64) {
        self.clock = Clock(now);
    }

    /// The state after the genesis balances `(account, asset, amount)`,
    /// strictly ascending, every amount positive, every asset known, every
    /// supply within `u64`.
    pub fn genesis(
        config: Config,
        hasher: &impl Hasher,
        balances: &[(AccountId, AssetId, u64)],
    ) -> Result<Self, DecodeError> {
        if !balances
            .windows(2)
            .all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1))
        {
            return Err(DecodeError::Invalid("genesis balances out of order"));
        }
        let mut state = Self::new(config);
        for &(account, asset, amount) in balances {
            if amount == 0 {
                return Err(DecodeError::Invalid("zero genesis balance"));
            }
            if state.config.asset(asset).is_none() {
                return Err(DecodeError::Invalid("genesis balance of an unknown asset"));
            }
            let total = state
                .supply_of(asset)
                .checked_add(amount)
                .ok_or(DecodeError::Invalid("genesis supply exceeds u64"))?;
            state.set_supply(asset, total);
            state.credit(account, asset, amount);
        }
        state.commit(hasher);
        Ok(state)
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    // ---- reads ----

    /// Next expected nonce; 0 for an unknown account.
    pub fn nonce(&self, account: &AccountId) -> u64 {
        self.nonces.get(account).copied().unwrap_or(0)
    }

    pub fn balance(&self, account: &AccountId, asset: AssetId) -> Balance {
        self.balances
            .get(&(*account, asset))
            .copied()
            .unwrap_or_default()
    }

    pub fn supply_of(&self, asset: AssetId) -> u64 {
        self.supply.get(&asset).copied().unwrap_or(0)
    }

    pub fn order(&self, id: OrderId) -> Option<OrderView> {
        let r = self.index.get(&id)?;
        let resting = self.ladder(r.market, r.side).get(r.side, r.price, id)?;
        Some(OrderView {
            market: r.market,
            side: r.side,
            owner: resting.owner,
            price: resting.price,
            remaining: resting.remaining,
        })
    }

    /// Resting orders of an account.
    pub fn open_orders(&self, account: &AccountId) -> u32 {
        self.open.get(account).copied().unwrap_or(0)
    }

    /// `(price, lots)` per level of one side, best first; empty for an
    /// unknown market.
    pub fn depth(&self, market: MarketId, side: Side) -> Vec<(u64, u64)> {
        self.books
            .get(&market)
            .map(|b| b[side.index()].depth(side))
            .unwrap_or_default()
    }

    /// At most `levels` `(price, lots)` levels of one side, best first.
    pub fn depth_top(&self, market: MarketId, side: Side, levels: usize) -> Vec<(u64, u64)> {
        self.books
            .get(&market)
            .map(|b| b[side.index()].depth_top(side, levels))
            .unwrap_or_default()
    }

    /// An account's balances, by asset, without zero entries.
    pub fn balances_of(&self, account: &AccountId) -> Vec<(AssetId, Balance)> {
        self.balances
            .range((*account, AssetId(0))..=(*account, AssetId(u32::MAX)))
            .map(|(&(_, asset), b)| (asset, *b))
            .collect()
    }

    /// At most `limit` of an account's resting orders with IDs above
    /// `after`, oldest first (D-132).
    pub fn orders_of(
        &self,
        account: &AccountId,
        after: Option<OrderId>,
        limit: usize,
    ) -> Vec<(OrderId, OrderView)> {
        let start = after.map_or(
            std::ops::Bound::Included((*account, OrderId::new(0, 0, 0))),
            |a| std::ops::Bound::Excluded((*account, a)),
        );
        let end = std::ops::Bound::Included((*account, OrderId::new(u64::MAX, u32::MAX, u16::MAX)));
        self.by_owner
            .range((start, end))
            .take(limit)
            .filter_map(|&(_, id)| self.order(id).map(|o| (id, o)))
            .collect()
    }

    /// Resting orders of one side, best first.
    pub fn orders(&self, market: MarketId, side: Side) -> Vec<(OrderId, Resting)> {
        self.books
            .get(&market)
            .map(|b| b[side.index()].iter().map(|(id, r)| (id, *r)).collect())
            .unwrap_or_default()
    }

    /// `agent`'s record for `account`, expired or not.
    pub fn agent(&self, account: &AccountId, agent: &PublicKeyBytes) -> Option<&AgentRecord> {
        self.agents.get(&(*account, *agent))
    }

    /// An account's agents, by key.
    pub fn agents_of(&self, account: &AccountId) -> Vec<(PublicKeyBytes, AgentRecord)> {
        self.agents
            .range(agent_range(account))
            .map(|((_, k), r)| (*k, r.clone()))
            .collect()
    }

    /// The multiset hash of every element, as of the last commit.
    pub fn accumulator(&self) -> &LtHash16 {
        &self.acc
    }

    /// The commitment version 2 tree (D-202), as of the last commit. A
    /// clone keeps this version whatever later blocks change.
    pub fn tree(&self) -> &StateTree {
        &self.tree
    }

    /// Changes not yet in the accumulator.
    pub fn pending(&self) -> usize {
        self.dirty.len()
    }

    // ---- transitions ----

    /// Advances `account`'s nonce by one (admission, D-61).
    ///
    /// # Panics
    ///
    /// At `u64::MAX`, which no sender can reach.
    pub fn advance_nonce(&mut self, account: AccountId) {
        self.touch(Key::Nonce(account));
        let nonce = self.nonces.entry(account).or_insert(0);
        *nonce = nonce.checked_add(1).expect("nonces never reach u64::MAX");
    }

    /// Approves `agent` for `account` at block time `now` (D-212): the
    /// account's expired agents go first; an agent already approved is
    /// replaced; otherwise `MAX_AGENTS` live agents refuse a new one.
    pub fn approve_agent(
        &mut self,
        account: AccountId,
        agent: PublicKeyBytes,
        approval: u64,
        name: Vec<u8>,
        now: u64,
    ) -> WalletOutcome {
        let expired: Vec<PublicKeyBytes> = self
            .agents
            .range(agent_range(&account))
            .filter(|(_, r)| r.expires_at <= now)
            .map(|((_, k), _)| *k)
            .collect();
        for key in expired {
            self.touch(Key::Agent(account, key));
            self.agents.remove(&(account, key));
        }
        if !self.agents.contains_key(&(account, agent))
            && self.agents.range(agent_range(&account)).count() >= MAX_AGENTS
        {
            return WalletOutcome::TooManyAgents;
        }
        self.touch(Key::Agent(account, agent));
        self.agents.insert(
            (account, agent),
            AgentRecord {
                approval,
                expires_at: now.saturating_add(AGENT_LIFETIME_MS),
                nonce: 0,
                name,
            },
        );
        WalletOutcome::Approved
    }

    /// Removes `agent`'s record for `account`.
    pub fn revoke_agent(&mut self, account: AccountId, agent: PublicKeyBytes) -> WalletOutcome {
        if !self.agents.contains_key(&(account, agent)) {
            return WalletOutcome::UnknownAgent;
        }
        self.touch(Key::Agent(account, agent));
        self.agents.remove(&(account, agent));
        WalletOutcome::Revoked
    }

    /// Advances an approved agent's nonce by one (admission).
    ///
    /// # Panics
    ///
    /// If the agent has no record, which admission checks first, or at
    /// `u64::MAX`.
    pub fn advance_agent_nonce(&mut self, account: AccountId, agent: PublicKeyBytes) {
        self.touch(Key::Agent(account, agent));
        let record = self
            .agents
            .get_mut(&(account, agent))
            .expect("admission found the agent");
        record.nonce = record
            .nonce
            .checked_add(1)
            .expect("nonces never reach u64::MAX");
    }

    /// Applies a block's admitted transactions in the D-112 phases and
    /// commits the accumulator. Returns one result per action, in each
    /// transaction's action order.
    ///
    /// # Panics
    ///
    /// If a transaction holds more than `u16::MAX` actions; decoded bodies
    /// hold at most 16.
    pub fn execute(
        &mut self,
        hasher: &impl Hasher,
        height: u64,
        txs: &[Admitted],
    ) -> Vec<Vec<ActionResult>> {
        let mut results: Vec<Vec<Option<ActionResult>>> =
            txs.iter().map(|t| vec![None; t.actions.len()]).collect();
        for phase in [Phase::Funds, Phase::Makers, Phase::Takers] {
            for (tx, slots) in txs.iter().zip(results.iter_mut()) {
                for (j, (action, slot)) in tx.actions.iter().zip(slots.iter_mut()).enumerate() {
                    if action.phase() == phase {
                        let index = u16::try_from(j).expect("bodies hold at most 16 actions");
                        let id = OrderId::new(height, tx.tx_index, index);
                        *slot = Some(self.apply(id, tx.sender, action));
                    }
                }
            }
        }
        self.commit(hasher);
        results
            .into_iter()
            .map(|r| {
                r.into_iter()
                    .map(|x| x.expect("every action runs in its phase"))
                    .collect()
            })
            .collect()
    }

    /// One action, at the position `id`.
    pub fn apply(&mut self, id: OrderId, sender: AccountId, action: &Action) -> ActionResult {
        match *action {
            Action::Place {
                market,
                side,
                price,
                size,
                tif,
            } => self.place(id, sender, market, side, price, size, tif),
            Action::Cancel { market, order } => self.cancel(sender, market, order),
            Action::Transfer { asset, to, amount } => self.transfer(sender, asset, to, amount),
            Action::Mint { asset, to, amount } => self.mint(sender, asset, to, amount),
            Action::Bond { validator, amount } => {
                stake_result(self.bond(sender, validator, amount))
            }
            Action::Unbond { validator, amount } => {
                let now = self.clock.0;
                stake_result(self.unbond(sender, validator, amount, now))
            }
        }
    }

    /// Brings the accumulator and the tree up to date with every change
    /// since the last commit: one accumulator update and one tree path per
    /// changed item.
    ///
    /// # Panics
    ///
    /// Never: every changed item has an element before or after, and every
    /// element has a key.
    pub fn commit(&mut self, hasher: &impl Hasher) {
        let mut changes: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::with_capacity(self.dirty.len());
        for (key, old) in std::mem::take(&mut self.dirty) {
            let new = self.element(key);
            if old == new {
                continue;
            }
            if let Some(old) = &old {
                self.acc.remove(hasher, old);
            }
            if let Some(new) = &new {
                self.acc.add(hasher, new);
            }
            let named = new
                .as_deref()
                .or(old.as_deref())
                .expect("a change has an element");
            let tree_key = element::key(named)
                .expect("state elements have keys")
                .to_vec();
            changes.push((tree_key, new));
        }
        self.tree.apply(
            hasher,
            changes.iter().map(|(k, e)| (k.as_slice(), e.as_deref())),
        );
    }

    fn mint(
        &mut self,
        sender: AccountId,
        asset: AssetId,
        to: AccountId,
        amount: u64,
    ) -> ActionResult {
        if self.config.faucet() != Some(sender) {
            return ActionResult::Rejected(Reason::Unauthorized);
        }
        if self.config.asset(asset).is_none() {
            return ActionResult::Rejected(Reason::UnknownAsset);
        }
        if amount == 0 {
            return ActionResult::Rejected(Reason::ZeroAmount);
        }
        let Some(total) = self.supply_of(asset).checked_add(amount) else {
            return ActionResult::Rejected(Reason::Overflow);
        };
        self.set_supply(asset, total);
        self.credit(to, asset, amount);
        ActionResult::Done
    }

    fn transfer(
        &mut self,
        sender: AccountId,
        asset: AssetId,
        to: AccountId,
        amount: u64,
    ) -> ActionResult {
        if self.config.asset(asset).is_none() {
            return ActionResult::Rejected(Reason::UnknownAsset);
        }
        if amount == 0 {
            return ActionResult::Rejected(Reason::ZeroAmount);
        }
        if self.balance(&sender, asset).available < amount {
            return ActionResult::Rejected(Reason::InsufficientBalance);
        }
        if to != sender {
            self.debit(sender, asset, amount);
            self.credit(to, asset, amount);
        }
        ActionResult::Done
    }

    fn cancel(&mut self, sender: AccountId, market: MarketId, order: OrderId) -> ActionResult {
        match self.order(order) {
            Some(view) if view.market == market => {
                if view.owner != sender {
                    return ActionResult::Rejected(Reason::NotOwner);
                }
                self.remove_resting(order);
                ActionResult::Done
            }
            _ => ActionResult::Rejected(Reason::UnknownOrder),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        id: OrderId,
        sender: AccountId,
        market: MarketId,
        side: Side,
        price: u64,
        lots: u64,
        tif: Tif,
    ) -> ActionResult {
        let Some(m) = self.config.market(market).copied() else {
            return ActionResult::Rejected(Reason::UnknownMarket);
        };
        if price == 0 || lots < m.min_lots {
            return ActionResult::Rejected(Reason::TooSmall);
        }
        let (Some(base), Some(quote)) = (m.base_amount(lots), m.quote_amount(price, lots)) else {
            return ActionResult::Rejected(Reason::Overflow);
        };
        let limits = self.config.limits();
        if tif != Tif::Ioc {
            if self.open_orders(&sender) >= limits.max_open_per_account {
                return ActionResult::Rejected(Reason::TooManyOrders);
            }
            if self.ladder(market, side).len() >= limit_len(limits.max_orders_per_side) {
                return ActionResult::Rejected(Reason::BookFull);
            }
        }
        let best = self.ladder(market, side.opposite()).best();
        if tif == Tif::PostOnly && best.is_some_and(|(_, r)| side.crosses(price, r.price)) {
            return ActionResult::Rejected(Reason::WouldTake);
        }
        let (asset, amount) = match side {
            Side::Bid => (m.quote, quote),
            Side::Ask => (m.base, base),
        };
        if self.balance(&sender, asset).available < amount {
            return ActionResult::Rejected(Reason::InsufficientBalance);
        }
        self.lock(sender, asset, amount);

        let mut remaining = lots;
        let mut fills = Vec::new();
        let mut touched = 0u32;
        while remaining > 0 && touched < limits.match_limit {
            let Some((maker_id, maker)) = self.ladder(market, side.opposite()).best() else {
                break;
            };
            if !side.crosses(price, maker.price) {
                break;
            }
            touched += 1;
            if maker.owner == sender {
                self.remove_resting(maker_id);
                fills.push(Fill {
                    maker_order: maker_id,
                    maker: maker.owner,
                    price: maker.price,
                    size: 0,
                    taker_fee: 0,
                    maker_fee: 0,
                });
                continue;
            }
            let traded = remaining.min(maker.remaining);
            fills.push(self.settle(&m, side, sender, price, maker_id, maker, traded));
            remaining -= traded;
        }

        let filled = lots - remaining;
        let (rested, end) = if remaining == 0 {
            (0, End::Done)
        } else if touched >= limits.match_limit {
            self.release(&m, sender, side, price, remaining);
            (0, End::MatchLimit)
        } else if tif == Tif::Ioc {
            self.release(&m, sender, side, price, remaining);
            (0, End::IocCancelled)
        } else {
            self.rest(market, side, id, sender, price, remaining);
            (remaining, End::Done)
        };
        ActionResult::Placed {
            order: id,
            filled,
            rested,
            fills,
            end,
        }
    }

    /// Trades `lots` between the incoming order and a resting one, at the
    /// resting price (D-115).
    #[allow(clippy::too_many_arguments)]
    fn settle(
        &mut self,
        m: &Market,
        side: Side,
        taker: AccountId,
        limit: u64,
        maker_id: OrderId,
        maker: Resting,
        lots: u64,
    ) -> Fill {
        let base = m.base_amount(lots).expect("within the checked size");
        let quote = m
            .quote_amount(maker.price, lots)
            .expect("within the maker's lock");
        let fees = self.config.fee_account();

        self.touch(Key::Order(maker_id));
        let maker_side = side.opposite();
        let left =
            self.ladder_mut(m.id, maker_side)
                .reduce(maker_side, maker.price, maker_id, lots);
        if left == 0 {
            self.index.remove(&maker_id);
            self.close(maker.owner, maker_id);
        }

        let (taker_fee, maker_fee) = match side {
            Side::Bid => {
                let reserved = m
                    .quote_amount(limit, lots)
                    .expect("within the taker's lock");
                self.spend_locked(maker.owner, m.base, base);
                self.unlock(taker, m.quote, reserved);
                self.debit(taker, m.quote, quote);
                let taker_fee = fee(base, m.taker_fee_bps);
                let maker_fee = fee(quote, m.maker_fee_bps);
                self.credit(taker, m.base, base - taker_fee);
                self.credit(maker.owner, m.quote, quote - maker_fee);
                self.credit(fees, m.base, taker_fee);
                self.credit(fees, m.quote, maker_fee);
                (taker_fee, maker_fee)
            }
            Side::Ask => {
                self.spend_locked(taker, m.base, base);
                self.spend_locked(maker.owner, m.quote, quote);
                let taker_fee = fee(quote, m.taker_fee_bps);
                let maker_fee = fee(base, m.maker_fee_bps);
                self.credit(taker, m.quote, quote - taker_fee);
                self.credit(maker.owner, m.base, base - maker_fee);
                self.credit(fees, m.quote, taker_fee);
                self.credit(fees, m.base, maker_fee);
                (taker_fee, maker_fee)
            }
        };
        Fill {
            maker_order: maker_id,
            maker: maker.owner,
            price: maker.price,
            size: lots,
            taker_fee,
            maker_fee,
        }
    }

    fn rest(
        &mut self,
        market: MarketId,
        side: Side,
        id: OrderId,
        owner: AccountId,
        price: u64,
        remaining: u64,
    ) {
        self.touch(Key::Order(id));
        self.ladder_mut(market, side).insert(
            side,
            id,
            Resting {
                owner,
                price,
                remaining,
            },
        );
        self.index.insert(
            id,
            OrderRef {
                market,
                side,
                price,
            },
        );
        *self.open.entry(owner).or_insert(0) += 1;
        self.by_owner.insert((owner, id));
    }

    /// Removes a resting order and releases its lock.
    fn remove_resting(&mut self, id: OrderId) {
        let r = *self
            .index
            .get(&id)
            .expect("only resting orders are removed");
        self.touch(Key::Order(id));
        let resting = self
            .ladder_mut(r.market, r.side)
            .remove(r.side, r.price, id)
            .expect("the index matches the book");
        self.index.remove(&id);
        self.close(resting.owner, id);
        let m = *self
            .config
            .market(r.market)
            .expect("orders rest in known markets");
        self.release(&m, resting.owner, r.side, resting.price, resting.remaining);
    }

    /// Unlocks what an order at `price` holds for `lots`.
    fn release(&mut self, m: &Market, owner: AccountId, side: Side, price: u64, lots: u64) {
        match side {
            Side::Bid => {
                let amount = m
                    .quote_amount(price, lots)
                    .expect("within the order's lock");
                self.unlock(owner, m.quote, amount);
            }
            Side::Ask => {
                let amount = m.base_amount(lots).expect("within the order's lock");
                self.unlock(owner, m.base, amount);
            }
        }
    }

    fn close(&mut self, owner: AccountId, id: OrderId) {
        self.by_owner.remove(&(owner, id));
        let count = self
            .open
            .get_mut(&owner)
            .expect("open counts cover every order");
        *count -= 1;
        if *count == 0 {
            self.open.remove(&owner);
        }
    }

    // ---- balance helpers: each records the element it replaces ----

    fn update(&mut self, account: AccountId, asset: AssetId, f: impl FnOnce(&mut Balance)) {
        self.touch(Key::Balance(account, asset));
        let mut b = self.balance(&account, asset);
        f(&mut b);
        if b.is_zero() {
            self.balances.remove(&(account, asset));
        } else {
            self.balances.insert((account, asset), b);
        }
    }

    fn credit(&mut self, account: AccountId, asset: AssetId, amount: u64) {
        if amount > 0 {
            self.update(account, asset, |b| {
                b.available = b.available.checked_add(amount).expect(SUPPLY_BOUND);
            });
        }
    }

    fn debit(&mut self, account: AccountId, asset: AssetId, amount: u64) {
        if amount > 0 {
            self.update(account, asset, |b| {
                b.available = b.available.checked_sub(amount).expect("checked before");
            });
        }
    }

    fn lock(&mut self, account: AccountId, asset: AssetId, amount: u64) {
        self.update(account, asset, |b| {
            b.available = b.available.checked_sub(amount).expect("checked before");
            b.locked = b.locked.checked_add(amount).expect(SUPPLY_BOUND);
        });
    }

    fn unlock(&mut self, account: AccountId, asset: AssetId, amount: u64) {
        self.update(account, asset, |b| {
            b.locked = b.locked.checked_sub(amount).expect("locks are exact");
            b.available = b.available.checked_add(amount).expect(SUPPLY_BOUND);
        });
    }

    fn spend_locked(&mut self, account: AccountId, asset: AssetId, amount: u64) {
        self.update(account, asset, |b| {
            b.locked = b.locked.checked_sub(amount).expect("locks are exact");
        });
    }

    fn set_supply(&mut self, asset: AssetId, total: u64) {
        self.touch(Key::Supply(asset));
        if total == 0 {
            self.supply.remove(&asset);
        } else {
            self.supply.insert(asset, total);
        }
    }

    fn touch(&mut self, key: Key) {
        if !self.dirty.contains_key(&key) {
            let old = self.element(key);
            self.dirty.insert(key, old);
        }
    }

    fn element(&self, key: Key) -> Option<Vec<u8>> {
        match key {
            Key::Nonce(a) => self.nonces.get(&a).map(|&n| element::nonce(&a, n)),
            Key::Balance(a, asset) => self
                .balances
                .get(&(a, asset))
                .map(|b| element::balance(&a, asset, b.available, b.locked)),
            Key::Supply(asset) => self.supply.get(&asset).map(|&s| element::supply(asset, s)),
            Key::Order(id) => self
                .order(id)
                .map(|o| element::order(o.market, id, &o.owner, o.side, o.price, o.remaining)),
            Key::Agent(account, agent) => self.agents.get(&(account, agent)).map(|r| {
                element::agent(&account, &agent, r.approval, r.expires_at, r.nonce, &r.name)
            }),
            _ => self.stake_element(key),
        }
    }

    fn ladder(&self, market: MarketId, side: Side) -> &Ladder {
        &self.books.get(&market).expect("every market has a book")[side.index()]
    }

    fn ladder_mut(&mut self, market: MarketId, side: Side) -> &mut Ladder {
        &mut self
            .books
            .get_mut(&market)
            .expect("every market has a book")[side.index()]
    }

    // ---- snapshot ----

    /// The canonical contents (D-100, version 2): `0x02 ‖ nonces ‖ balances
    /// ‖ supplies ‖ orders`, each `u32`-counted in key order (orders by ID),
    /// each entry its element without the tag. Markets and assets come from
    /// genesis, the accumulator is recomputed on load.
    ///
    /// # Panics
    ///
    /// If a count exceeds `u32::MAX`; the D-118 caps keep them far below.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![SNAPSHOT_VERSION];
        self.encode_contents(&mut out);
        out
    }

    /// The snapshot without its version byte.
    ///
    /// # Panics
    ///
    /// As [`Exchange::to_bytes`].
    pub fn encode_contents(&self, out: &mut Vec<u8>) {
        let entries = |out: &mut Vec<u8>, items: Vec<Vec<u8>>| {
            u32::try_from(items.len())
                .expect("state counts fit u32")
                .encode(out);
            for item in items {
                out.extend_from_slice(&item[1..]);
            }
        };
        entries(
            out,
            self.nonces
                .iter()
                .map(|(a, &n)| element::nonce(a, n))
                .collect(),
        );
        entries(
            out,
            self.balances
                .iter()
                .map(|(&(a, asset), b)| element::balance(&a, asset, b.available, b.locked))
                .collect(),
        );
        entries(
            out,
            self.supply
                .iter()
                .map(|(&a, &s)| element::supply(a, s))
                .collect(),
        );
        entries(
            out,
            self.index
                .keys()
                .filter_map(|&id| self.element(Key::Order(id)))
                .collect(),
        );
    }

    /// The agents section of a version 4 snapshot (D-212): `u32`-counted in
    /// key order, each its element without the tag.
    ///
    /// # Panics
    ///
    /// Never: an account holds at most `MAX_AGENTS`, accounts fit `u32`.
    pub fn encode_agents(&self, out: &mut Vec<u8>) {
        u32::try_from(self.agents.len())
            .expect("state counts fit u32")
            .encode(out);
        for ((account, agent), r) in &self.agents {
            let e = element::agent(account, agent, r.approval, r.expires_at, r.nonce, &r.name);
            out.extend_from_slice(&e[1..]);
        }
    }

    /// Decodes [`Exchange::to_bytes`] for `config`, recomputes the
    /// accumulator, and checks every invariant ([`Exchange::audit`]). Only
    /// the canonical encoding is accepted.
    pub fn from_bytes(
        config: Config,
        hasher: &impl Hasher,
        bytes: &[u8],
    ) -> Result<Self, DecodeError> {
        let (&version, rest) = bytes
            .split_first()
            .ok_or(DecodeError::Invalid("empty snapshot"))?;
        if version != SNAPSHOT_VERSION {
            return Err(DecodeError::InvalidTag {
                type_name: "snapshot version",
                tag: version,
            });
        }
        let mut r = Reader::new(rest, DecodeLimits::new(0, u32::MAX));
        let s = Self::decode_contents(config, hasher, &mut r)?;
        r.finish()?;
        Ok(s)
    }

    /// Reads [`Exchange::encode_contents`] from `r`, which the caller
    /// finishes, recomputes the accumulator and audits the result.
    ///
    /// # Errors
    ///
    /// As [`Exchange::from_bytes`].
    pub fn decode_contents(
        config: Config,
        hasher: &impl Hasher,
        r: &mut Reader<'_>,
    ) -> Result<Self, DecodeError> {
        Self::decode_sections(config, hasher, r, false, false)
    }

    /// [`Exchange::decode_contents`] followed by the agents section of a
    /// version 4 snapshot ([`Exchange::encode_agents`]).
    ///
    /// # Errors
    ///
    /// As [`Exchange::from_bytes`], and for agents out of order, with an
    /// invalid name, or more than `MAX_AGENTS` to an account.
    pub fn decode_with_agents(
        config: Config,
        hasher: &impl Hasher,
        r: &mut Reader<'_>,
    ) -> Result<Self, DecodeError> {
        Self::decode_sections(config, hasher, r, true, false)
    }

    /// [`Exchange::decode_with_agents`] followed by the stake section of a
    /// version 5 snapshot ([`Exchange::encode_stake`]).
    ///
    /// # Errors
    ///
    /// As [`Exchange::decode_with_agents`], and for stake out of order or
    /// not conserved.
    pub fn decode_with_stake(
        config: Config,
        hasher: &impl Hasher,
        r: &mut Reader<'_>,
    ) -> Result<Self, DecodeError> {
        Self::decode_sections(config, hasher, r, true, true)
    }

    fn decode_sections(
        config: Config,
        hasher: &impl Hasher,
        r: &mut Reader<'_>,
        agents: bool,
        stake: bool,
    ) -> Result<Self, DecodeError> {
        let mut s = Self::new(config);
        for _ in 0..r.seq_len()? {
            let account = AccountId::decode(r)?;
            let nonce = u64::decode(r)?;
            if nonce == 0
                || s.nonces
                    .last_key_value()
                    .is_some_and(|(l, _)| *l >= account)
            {
                return Err(DecodeError::Invalid("nonces not canonical"));
            }
            s.nonces.insert(account, nonce);
        }
        for _ in 0..r.seq_len()? {
            let account = AccountId::decode(r)?;
            let asset = AssetId::decode(r)?;
            let b = Balance {
                available: u64::decode(r)?,
                locked: u64::decode(r)?,
            };
            if b.is_zero()
                || s.config.asset(asset).is_none()
                || s.balances
                    .last_key_value()
                    .is_some_and(|(l, _)| *l >= (account, asset))
            {
                return Err(DecodeError::Invalid("balances not canonical"));
            }
            s.balances.insert((account, asset), b);
        }
        for _ in 0..r.seq_len()? {
            let asset = AssetId::decode(r)?;
            let total = u64::decode(r)?;
            if total == 0
                || s.config.asset(asset).is_none()
                || s.supply.last_key_value().is_some_and(|(l, _)| *l >= asset)
            {
                return Err(DecodeError::Invalid("supplies not canonical"));
            }
            s.supply.insert(asset, total);
        }
        for _ in 0..r.seq_len()? {
            let market = MarketId::decode(r)?;
            let id = OrderId::decode(r)?;
            let owner = AccountId::decode(r)?;
            let side = Side::decode(r)?;
            let price = u64::decode(r)?;
            let remaining = u64::decode(r)?;
            let Some(m) = s.config.market(market).copied() else {
                return Err(DecodeError::Invalid("order in an unknown market"));
            };
            if price == 0
                || remaining == 0
                || m.base_amount(remaining).is_none()
                || m.quote_amount(price, remaining).is_none()
                || s.index.last_key_value().is_some_and(|(l, _)| *l >= id)
            {
                return Err(DecodeError::Invalid("orders not canonical"));
            }
            s.rest(market, side, id, owner, price, remaining);
        }
        if agents {
            for _ in 0..r.seq_len()? {
                let account = AccountId::decode(r)?;
                let agent = PublicKeyBytes::decode(r)?;
                let record = AgentRecord {
                    approval: u64::decode(r)?,
                    expires_at: u64::decode(r)?,
                    nonce: u64::decode(r)?,
                    name: r.bytes()?.to_vec(),
                };
                if s.agents
                    .last_key_value()
                    .is_some_and(|(l, _)| *l >= (account, agent))
                {
                    return Err(DecodeError::Invalid("agents not canonical"));
                }
                s.agents.insert((account, agent), record);
            }
        }
        if stake {
            s.decode_stake(r)?;
        }
        s.dirty.clear();
        s.acc = s.recompute(hasher);
        s.tree = s.recompute_tree(hasher);
        s.audit().map_err(DecodeError::Invalid)?;
        Ok(s)
    }

    /// The accumulator recomputed from the contents; equal to
    /// [`Exchange::accumulator`] after a commit unless the incremental
    /// updates are wrong.
    pub fn recompute(&self, hasher: &impl Hasher) -> LtHash16 {
        let mut acc = LtHash16::default();
        for (a, &n) in &self.nonces {
            acc.add(hasher, &element::nonce(a, n));
        }
        for (&(a, asset), b) in &self.balances {
            acc.add(hasher, &element::balance(&a, asset, b.available, b.locked));
        }
        for (&asset, &s) in &self.supply {
            acc.add(hasher, &element::supply(asset, s));
        }
        for &id in self.index.keys() {
            if let Some(e) = self.element(Key::Order(id)) {
                acc.add(hasher, &e);
            }
        }
        for &(account, agent) in self.agents.keys() {
            if let Some(e) = self.element(Key::Agent(account, agent)) {
                acc.add(hasher, &e);
            }
        }
        for key in self.stake_keys() {
            if let Some(e) = self.element(key) {
                acc.add(hasher, &e);
            }
        }
        acc
    }

    /// The tree built from scratch over the contents; equal to
    /// [`Exchange::tree`] after a commit unless the incremental updates are
    /// wrong.
    ///
    /// # Panics
    ///
    /// Never: every element has a key, and keys are distinct.
    pub fn recompute_tree(&self, hasher: &impl Hasher) -> StateTree {
        let elements = self.elements();
        StateTree::build(
            hasher,
            elements.iter().map(|e| {
                (
                    element::key(e).expect("state elements have keys"),
                    e.as_slice(),
                )
            }),
        )
    }

    /// Every state element, in snapshot order.
    fn elements(&self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        out.extend(self.nonces.iter().map(|(a, &n)| element::nonce(a, n)));
        out.extend(
            self.balances
                .iter()
                .map(|(&(a, asset), b)| element::balance(&a, asset, b.available, b.locked)),
        );
        out.extend(self.supply.iter().map(|(&a, &s)| element::supply(a, s)));
        out.extend(
            self.index
                .keys()
                .filter_map(|&id| self.element(Key::Order(id))),
        );
        out.extend(
            self.agents
                .keys()
                .filter_map(|&(account, agent)| self.element(Key::Agent(account, agent))),
        );
        out.extend(
            self.stake_keys()
                .into_iter()
                .filter_map(|k| self.element(k)),
        );
        out
    }

    /// Checks the invariants of `orderbook.md`: conservation of every
    /// asset, locks equal to what resting orders hold, open counts and depth
    /// totals consistent, no zero entries, and no crossed book.
    pub fn audit(&self) -> Result<(), &'static str> {
        let mut held: BTreeMap<AssetId, u128> = BTreeMap::new();
        for (&(_, asset), b) in &self.balances {
            if b.is_zero() {
                return Err("zero balance entry");
            }
            *held.entry(asset).or_insert(0) += u128::from(b.available) + u128::from(b.locked);
        }
        // Version 5: bonds and unbonding funds count too (D-220).
        if let Some((asset, bonded)) = self.stake_held()
            && bonded > 0
        {
            *held.entry(asset).or_insert(0) += bonded;
        }
        let supplies: BTreeMap<AssetId, u128> = self
            .supply
            .iter()
            .map(|(&a, &s)| (a, u128::from(s)))
            .collect();
        if held != supplies {
            return Err("balances do not add up to supply");
        }
        let mut locks: BTreeMap<(AccountId, AssetId), u64> = BTreeMap::new();
        let mut open: BTreeMap<AccountId, u32> = BTreeMap::new();
        let mut indexed = 0usize;
        for (&market, book) in &self.books {
            let m = self
                .config
                .market(market)
                .ok_or("book of an unknown market")?;
            for side in [Side::Bid, Side::Ask] {
                let ladder = &book[side.index()];
                if !ladder.depth_matches() {
                    return Err("depth totals disagree with the orders");
                }
                for (id, r) in ladder.iter() {
                    indexed += 1;
                    let entry = self.index.get(&id).ok_or("order missing from the index")?;
                    if *entry
                        != (OrderRef {
                            market,
                            side,
                            price: r.price,
                        })
                        || r.remaining == 0
                    {
                        return Err("index disagrees with the book");
                    }
                    let (asset, amount) = match side {
                        Side::Bid => (m.quote, m.quote_amount(r.price, r.remaining)),
                        Side::Ask => (m.base, m.base_amount(r.remaining)),
                    };
                    let lock = locks.entry((r.owner, asset)).or_insert(0);
                    *lock = amount
                        .and_then(|a| lock.checked_add(a))
                        .ok_or("lock exceeds u64")?;
                    *open.entry(r.owner).or_insert(0) += 1;
                }
            }
            if let (Some((_, bid)), Some((_, ask))) = (
                book[Side::Bid.index()].best(),
                book[Side::Ask.index()].best(),
            ) && bid.price >= ask.price
            {
                return Err("crossed book");
            }
        }
        if indexed != self.index.len() {
            return Err("index holds orders not in a book");
        }
        let held_locks: BTreeMap<(AccountId, AssetId), u64> = self
            .balances
            .iter()
            .filter(|(_, b)| b.locked > 0)
            .map(|(&k, b)| (k, b.locked))
            .collect();
        if held_locks != locks {
            return Err("locked balances disagree with resting orders");
        }
        if open != self.open {
            return Err("open counts disagree with resting orders");
        }
        let mut agents: BTreeMap<AccountId, usize> = BTreeMap::new();
        for ((account, _), r) in &self.agents {
            if !valid_name(&r.name) {
                return Err("an agent's name is not a valid name");
            }
            *agents.entry(*account).or_insert(0) += 1;
        }
        if agents.values().any(|&n| n > MAX_AGENTS) {
            return Err("an account holds more agents than allowed");
        }
        if self.by_owner.len() != self.index.len()
            || self
                .by_owner
                .iter()
                .any(|(owner, id)| self.order(*id).is_none_or(|o| o.owner != *owner))
        {
            return Err("the owner index disagrees with resting orders");
        }
        Ok(())
    }
}

/// Every key `(account, _)` of the agents map.
/// A Bond or Unbond action's result (D-220).
fn stake_result(outcome: Result<(), StakeRefusal>) -> ActionResult {
    match outcome {
        Ok(()) => ActionResult::Done,
        Err(refusal) => ActionResult::Rejected(match refusal {
            StakeRefusal::NotOperator => Reason::NotOperator,
            StakeRefusal::KeyRemoved => Reason::KeyRemoved,
            StakeRefusal::ZeroAmount => Reason::ZeroAmount,
            StakeRefusal::InsufficientBalance => Reason::InsufficientBalance,
            StakeRefusal::InsufficientBond => Reason::InsufficientBond,
        }),
    }
}

fn agent_range(account: &AccountId) -> std::ops::RangeInclusive<(AccountId, PublicKeyBytes)> {
    (*account, PublicKeyBytes::new([0; 32]))..=(*account, PublicKeyBytes::new([0xff; 32]))
}

fn limit_len(limit: u32) -> usize {
    usize::try_from(limit).unwrap_or(usize::MAX)
}
