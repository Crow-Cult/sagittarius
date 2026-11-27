//! State proofs and epoch links for light clients (M8, E8.4, D-205).
//!
//! On protocol version 3 the node keeps the state tree (D-204) as it was
//! at each certified height it executed, until a commitment 2 certificate
//! (D-203) forms there; then it keeps the newest certified one and drops
//! the older. A certificate can form before this node executes its height;
//! the previous certified version answers until then. Proofs answer from
//! that version, so every proof checks against the root the certificate
//! names:
//!
//! | Route | Response |
//! | --- | --- |
//! | `GET /proof/account/{id}` | `200 {"height", "block_id", "epoch", "root", "certificate", "account", "nonce", "balances"}`: the nonce and a balance for every configured asset, each `{"key", "element", "proof", ...}`, absent ones proven absent |
//! | `GET /proof/order/{market}/{h.t.a}` | `200 {..., "market", "order", "key", "element", "proof", "resting"}`: the order, or its absence |
//! | `GET /proof/validator/{id}?unbonding=T1,T2` | `200 {..., "validator", "registration", "bond", "caught", "served", "unbonding"}` (D-222, version 5): each of the validator's stake elements, and its unbonding funds asked at each time given (at most 16), proven present or absent; which unbonding times exist is not proven (`GET /validator/{id}` lists them) |
//! | `GET /epochs?from=E` | `200 {"from", "epoch", "links", "next"}`: at most [`LINKS_PER_PAGE`] links of D-171 from epoch `E`, each `{"epoch", "validators", "link"}`; `next` is the epoch to ask from next, or `null` |
//!
//! `certificate`, `element`, `proof` and `link` are hex of the canonical
//! `StateCertificate`, state element, `StateProof` and `EpochLink`: what a
//! client verifies. The decoded values beside them are for display. Before
//! version 3 the proof routes answer 404, and 503 until a certified tree is
//! held; `/epochs` answers 404 before version 2.

use std::collections::BTreeMap;

use sagittarius_execution::StateTree;
use sagittarius_orderbook::{Config, MarketId, OrderId, element};
use sagittarius_types::{
    Decode, DecodeLimits, EpochLink, EpochNumber, Hasher, Height, Reader, StateCertificate,
    ValidatorEntry, decode_exact_with,
};
use serde_json::{Value, json};

use crate::api::hex;
use crate::reads::order_id_text;

/// Tree versions kept while their certificates are pending: a thousand
/// heights at `CERTIFY_EVERY` (D-128), beyond which certificates have
/// stalled and the oldest go first.
pub const VERSIONS_KEPT: usize = 100;
/// Epoch links in one `/epochs` answer: at 128 validators a link is about
/// 18 KB, so a page stays near a megabyte of JSON, well inside the app
/// proxy's answer limit (D-180).
pub const LINKS_PER_PAGE: u64 = 16;

/// The state tree at certified heights (D-205): the version served, the
/// newest certified one this node holds, and those pending above it.
#[derive(Debug, Default)]
pub(crate) struct Versions {
    served: Option<(Height, StateTree)>,
    pending: BTreeMap<Height, StateTree>,
    /// The newest height a commitment 2 certificate holds at.
    certified: Option<Height>,
}

impl Versions {
    /// Keeps `tree`, the tree as executed at certified `height`.
    pub(crate) fn keep(&mut self, height: Height, tree: StateTree) {
        if self.certified.is_some_and(|c| height < c) {
            return;
        }
        if self.certified == Some(height) {
            // Its certificate formed before this node executed it.
            self.served = Some((height, tree));
            return;
        }
        self.pending.insert(height, tree);
        while self.pending.len() > VERSIONS_KEPT {
            self.pending.pop_first();
        }
    }

    /// A commitment 2 certificate holds at `height`. Its version is served
    /// once held; until then the previous one still answers, so a
    /// certificate that forms before this node executes its height never
    /// leaves it without an answer. Versions below it go.
    pub(crate) fn certified(&mut self, height: Height) {
        if self.certified.is_some_and(|c| c >= height) {
            return;
        }
        self.certified = Some(height);
        if let Some(tree) = self.pending.remove(&height) {
            self.served = Some((height, tree));
        }
        self.pending = self.pending.split_off(&height);
    }

    /// The newest certified height whose tree is held, and that tree.
    pub(crate) fn newest(&self) -> Option<(Height, &StateTree)> {
        self.served.as_ref().map(|(h, t)| (*h, t))
    }

    /// Versions held.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.pending.len() + usize::from(self.served.is_some())
    }
}

/// What a client asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Query {
    Account(sagittarius_types::AccountId),
    Order {
        market: MarketId,
        id: OrderId,
    },
    /// D-214: an agent's record for an account (D-212), or its absence.
    Agent {
        account: sagittarius_types::AccountId,
        agent: sagittarius_types::PublicKeyBytes,
    },
    Epochs {
        from: EpochNumber,
    },
    /// D-222: a validator's registration, bond, offence and served-until,
    /// and the unbonding funds asked at each of `unbonding`, each proven
    /// present or absent.
    Validator {
        validator: sagittarius_types::ValidatorId,
        unbonding: Vec<u64>,
    },
}

/// Unbonding times one `/proof/validator` may ask about.
pub const MAX_UNBONDING_PROOFS: usize = 16;

/// What answering sees.
pub(crate) struct View<'a, H> {
    pub hasher: &'a H,
    /// The exchange's configuration; `None` on the key-value application.
    pub config: Option<&'a Config>,
    /// Version 3: commitment 2 is certified.
    pub certifies_tree: bool,
    /// Version 2: epochs and their links exist.
    pub has_epochs: bool,
    /// The newest certified tree and its certificate's canonical bytes.
    pub tree: Option<(Height, &'a StateTree, Option<Vec<u8>>)>,
    pub wire: sagittarius_types::Wire,
    /// The epoch the node is in.
    pub epoch: EpochNumber,
    /// The stored link of an epoch: its boundary certificate's bytes and
    /// the next set (D-171).
    pub link: &'a dyn Fn(EpochNumber) -> Option<(Vec<u8>, Vec<ValidatorEntry>)>,
}

fn proven(view: &View<'_, impl Hasher>, tree: &StateTree, key: &[u8]) -> Value {
    let proof = tree.prove(view.hasher, key);
    let element = tree.get(view.hasher, key);
    json!({
        "key": hex(key),
        "element": element.map(hex),
        "proof": hex(&sagittarius_types::Encode::to_canonical_bytes(&proof)),
    })
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    let mut reader = Reader::new(bytes.get(at..at + 8)?, DecodeLimits::new(0, 0));
    u64::decode(&mut reader).ok()
}

/// D-222: a validator's stake elements, each proven present or absent.
fn stake<H: Hasher>(
    view: &View<'_, H>,
    tree: &StateTree,
    validator: &sagittarius_types::ValidatorId,
    unbonding: &[u64],
) -> Value {
    let at = |tag| proven(view, tree, &element::validator_key(tag, validator));
    let value = |tag, offset| {
        tree.get(view.hasher, &element::validator_key(tag, validator))
            .and_then(|e| u64_at(e, offset))
    };
    let mut registration = at(element::REGISTRATION);
    registration["operator"] = json!(
        tree.get(
            view.hasher,
            &element::validator_key(element::REGISTRATION, validator)
        )
        .and_then(|e| e.get(33..65).map(hex))
    );
    let mut bond = at(element::BOND);
    bond["bonded"] = json!(value(element::BOND, 33).unwrap_or(0));
    let mut served = at(element::SERVED);
    served["served_until"] = json!(value(element::SERVED, 33).unwrap_or(0));
    let caught = at(element::CAUGHT);
    let unbonding: Vec<Value> = unbonding
        .iter()
        .map(|t| {
            let key = element::stake(element::UNBONDING, &[validator, t]);
            let mut entry = proven(view, tree, &key);
            entry["requested_at"] = json!(t);
            entry["amount"] = json!(
                tree.get(view.hasher, &key)
                    .and_then(|e| u64_at(e, 41))
                    .unwrap_or(0)
            );
            entry
        })
        .collect();
    json!({
        "validator": hex(validator.as_bytes()),
        "registration": registration,
        "bond": bond,
        "caught": caught,
        "served": served,
        "unbonding": unbonding,
    })
}

/// The answer to `query`: an HTTP status and a JSON body.
#[allow(clippy::too_many_lines)] // one match over the proof kinds
pub(crate) fn answer<H: Hasher>(view: &View<'_, H>, query: &Query) -> (u16, Value) {
    if let Query::Epochs { from } = query {
        return epochs(view, *from);
    }
    let (Some(config), true) = (view.config, view.certifies_tree) else {
        return (
            404,
            json!({ "error": "state proofs need protocol version 3 (D-203)" }),
        );
    };
    let Some((height, tree, Some(bytes))) = &view.tree else {
        return (503, json!({ "error": "no certified state tree yet" }));
    };
    let Ok(cert) = decode_exact_with::<StateCertificate>(bytes, &view.wire) else {
        return (500, json!({ "error": "stored certificate undecodable" }));
    };
    if cert.claim.height != *height || cert.claim.state_root != tree.root() {
        return (
            500,
            json!({ "error": "the kept tree is not the certified one" }),
        );
    }
    let mut body = match query {
        Query::Account(account) => {
            let mut nonce = proven(view, tree, &element::nonce_key(account));
            let value = tree
                .get(view.hasher, &element::nonce_key(account))
                .and_then(|e| u64_at(e, 33));
            nonce["value"] = json!(value.unwrap_or(0));
            let balances: Vec<Value> = config
                .assets()
                .map(|asset| {
                    let key = element::balance_key(account, asset.id);
                    let mut entry = proven(view, tree, &key);
                    let e = tree.get(view.hasher, &key);
                    entry["asset"] = json!(asset.id.0);
                    entry["available"] = json!(e.and_then(|e| u64_at(e, 37)).unwrap_or(0));
                    entry["locked"] = json!(e.and_then(|e| u64_at(e, 45)).unwrap_or(0));
                    entry
                })
                .collect();
            json!({
                "account": hex(account.as_bytes()),
                "nonce": nonce,
                "balances": balances,
            })
        }
        Query::Order { market, id } => {
            if config.market(*market).is_none() {
                return (404, json!({ "error": "unknown market" }));
            }
            let key = element::order_key(*market, *id);
            let mut body = proven(view, tree, &key);
            let resting = tree.get(view.hasher, &key).map(|e| {
                json!({
                    "owner": e.get(19..51).map(hex),
                    "side": match e.get(51) {
                        Some(0) => "bid",
                        _ => "ask",
                    },
                    "price": u64_at(e, 52),
                    "remaining": u64_at(e, 60),
                })
            });
            body["market"] = json!(market.0);
            body["order"] = json!(order_id_text(*id));
            body["resting"] = json!(resting);
            body
        }
        Query::Agent { account, agent } => {
            let key = element::agent_key(account, agent);
            let mut body = proven(view, tree, &key);
            // 0x05 ‖ account ‖ agent ‖ approval ‖ expires_at ‖ nonce ‖ name.
            let record = tree.get(view.hasher, &key).map(|e| {
                let name = e.get(93..).map(|n| String::from_utf8_lossy(n).into_owned());
                json!({
                    "approval": u64_at(e, 65),
                    "expires_at": u64_at(e, 73),
                    "nonce": u64_at(e, 81),
                    "name": name,
                })
            });
            body["account"] = json!(hex(account.as_bytes()));
            body["agent"] = json!(hex(agent.as_bytes()));
            body["record"] = json!(record);
            body
        }
        Query::Validator {
            validator,
            unbonding,
        } => {
            if config.bonding().is_none() {
                return (
                    404,
                    json!({ "error": "bonds need protocol version 5 (D-220)" }),
                );
            }
            stake(view, tree, validator, unbonding)
        }
        Query::Epochs { .. } => unreachable!("answered above"),
    };
    body["height"] = json!(height.get());
    body["block_id"] = json!(hex(cert.claim.block_id.as_bytes()));
    body["epoch"] = json!(cert.epoch.get());
    body["root"] = json!(hex(tree.root().as_bytes()));
    body["certificate"] = json!(hex(bytes));
    (200, body)
}

fn epochs<H: Hasher>(view: &View<'_, H>, from: EpochNumber) -> (u16, Value) {
    if !view.has_epochs {
        return (
            404,
            json!({ "error": "epochs need protocol version 2 (D-154)" }),
        );
    }
    let end = view
        .epoch
        .get()
        .min(from.get().saturating_add(LINKS_PER_PAGE));
    let mut links = Vec::new();
    for e in from.get()..end {
        let epoch = EpochNumber::new(e);
        let Some((bytes, validators)) = (view.link)(epoch) else {
            return (
                404,
                json!({ "error": format!("no link held for epoch {e}"), "epoch": e }),
            );
        };
        let Ok(certificate) = decode_exact_with::<StateCertificate>(&bytes, &view.wire) else {
            return (500, json!({ "error": "stored certificate undecodable" }));
        };
        let link = EpochLink {
            certificate,
            validators: validators.clone(),
        };
        links.push(json!({
            "epoch": e,
            "validators": validators.iter().map(|v| json!({
                "id": hex(v.id.as_bytes()),
                "public_key": hex(v.public_key.as_bytes()),
                "power": v.voting_power.get(),
            })).collect::<Vec<_>>(),
            "link": hex(&sagittarius_types::Encode::to_canonical_bytes(&link)),
        }));
    }
    let next = (end < view.epoch.get()).then_some(end);
    (
        200,
        json!({
            "from": from.get(),
            "epoch": view.epoch.get(),
            "links": links,
            "next": next,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_keep_the_newest_certified_tree_and_the_pending_above_it() {
        let mut v = Versions::default();
        let tree = |n: u8| {
            let key = [n];
            let element = [n, n];
            StateTree::build(
                &sagittarius_crypto::Blake3Hasher,
                [(key.as_slice(), element.as_slice())],
            )
        };
        assert!(v.newest().is_none());
        v.keep(Height::new(10), tree(1));
        v.keep(Height::new(20), tree(2));
        assert!(v.newest().is_none(), "nothing certified");
        v.certified(Height::new(20));
        assert_eq!(
            v.newest().map(|(h, t)| (h, t.root())),
            Some((Height::new(20), tree(2).root()))
        );
        assert_eq!(v.len(), 1, "the older version went");
        v.keep(Height::new(30), tree(3));
        v.certified(Height::new(10));
        assert_eq!(
            v.newest().map(|(h, _)| h),
            Some(Height::new(20)),
            "never backwards"
        );
        v.keep(Height::new(10), tree(1));
        assert_eq!(v.len(), 2, "nothing below the certified height is kept");
        // A certificate formed before this node executed the height: the
        // previous version answers until it is held.
        v.certified(Height::new(40));
        assert_eq!(v.newest().map(|(h, _)| h), Some(Height::new(20)));
        v.keep(Height::new(40), tree(4));
        assert_eq!(v.newest().map(|(h, _)| h), Some(Height::new(40)));
        for h in 1..=u64::try_from(VERSIONS_KEPT).unwrap() + 5 {
            v.keep(Height::new(40 + 10 * h), tree(5));
        }
        assert_eq!(
            v.len(),
            VERSIONS_KEPT + 1,
            "the served version and a bounded pending, while certificates stall"
        );
    }

    /// A certificate that forms before this node executes its height (its
    /// peers' votes reach a quorum first) must not leave the node without
    /// an answer, nor may a stall of certificates evict the version served:
    /// found by the light client on the devnet (E8.5).
    #[test]
    fn the_served_version_stays_until_the_newly_certified_tree_is_held() {
        let mut v = Versions::default();
        let tree = |n: u8| {
            StateTree::build(
                &sagittarius_crypto::Blake3Hasher,
                [([n].as_slice(), [n, n].as_slice())],
            )
        };
        v.keep(Height::new(10), tree(1));
        v.certified(Height::new(10));
        v.keep(Height::new(20), tree(2));
        v.certified(Height::new(30));
        assert_eq!(
            v.newest().map(|(h, t)| (h, t.root())),
            Some((Height::new(10), tree(1).root())),
            "30 is certified but not executed here: 10 still answers"
        );
        v.keep(Height::new(30), tree(3));
        assert_eq!(v.newest().map(|(h, _)| h), Some(Height::new(30)));
        assert_eq!(v.len(), 1, "20 was never certified, and 10 is superseded");
        for h in 1..=u64::try_from(VERSIONS_KEPT).unwrap() + 5 {
            v.keep(Height::new(30 + 10 * h), tree(5));
        }
        assert_eq!(
            v.newest().map(|(h, _)| h),
            Some(Height::new(30)),
            "a stall evicts pending versions, never the one served"
        );
    }

    /// `/epochs` pages: at most [`LINKS_PER_PAGE`] links from the asked
    /// epoch up to the current one, `next` while more remain; a missing
    /// link, or a chain without epochs, is a 404.
    #[test]
    fn epoch_links_come_in_pages() {
        use sagittarius_types::{
            BlockId, CertificateProof, Digest, ProtocolLimits, SignerBitmap, StateClaim, Wire,
        };
        let wire = Wire::with_epochs(2, ProtocolLimits::DEFAULT, 1_000);
        let link = |epoch: EpochNumber| {
            let cert = StateCertificate {
                epoch,
                claim: StateClaim {
                    height: Height::new((epoch.get() + 1) * 1_000),
                    block_id: BlockId::new(Digest::new([1; 32])),
                    commitment: 1,
                    state_root: Digest::new([2; 32]),
                    next_set_hash: Some(Digest::new([3; 32])),
                },
                signers: SignerBitmap::from_indices([], 4).unwrap(),
                proof: CertificateProof::Individual(Vec::new()),
            };
            (epoch.get() != 7).then(|| {
                (
                    sagittarius_types::Encode::to_canonical_bytes(&cert),
                    Vec::new(),
                )
            })
        };
        let view = |epoch: u64, has_epochs: bool| View {
            hasher: &sagittarius_crypto::Blake3Hasher,
            config: None,
            certifies_tree: false,
            has_epochs,
            tree: None,
            wire,
            epoch: EpochNumber::new(epoch),
            link: &link,
        };
        let ask = |v: &View<'_, sagittarius_crypto::Blake3Hasher>, from: u64| {
            answer(
                v,
                &Query::Epochs {
                    from: EpochNumber::new(from),
                },
            )
        };
        let (code, body) = ask(&view(40, true), 0);
        assert_eq!(code, 404, "epoch 7's link is missing: {body}");
        let (code, body) = ask(&view(40, true), 10);
        assert_eq!(code, 200);
        assert_eq!(body["links"].as_array().unwrap().len(), 16);
        assert_eq!(body["links"][0]["epoch"], 10);
        assert_eq!(body["next"], 26);
        let (_, body) = ask(&view(40, true), 26);
        assert_eq!(body["links"].as_array().unwrap().len(), 14);
        assert!(body["next"].is_null());
        let (_, body) = ask(&view(40, true), 45);
        assert_eq!(
            body["links"].as_array().unwrap().len(),
            0,
            "past the current epoch"
        );
        assert!(body["next"].is_null());
        assert_eq!(ask(&view(40, false), 0).0, 404);
        // Proofs need version 3.
        assert_eq!(
            answer(
                &view(40, true),
                &Query::Account(sagittarius_types::AccountId::new(Digest::new([0; 32])))
            )
            .0,
            404
        );
    }

    /// Proofs come from the tree the certificate names, for the market
    /// asked: an order in a second market proves present there and absent
    /// in the first, and a kept tree whose root is not the certificate's is
    /// an error, never an answer.
    #[test]
    fn proofs_check_the_kept_tree_and_take_the_market_asked() {
        use sagittarius_crypto::Blake3Hasher;
        use sagittarius_orderbook::{Asset, AssetId, Limits, Market, Side};
        use sagittarius_types::{
            AccountId, BlockId, CertificateProof, Digest, ProtocolLimits, SignerBitmap, StateClaim,
            Wire,
        };
        let market = |id: u32| Market {
            id: MarketId(id),
            base: AssetId(0),
            quote: AssetId(1),
            lot_size: 1,
            tick_value: 1,
            min_lots: 1,
            maker_fee_bps: 0,
            taker_fee_bps: 0,
        };
        let asset = |id: u32| Asset {
            id: AssetId(id),
            symbol: vec![b'A' + u8::try_from(id).unwrap()],
            decimals: 0,
        };
        let owner = AccountId::new(Digest::new([9; 32]));
        let config = Config::new(
            vec![asset(0), asset(1)],
            vec![market(0), market(1)],
            owner,
            None,
            Limits::D118,
        )
        .unwrap();
        let id = OrderId::new(3, 0, 0);
        let order = element::order(MarketId(1), id, &owner, Side::Bid, 7, 2);
        let key = element::key(&order).unwrap().to_vec();
        let tree = StateTree::build(&Blake3Hasher, [(key.as_slice(), order.as_slice())]);
        let wire = Wire::with_epochs(3, ProtocolLimits::DEFAULT, 1_000);
        let cert = |root: Digest| {
            sagittarius_types::Encode::to_canonical_bytes(&StateCertificate {
                epoch: EpochNumber::ZERO,
                claim: StateClaim {
                    height: Height::new(10),
                    block_id: BlockId::new(Digest::new([1; 32])),
                    commitment: 2,
                    state_root: root,
                    next_set_hash: None,
                },
                signers: SignerBitmap::from_indices([], 4).unwrap(),
                proof: CertificateProof::Individual(Vec::new()),
            })
        };
        let no_link = |_| None;
        let view = |bytes: Vec<u8>| View {
            hasher: &Blake3Hasher,
            config: Some(&config),
            certifies_tree: true,
            has_epochs: true,
            tree: Some((Height::new(10), &tree, Some(bytes))),
            wire,
            epoch: EpochNumber::ZERO,
            link: &no_link,
        };
        let good = view(cert(tree.root()));
        let (code, body) = answer(
            &good,
            &Query::Order {
                market: MarketId(1),
                id,
            },
        );
        assert_eq!(code, 200, "{body}");
        assert_eq!(body["element"], hex(&order));
        assert_eq!(body["resting"]["side"], "bid");
        assert_eq!(body["resting"]["remaining"], 2);
        let (code, body) = answer(
            &good,
            &Query::Order {
                market: MarketId(0),
                id,
            },
        );
        assert_eq!(code, 200);
        assert!(
            body["element"].is_null() && body["resting"].is_null(),
            "{body}"
        );
        let (code, _) = answer(
            &good,
            &Query::Order {
                market: MarketId(5),
                id,
            },
        );
        assert_eq!(code, 404);
        let other = view(cert(Digest::new([4; 32])));
        let (code, body) = answer(&other, &Query::Account(owner));
        assert_eq!(code, 500, "{body}");
        let none = View {
            tree: None,
            ..view(cert(tree.root()))
        };
        assert_eq!(answer(&none, &Query::Account(owner)).0, 503);
    }
}
