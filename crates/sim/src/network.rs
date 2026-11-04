//! How messages travel. E3.1 ships a fixed-delay network; E3.2 adds loss,
//! duplication, reordering, partitions, and the GST switch behind the same
//! trait.

use crate::node::NodeIndex;
use crate::rng::Rng;

pub trait Network<M> {
    /// Delivery delays (ms) for the copies of one message sent `from -> to`
    /// at `now`. Empty means lost; several entries mean duplicated.
    fn route(
        &mut self,
        now: u64,
        from: NodeIndex,
        to: NodeIndex,
        msg: &M,
        rng: &mut Rng,
    ) -> Vec<u64>;
}

/// Every message arrives exactly once after `delay_ms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedDelay(pub u64);

impl<M> Network<M> for FixedDelay {
    fn route(&mut self, _: u64, _: NodeIndex, _: NodeIndex, _: &M, _: &mut Rng) -> Vec<u64> {
        vec![self.0]
    }
}
