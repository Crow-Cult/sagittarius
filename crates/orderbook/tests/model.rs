//! D-121: random blocks through the engine and through a deliberately naive
//! model written from `docs/orderbook.md` alone (a flat list of orders, a
//! linear scan for the best one, `u128` arithmetic everywhere). Both must
//! give the same results and the same canonical state, and the engine must
//! keep every invariant and an accumulator equal to a full recomputation.
//! Its commitment version 2 tree (D-202) must equal one built from scratch
//! and prove, element by element, the model's state; the version kept from
//! the block before must not change.

mod common;

use std::collections::BTreeMap;

use common::*;
use proptest::prelude::*;
use sagittarius_crypto::Blake3Hasher;
use sagittarius_execution::tree;
use sagittarius_orderbook::{
    Action, ActionResult, Admitted, AssetId, Config, End, Exchange, Fill, Limits, MarketId,
    OrderId, Reason, Side, Tif, element,
};
use sagittarius_types::{AccountId, Encode};

const H: Blake3Hasher = Blake3Hasher;

#[derive(Clone, Debug)]
struct Order {
    id: OrderId,
    market: MarketId,
    side: Side,
    owner: AccountId,
    price: u64,
    remaining: u64,
}

struct Model {
    config: Config,
    nonces: BTreeMap<AccountId, u64>,
    /// (available, locked)
    balances: BTreeMap<(AccountId, AssetId), (u128, u128)>,
    supply: BTreeMap<AssetId, u128>,
    orders: Vec<Order>,
}

fn ceil_fee(amount: u128, bps: u16) -> u128 {
    (amount * u128::from(bps)).div_ceil(10_000)
}

impl Model {
    fn new(config: Config, genesis: &[(AccountId, AssetId, u64)]) -> Self {
        let mut m = Self {
            config,
            nonces: BTreeMap::new(),
            balances: BTreeMap::new(),
            supply: BTreeMap::new(),
            orders: Vec::new(),
        };
        for &(a, asset, amount) in genesis {
            m.add(a, asset, i128::from(amount), 0);
            *m.supply.entry(asset).or_insert(0) += u128::from(amount);
        }
        m
    }

    fn add(&mut self, a: AccountId, asset: AssetId, available: i128, locked: i128) {
        let e = self.balances.entry((a, asset)).or_insert((0, 0));
        e.0 = u128::try_from(i128::try_from(e.0).unwrap() + available).unwrap();
        e.1 = u128::try_from(i128::try_from(e.1).unwrap() + locked).unwrap();
        if *e == (0, 0) {
            self.balances.remove(&(a, asset));
        }
    }

    fn available(&self, a: AccountId, asset: AssetId) -> u128 {
        self.balances.get(&(a, asset)).map_or(0, |b| b.0)
    }

    fn lock_of(&self, o: &Order) -> (AssetId, u128) {
        let m = self.config.market(o.market).unwrap();
        match o.side {
            Side::Bid => (
                m.quote,
                u128::from(o.price) * u128::from(o.remaining) * u128::from(m.tick_value),
            ),
            Side::Ask => (m.base, u128::from(o.remaining) * u128::from(m.lot_size)),
        }
    }

    fn drop_order(&mut self, index: usize) {
        let o = self.orders.remove(index);
        let (asset, amount) = self.lock_of(&o);
        let amount = i128::try_from(amount).unwrap();
        self.add(o.owner, asset, amount, -amount);
    }

    fn execute(&mut self, height: u64, txs: &[Admitted]) -> Vec<Vec<ActionResult>> {
        let mut out: Vec<Vec<Option<ActionResult>>> =
            txs.iter().map(|t| vec![None; t.actions.len()]).collect();
        // Phase A: mints, transfers, cancels; B: post-only; C: GTC and IOC.
        for phase in 0..3 {
            for (t, tx) in txs.iter().enumerate() {
                for (j, action) in tx.actions.iter().enumerate() {
                    let this = match action {
                        Action::Place {
                            tif: Tif::PostOnly, ..
                        } => 1,
                        Action::Place { .. } => 2,
                        _ => 0,
                    };
                    if this == phase {
                        let id = OrderId::new(height, tx.tx_index, u16::try_from(j).unwrap());
                        out[t][j] = Some(self.apply(id, tx.sender, action));
                    }
                }
            }
        }
        out.into_iter()
            .map(|r| r.into_iter().map(Option::unwrap).collect())
            .collect()
    }

    fn apply(&mut self, id: OrderId, sender: AccountId, action: &Action) -> ActionResult {
        use ActionResult::Rejected;
        match *action {
            // The model has no bonding (D-220): nobody operates a validator.
            Action::Bond { .. } | Action::Unbond { .. } => Rejected(Reason::NotOperator),
            Action::Mint { asset, to, amount } => {
                if self.config.faucet() != Some(sender) {
                    return Rejected(Reason::Unauthorized);
                }
                if self.config.asset(asset).is_none() {
                    return Rejected(Reason::UnknownAsset);
                }
                if amount == 0 {
                    return Rejected(Reason::ZeroAmount);
                }
                let s = self.supply.get(&asset).copied().unwrap_or(0) + u128::from(amount);
                if s > u128::from(u64::MAX) {
                    return Rejected(Reason::Overflow);
                }
                self.supply.insert(asset, s);
                self.add(to, asset, i128::from(amount), 0);
                ActionResult::Done
            }
            Action::Transfer { asset, to, amount } => {
                if self.config.asset(asset).is_none() {
                    return Rejected(Reason::UnknownAsset);
                }
                if amount == 0 {
                    return Rejected(Reason::ZeroAmount);
                }
                if self.available(sender, asset) < u128::from(amount) {
                    return Rejected(Reason::InsufficientBalance);
                }
                self.add(sender, asset, -i128::from(amount), 0);
                self.add(to, asset, i128::from(amount), 0);
                ActionResult::Done
            }
            Action::Cancel { market, order } => {
                let Some(i) = self
                    .orders
                    .iter()
                    .position(|o| o.id == order && o.market == market)
                else {
                    return Rejected(Reason::UnknownOrder);
                };
                if self.orders[i].owner != sender {
                    return Rejected(Reason::NotOwner);
                }
                self.drop_order(i);
                ActionResult::Done
            }
            Action::Place {
                market,
                side,
                price,
                size,
                tif,
            } => self.place(id, sender, market, side, price, size, tif),
        }
    }

    /// The index of the best resting order on `side` of `market`.
    fn best(&self, market: MarketId, side: Side) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, o) in self.orders.iter().enumerate() {
            if o.market != market || o.side != side {
                continue;
            }
            let better = match best {
                None => true,
                Some(b) => {
                    let b = &self.orders[b];
                    let price_better = match side {
                        Side::Bid => o.price > b.price,
                        Side::Ask => o.price < b.price,
                    };
                    price_better || (o.price == b.price && o.id < b.id)
                }
            };
            if better {
                best = Some(i);
            }
        }
        best
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::many_single_char_names,
        clippy::similar_names
    )]
    fn place(
        &mut self,
        id: OrderId,
        sender: AccountId,
        market: MarketId,
        side: Side,
        price: u64,
        size: u64,
        tif: Tif,
    ) -> ActionResult {
        use ActionResult::Rejected;
        let Some(m) = self.config.market(market).copied() else {
            return Rejected(Reason::UnknownMarket);
        };
        if price == 0 || size < m.min_lots {
            return Rejected(Reason::TooSmall);
        }
        let base = u128::from(size) * u128::from(m.lot_size);
        // price · size fits u128; times the tick value it may not.
        let quote = (u128::from(price) * u128::from(size)).checked_mul(u128::from(m.tick_value));
        let max = u128::from(u64::MAX);
        let Some(quote) = quote.filter(|q| *q <= max && base <= max) else {
            return Rejected(Reason::Overflow);
        };
        let limits = self.config.limits();
        if tif != Tif::Ioc {
            let mine = self.orders.iter().filter(|o| o.owner == sender).count();
            let side_count = self
                .orders
                .iter()
                .filter(|o| o.market == market && o.side == side)
                .count();
            if mine >= limits.max_open_per_account as usize {
                return Rejected(Reason::TooManyOrders);
            }
            if side_count >= limits.max_orders_per_side as usize {
                return Rejected(Reason::BookFull);
            }
        }
        let crosses = |p: u64| match side {
            Side::Bid => p <= price,
            Side::Ask => p >= price,
        };
        if tif == Tif::PostOnly
            && self
                .best(market, side.opposite())
                .is_some_and(|i| crosses(self.orders[i].price))
        {
            return Rejected(Reason::WouldTake);
        }
        let (asset, lock) = match side {
            Side::Bid => (m.quote, quote),
            Side::Ask => (m.base, base),
        };
        if self.available(sender, asset) < lock {
            return Rejected(Reason::InsufficientBalance);
        }
        let lock = i128::try_from(lock).unwrap();
        self.add(sender, asset, -lock, lock);

        let mut remaining = size;
        let mut fills = Vec::new();
        let mut touched = 0;
        let fees = self.config.fee_account();
        while remaining > 0 && touched < limits.match_limit {
            let Some(i) = self.best(market, side.opposite()) else {
                break;
            };
            let maker = self.orders[i].clone();
            if !crosses(maker.price) {
                break;
            }
            touched += 1;
            if maker.owner == sender {
                self.drop_order(i);
                fills.push(Fill {
                    maker_order: maker.id,
                    maker: maker.owner,
                    price: maker.price,
                    size: 0,
                    taker_fee: 0,
                    maker_fee: 0,
                });
                continue;
            }
            let f = remaining.min(maker.remaining);
            let b = i128::try_from(u128::from(f) * u128::from(m.lot_size)).unwrap();
            let q =
                i128::try_from(u128::from(maker.price) * u128::from(f) * u128::from(m.tick_value))
                    .unwrap();
            let (taker_fee, maker_fee);
            match side {
                Side::Bid => {
                    let reserved = i128::try_from(
                        u128::from(price) * u128::from(f) * u128::from(m.tick_value),
                    )
                    .unwrap();
                    taker_fee =
                        i128::try_from(ceil_fee(b.unsigned_abs(), m.taker_fee_bps)).unwrap();
                    maker_fee =
                        i128::try_from(ceil_fee(q.unsigned_abs(), m.maker_fee_bps)).unwrap();
                    self.add(sender, m.quote, reserved - q, -reserved);
                    self.add(sender, m.base, b - taker_fee, 0);
                    self.add(maker.owner, m.base, 0, -b);
                    self.add(maker.owner, m.quote, q - maker_fee, 0);
                    self.add(fees, m.base, taker_fee, 0);
                    self.add(fees, m.quote, maker_fee, 0);
                }
                Side::Ask => {
                    taker_fee =
                        i128::try_from(ceil_fee(q.unsigned_abs(), m.taker_fee_bps)).unwrap();
                    maker_fee =
                        i128::try_from(ceil_fee(b.unsigned_abs(), m.maker_fee_bps)).unwrap();
                    self.add(sender, m.base, 0, -b);
                    self.add(sender, m.quote, q - taker_fee, 0);
                    self.add(maker.owner, m.quote, 0, -q);
                    self.add(maker.owner, m.base, b - maker_fee, 0);
                    self.add(fees, m.quote, taker_fee, 0);
                    self.add(fees, m.base, maker_fee, 0);
                }
            }
            self.orders[i].remaining -= f;
            if self.orders[i].remaining == 0 {
                self.orders.remove(i);
            }
            remaining -= f;
            fills.push(Fill {
                maker_order: maker.id,
                maker: maker.owner,
                price: maker.price,
                size: f,
                taker_fee: u64::try_from(taker_fee).unwrap(),
                maker_fee: u64::try_from(maker_fee).unwrap(),
            });
        }
        let filled = size - remaining;
        let unlock = |model: &mut Self| {
            let o = Order {
                id,
                market,
                side,
                owner: sender,
                price,
                remaining,
            };
            let (asset, amount) = model.lock_of(&o);
            let amount = i128::try_from(amount).unwrap();
            model.add(sender, asset, amount, -amount);
        };
        let (rested, end) = if remaining == 0 {
            (0, End::Done)
        } else if touched >= limits.match_limit {
            unlock(self);
            (0, End::MatchLimit)
        } else if tif == Tif::Ioc {
            unlock(self);
            (0, End::IocCancelled)
        } else {
            self.orders.push(Order {
                id,
                market,
                side,
                owner: sender,
                price,
                remaining,
            });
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

    /// The canonical state bytes, built from the spec's layout.
    fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![2u8];
        u32::try_from(self.nonces.len()).unwrap().encode(&mut out);
        for (a, n) in &self.nonces {
            a.encode(&mut out);
            n.encode(&mut out);
        }
        u32::try_from(self.balances.len()).unwrap().encode(&mut out);
        for ((a, asset), (available, locked)) in &self.balances {
            a.encode(&mut out);
            asset.encode(&mut out);
            u64::try_from(*available).unwrap().encode(&mut out);
            u64::try_from(*locked).unwrap().encode(&mut out);
        }
        let supply: Vec<_> = self.supply.iter().filter(|(_, s)| **s > 0).collect();
        u32::try_from(supply.len()).unwrap().encode(&mut out);
        for (asset, s) in supply {
            asset.encode(&mut out);
            u64::try_from(*s).unwrap().encode(&mut out);
        }
        let mut orders = self.orders.clone();
        orders.sort_by_key(|o| o.id);
        u32::try_from(orders.len()).unwrap().encode(&mut out);
        for o in orders {
            o.market.encode(&mut out);
            o.id.encode(&mut out);
            o.owner.encode(&mut out);
            o.side.encode(&mut out);
            o.price.encode(&mut out);
            o.remaining.encode(&mut out);
        }
        out
    }
}

/// Small numbers so orders cross, caps bind, and cancels find their orders.
fn action() -> impl Strategy<Value = Action> {
    let market = prop_oneof![8 => 0u32..2, 1 => Just(5u32)].prop_map(MarketId);
    let side = prop_oneof![Just(Side::Bid), Just(Side::Ask)];
    let tif = prop_oneof![Just(Tif::Gtc), Just(Tif::Ioc), Just(Tif::PostOnly)];
    let price = prop_oneof![30 => 98u64..103, 1 => Just(0u64), 1 => Just(u64::MAX)];
    let lots = prop_oneof![30 => 1u64..5, 1 => Just(0u64), 1 => Just(u64::MAX)];
    let asset = prop_oneof![8 => 0u32..3, 1 => Just(7u32)].prop_map(AssetId);
    let to = (1u8..7).prop_map(account);
    let amount = prop_oneof![10 => 1u64..3_000_000, 1 => Just(0u64), 1 => Just(u64::MAX)];
    let order = (1u64..8, 0u32..6, 0u16..4).prop_map(|(h, t, a)| OrderId::new(h, t * 2, a));
    prop_oneof![
        12 => (market.clone(), side, price, lots, tif).prop_map(|(market, side, price, size, tif)| {
            Action::Place { market, side, price, size, tif }
        }),
        4 => (market, order).prop_map(|(market, order)| Action::Cancel { market, order }),
        1 => (asset.clone(), to.clone(), amount.clone())
            .prop_map(|(asset, to, amount)| Action::Transfer { asset, to, amount }),
        1 => (asset, to, amount).prop_map(|(asset, to, amount)| Action::Mint { asset, to, amount }),
    ]
}

/// Up to 7 transactions from accounts 1 to 4 or the faucet (8), with gaps in
/// their payload positions where rejected entries would be.
fn block() -> impl Strategy<Value = Vec<(u8, Vec<Action>)>> {
    prop::collection::vec(
        (
            prop_oneof![8 => 1u8..5, 1 => Just(FAUCET)],
            prop::collection::vec(action(), 1..5),
        ),
        0..8,
    )
}

fn genesis_balances() -> Vec<(AccountId, AssetId, u64)> {
    let mut out = Vec::new();
    for n in 1..=4 {
        for asset in [BTC, USDC, ETH] {
            out.push((account(n), asset, 2_000_000));
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn engine_and_naive_model_agree(blocks in prop::collection::vec(block(), 1..8)) {
        let limits = Limits { max_open_per_account: 4, max_orders_per_side: 5, match_limit: 3 };
        let config = config(limits);
        let genesis = genesis_balances();
        let mut engine = Exchange::genesis(config.clone(), &H, &genesis).unwrap();
        let mut model = Model::new(config.clone(), &genesis);
        prop_assert_eq!(engine.to_bytes(), model.to_bytes());

        for (height, block) in (1u64..).zip(blocks) {
            let txs: Vec<Admitted> = block
                .into_iter()
                .zip((0u32..).step_by(2))
                .map(|((sender, actions), index)| tx(index, sender, actions))
                .collect();
            for t in &txs {
                engine.advance_nonce(t.sender);
                *model.nonces.entry(t.sender).or_insert(0) += 1;
            }
            let kept = engine.tree().clone();
            let kept_root = kept.root();
            let got = engine.execute(&H, height, &txs);
            let want = model.execute(height, &txs);
            prop_assert_eq!(&got, &want);
            prop_assert_eq!(engine.to_bytes(), model.to_bytes());
            prop_assert_eq!(engine.audit(), Ok(()));
            // D-132 reads: an account's orders and balances, as the model has them.
            for n in [1u8, 2, 3, 4, FAUCET] {
                let who = account(n);
                let mut want: Vec<OrderId> = model
                    .orders
                    .iter()
                    .filter(|o| o.owner == who)
                    .map(|o| o.id)
                    .collect();
                want.sort();
                let got: Vec<OrderId> =
                    engine.orders_of(&who, None, usize::MAX).iter().map(|(id, _)| *id).collect();
                prop_assert_eq!(&got, &want);
                if let Some(&second) = want.get(1) {
                    let page = engine.orders_of(&who, Some(want[0]), 1);
                    prop_assert_eq!(page.first().map(|(id, _)| *id), Some(second));
                }
                let balances: Vec<(AssetId, (u128, u128))> = engine
                    .balances_of(&who)
                    .into_iter()
                    .map(|(a, b)| (a, (u128::from(b.available), u128::from(b.locked))))
                    .collect();
                let model_balances: Vec<(AssetId, (u128, u128))> = model
                    .balances
                    .iter()
                    .filter(|((a, _), _)| *a == who)
                    .map(|((_, asset), b)| (*asset, *b))
                    .collect();
                prop_assert_eq!(balances, model_balances);
            }
            prop_assert_eq!(engine.accumulator(), &engine.recompute(&H));
            prop_assert_eq!(engine.tree(), &engine.recompute_tree(&H));
            prop_assert_eq!(kept.root(), kept_root);
            check_tree(&engine, &model);
            for r in got.iter().flatten() {
                let bytes = r.to_canonical_bytes();
                prop_assert_eq!(&ActionResult::from_bytes(&bytes).unwrap(), r);
            }
        }

        let restored = Exchange::from_bytes(config, &H, &engine.to_bytes()).unwrap();
        prop_assert_eq!(restored.to_bytes(), engine.to_bytes());
        prop_assert_eq!(restored.accumulator(), engine.accumulator());
        prop_assert_eq!(restored.tree(), engine.tree());
    }
}

/// Every element of the model's state proves present under its key, and
/// the items it lacks prove absent, against the engine's tree root.
fn check_tree(engine: &Exchange, model: &Model) {
    let root = engine.tree().root();
    let mut want: Vec<Vec<u8>> = Vec::new();
    want.extend(model.nonces.iter().map(|(a, &n)| element::nonce(a, n)));
    for (&(a, asset), &(available, locked)) in &model.balances {
        if available + locked > 0 {
            want.push(element::balance(
                &a,
                asset,
                u64::try_from(available).unwrap(),
                u64::try_from(locked).unwrap(),
            ));
        }
    }
    for (&asset, &total) in &model.supply {
        if total > 0 {
            want.push(element::supply(asset, u64::try_from(total).unwrap()));
        }
    }
    for o in &model.orders {
        want.push(element::order(
            o.market,
            o.id,
            &o.owner,
            o.side,
            o.price,
            o.remaining,
        ));
    }
    assert_eq!(engine.tree().len(), want.len() as u64);
    for e in &want {
        let key = element::key(e).unwrap();
        let proof = engine.tree().prove(&H, key);
        assert_eq!(
            tree::verify(&H, &root, key, &proof, element::key),
            Ok(Some(e.as_slice()))
        );
    }
    // Items the model does not hold: an account that never appears.
    let stranger = account(0xEE);
    assert!(!model.nonces.contains_key(&stranger));
    assert!(!model.balances.keys().any(|(a, _)| *a == stranger));
    for key in [
        element::balance(&stranger, AssetId(1), 1, 0),
        element::nonce(&stranger, 1),
    ] {
        let key = element::key(&key).unwrap();
        let proof = engine.tree().prove(&H, key);
        assert_eq!(tree::verify(&H, &root, key, &proof, element::key), Ok(None));
    }
}
