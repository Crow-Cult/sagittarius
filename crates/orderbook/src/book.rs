//! One side of one market (D-120): resting orders in priority order, keyed
//! by `(rank, order ID)` where the rank is the price for asks and its
//! complement for bids, so the first entry is always the best; plus the
//! total lots resting at each price.

use std::collections::BTreeMap;

use sagittarius_types::AccountId;

use crate::types::{OrderId, Side};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resting {
    pub owner: AccountId,
    pub price: u64,
    pub remaining: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ladder {
    orders: BTreeMap<(u64, OrderId), Resting>,
    depth: BTreeMap<u64, u64>,
}

const fn rank(side: Side, price: u64) -> u64 {
    match side {
        Side::Ask => price,
        Side::Bid => u64::MAX - price,
    }
}

impl Ladder {
    pub(crate) fn len(&self) -> usize {
        self.orders.len()
    }

    pub(crate) fn best(&self) -> Option<(OrderId, Resting)> {
        self.orders.first_key_value().map(|(&(_, id), &r)| (id, r))
    }

    pub(crate) fn get(&self, side: Side, price: u64, id: OrderId) -> Option<&Resting> {
        self.orders.get(&(rank(side, price), id))
    }

    pub(crate) fn insert(&mut self, side: Side, id: OrderId, resting: Resting) {
        *self.depth.entry(resting.price).or_insert(0) += resting.remaining;
        self.orders.insert((rank(side, resting.price), id), resting);
    }

    pub(crate) fn remove(&mut self, side: Side, price: u64, id: OrderId) -> Option<Resting> {
        let resting = self.orders.remove(&(rank(side, price), id))?;
        self.shrink_depth(price, resting.remaining);
        Some(resting)
    }

    /// Takes `lots` from an order; returns what remains of it.
    pub(crate) fn reduce(&mut self, side: Side, price: u64, id: OrderId, lots: u64) -> u64 {
        let key = (rank(side, price), id);
        let resting = self
            .orders
            .get_mut(&key)
            .expect("only resting orders are reduced");
        resting.remaining -= lots;
        let left = resting.remaining;
        if left == 0 {
            self.orders.remove(&key);
        }
        self.shrink_depth(price, lots);
        left
    }

    fn shrink_depth(&mut self, price: u64, lots: u64) {
        let total = self
            .depth
            .get_mut(&price)
            .expect("depth covers every resting order");
        *total -= lots;
        if *total == 0 {
            self.depth.remove(&price);
        }
    }

    /// Orders in priority order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (OrderId, &Resting)> {
        self.orders.iter().map(|(&(_, id), r)| (id, r))
    }

    /// `(price, lots)` per level, best first.
    pub(crate) fn depth(&self, side: Side) -> Vec<(u64, u64)> {
        let levels = self.depth.iter().map(|(&p, &l)| (p, l));
        match side {
            Side::Ask => levels.collect(),
            Side::Bid => levels.rev().collect(),
        }
    }

    /// At most `levels` levels, best first.
    pub(crate) fn depth_top(&self, side: Side, levels: usize) -> Vec<(u64, u64)> {
        let all = self.depth.iter().map(|(&p, &l)| (p, l));
        match side {
            Side::Ask => all.take(levels).collect(),
            Side::Bid => all.rev().take(levels).collect(),
        }
    }

    pub(crate) fn depth_matches(&self) -> bool {
        let mut totals = BTreeMap::new();
        for r in self.orders.values() {
            *totals.entry(r.price).or_insert(0u64) += r.remaining;
        }
        totals == self.depth
    }
}
