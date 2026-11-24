//! Commitment version 2 (D-202): a compact binary sparse Merkle tree over
//! state elements, with proofs of presence and of absence.
//!
//! ```text
//! path(key)        = BLAKE3(StateKey, key)              bits read from the most significant
//! leaf(path, e)    = BLAKE3(StateLeaf, path ‖ e)
//! node(l, r)       = BLAKE3(StateNode, l ‖ r)
//! empty subtree    = 32 zero bytes
//! subtree of one element = that element's leaf
//! StateProof       = siblings Vec<[32]> (≤ 256, root first) ‖ 0x00 | 0x01 ‖ element Bytes (≤ 128)
//! ```
//!
//! The tree is persistent (D-204): nodes are immutable and shared, so an
//! update makes new nodes only on the paths it changes, and a clone is a
//! version that later updates leave as it was. Keeping the tree as of a
//! certified height costs one clone.
//!
//! The tree does not know what a key is: [`StateTree::apply`] takes each
//! element with its key, and [`verify`] asks the caller for the key of the
//! element that ends a proof (the order book's `element::key`).

use std::sync::Arc;

use sagittarius_types::{Decode, DecodeError, Digest, Domain, Encode, Hasher, Reader};

/// The most siblings a proof may carry: one per bit of a path.
pub const MAX_SIBLINGS: usize = 256;
/// The longest element a proof may carry.
pub const MAX_ELEMENT: usize = 128;

const EMPTY: Digest = Digest::new([0; 32]);

/// An element's path: `BLAKE3(StateKey, key)`.
pub fn path(hasher: &impl Hasher, key: &[u8]) -> Digest {
    hasher.digest(Domain::StateKey, key)
}

/// An element's leaf: `BLAKE3(StateLeaf, path ‖ element)`.
pub fn leaf(hasher: &impl Hasher, path: &Digest, element: &[u8]) -> Digest {
    let mut preimage = Vec::with_capacity(32 + element.len());
    preimage.extend_from_slice(path.as_bytes());
    preimage.extend_from_slice(element);
    hasher.digest(Domain::StateLeaf, &preimage)
}

/// An inner node: `BLAKE3(StateNode, left ‖ right)`.
pub fn node(hasher: &impl Hasher, left: &Digest, right: &Digest) -> Digest {
    let mut preimage = [0u8; 64];
    preimage[..32].copy_from_slice(left.as_bytes());
    preimage[32..].copy_from_slice(right.as_bytes());
    hasher.digest(Domain::StateNode, &preimage)
}

/// Bit `i` of `path`, most significant first: 0 goes left, 1 right.
fn bit(path: &Digest, i: usize) -> usize {
    usize::from((path.as_bytes()[i / 8] >> (7 - i % 8)) & 1)
}

#[derive(Debug)]
enum Node {
    Leaf {
        path: Digest,
        element: Box<[u8]>,
        hash: Digest,
    },
    /// Two subtrees holding at least two elements between them.
    Branch {
        hash: Digest,
        elements: u64,
        children: [Option<Arc<Node>>; 2],
    },
}

impl Node {
    fn hash(&self) -> &Digest {
        match self {
            Self::Leaf { hash, .. } | Self::Branch { hash, .. } => hash,
        }
    }

    fn elements(&self) -> u64 {
        match self {
            Self::Leaf { .. } => 1,
            Self::Branch { elements, .. } => *elements,
        }
    }
}

fn hash_of(node: Option<&Arc<Node>>) -> &Digest {
    node.map_or(&EMPTY, |n| n.hash())
}

/// Two trees are equal when their roots are: the root commits to every
/// element (D-202).
impl PartialEq for StateTree {
    fn eq(&self, other: &Self) -> bool {
        self.root() == other.root()
    }
}

impl Eq for StateTree {}

/// What a subtree is rebuilt from: a leaf it already had, or a new element.
enum Entry<'a> {
    Kept(Arc<Node>),
    New(Digest, &'a [u8]),
}

impl Entry<'_> {
    fn path(&self) -> &Digest {
        match self {
            Self::Kept(node) => match &**node {
                Node::Leaf { path, .. } => path,
                Node::Branch { .. } => unreachable!("only leaves are kept whole"),
            },
            Self::New(path, _) => path,
        }
    }
}

/// One change for [`StateTree::apply`]: the element now under `path`, or
/// `None` if there is none.
struct Change<'a> {
    path: Digest,
    element: Option<&'a [u8]>,
}

/// The tree of D-202. Cloning it is cheap and keeps that version.
#[derive(Clone, Debug, Default)]
pub struct StateTree {
    root: Option<Arc<Node>>,
}

impl StateTree {
    /// The empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// The tree of `(key, element)` pairs, whose keys are distinct.
    ///
    /// # Panics
    ///
    /// If two keys repeat, or if two distinct keys share a path (a BLAKE3
    /// collision).
    pub fn build<'a>(
        hasher: &impl Hasher,
        elements: impl IntoIterator<Item = (&'a [u8], &'a [u8])>,
    ) -> Self {
        let mut entries: Vec<Entry<'a>> = elements
            .into_iter()
            .map(|(key, element)| Entry::New(path(hasher, key), element))
            .collect();
        entries.sort_by(|a, b| a.path().cmp(b.path()));
        assert!(
            entries.windows(2).all(|w| w[0].path() != w[1].path()),
            "state tree keys are distinct"
        );
        Self {
            root: build(hasher, 0, entries),
        }
    }

    /// The certified value of commitment version 2: the root's hash, 32
    /// zero bytes for the empty tree.
    pub fn root(&self) -> Digest {
        *hash_of(self.root.as_ref())
    }

    /// How many elements the tree holds.
    pub fn len(&self) -> u64 {
        self.root.as_ref().map_or(0, |n| n.elements())
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// Applies `(key, element)` changes: `Some` puts the element under its
    /// key, `None` removes what is there. Each key appears at most once.
    /// Only the paths of changed keys are rehashed.
    ///
    /// # Panics
    ///
    /// If a key repeats.
    pub fn apply<'a>(
        &mut self,
        hasher: &impl Hasher,
        changes: impl IntoIterator<Item = (&'a [u8], Option<&'a [u8]>)>,
    ) {
        let mut changes: Vec<Change<'a>> = changes
            .into_iter()
            .map(|(key, element)| Change {
                path: path(hasher, key),
                element,
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        changes.sort_by_key(|c| c.path);
        assert!(
            changes.windows(2).all(|w| w[0].path != w[1].path),
            "each key changes once per update"
        );
        self.root = update(hasher, self.root.as_ref(), 0, &changes);
    }

    /// The element under `key`, if any.
    pub fn get(&self, hasher: &impl Hasher, key: &[u8]) -> Option<&[u8]> {
        let path = path(hasher, key);
        let mut current = self.root.as_ref();
        let mut depth = 0;
        loop {
            match current.map(|n| &**n) {
                None => return None,
                Some(Node::Leaf {
                    path: at, element, ..
                }) => return (*at == path).then_some(&**element),
                Some(Node::Branch { children, .. }) => {
                    current = children[bit(&path, depth)].as_ref();
                    depth += 1;
                }
            }
        }
    }

    /// A proof that `key` holds its element, or holds none.
    pub fn prove(&self, hasher: &impl Hasher, key: &[u8]) -> StateProof {
        let path = path(hasher, key);
        let mut siblings = Vec::new();
        let mut current = self.root.as_ref();
        loop {
            match current.map(|n| &**n) {
                None => {
                    return StateProof {
                        siblings,
                        terminal: None,
                    };
                }
                Some(Node::Leaf { element, .. }) => {
                    return StateProof {
                        siblings,
                        terminal: Some(element.to_vec()),
                    };
                }
                Some(Node::Branch { children, .. }) => {
                    let b = bit(&path, siblings.len());
                    siblings.push(*hash_of(children[1 - b].as_ref()));
                    current = children[b].as_ref();
                }
            }
        }
    }

    /// Every element, in path order.
    pub fn elements(&self) -> Vec<&[u8]> {
        let mut out = Vec::new();
        let mut stack: Vec<&Node> = self.root.iter().map(|n| &**n).collect();
        while let Some(n) = stack.pop() {
            match n {
                Node::Leaf { element, .. } => out.push(&**element),
                Node::Branch { children, .. } => {
                    stack.extend(children.iter().rev().flatten().map(|c| &**c));
                }
            }
        }
        out
    }
}

/// The subtree at `depth` of `entries`, sorted by path and sharing their
/// first `depth` bits.
fn build(hasher: &impl Hasher, depth: usize, mut entries: Vec<Entry<'_>>) -> Option<Arc<Node>> {
    match entries.len() {
        0 => None,
        1 => Some(match entries.pop().expect("one entry") {
            Entry::Kept(leaf) => leaf,
            Entry::New(path, element) => Arc::new(Node::Leaf {
                hash: leaf(hasher, &path, element),
                path,
                element: element.into(),
            }),
        }),
        _ => {
            debug_assert!(depth < MAX_SIBLINGS, "distinct paths part before bit 256");
            let split = entries.partition_point(|e| bit(e.path(), depth) == 0);
            let right = entries.split_off(split);
            join(
                hasher,
                build(hasher, depth + 1, entries),
                build(hasher, depth + 1, right),
            )
        }
    }
}

/// A subtree from its two halves: empty, the one leaf of a half, or a
/// branch.
fn join(
    hasher: &impl Hasher,
    left: Option<Arc<Node>>,
    right: Option<Arc<Node>>,
) -> Option<Arc<Node>> {
    match (left, right) {
        (None, None) => None,
        (Some(only), None) | (None, Some(only)) if matches!(*only, Node::Leaf { .. }) => Some(only),
        (left, right) => Some(Arc::new(Node::Branch {
            hash: node(hasher, hash_of(left.as_ref()), hash_of(right.as_ref())),
            elements: left.as_ref().map_or(0, |n| n.elements())
                + right.as_ref().map_or(0, |n| n.elements()),
            children: [left, right],
        })),
    }
}

/// `node` at `depth` after `changes`, sorted by path and sharing its first
/// `depth` bits.
fn update(
    hasher: &impl Hasher,
    current: Option<&Arc<Node>>,
    depth: usize,
    changes: &[Change<'_>],
) -> Option<Arc<Node>> {
    if changes.is_empty() {
        return current.cloned();
    }
    if let Some(Node::Branch { children, .. }) = current.map(|n| &**n) {
        let split = changes.partition_point(|c| bit(&c.path, depth) == 0);
        let left = update(hasher, children[0].as_ref(), depth + 1, &changes[..split]);
        let right = update(hasher, children[1].as_ref(), depth + 1, &changes[split..]);
        let same = |new: &Option<Arc<Node>>, old: &Option<Arc<Node>>| match (new, old) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if same(&left, &children[0]) && same(&right, &children[1]) {
            return current.cloned();
        }
        return join(hasher, left, right);
    }
    // An empty subtree or a single leaf: rebuilt from the leaf, unless a
    // change replaces it, and the elements the changes put in.
    let kept = current.filter(|n| match &***n {
        Node::Leaf { path, .. } => changes.binary_search_by(|c| c.path.cmp(path)).is_err(),
        Node::Branch { .. } => false,
    });
    let mut entries: Vec<Entry<'_>> = changes
        .iter()
        .filter_map(|c| c.element.map(|e| Entry::New(c.path, e)))
        .collect();
    if let Some(leaf) = kept {
        let kept = Entry::Kept(Arc::clone(leaf));
        let at = entries.partition_point(|e| e.path() < kept.path());
        entries.insert(at, kept);
    }
    build(hasher, depth, entries)
}

/// A proof against a commitment version 2 root (D-202): the siblings from
/// the root down, and what ends the path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateProof {
    pub siblings: Vec<Digest>,
    /// `None`: the path ends on an empty subtree. `Some`: on the one
    /// element of its subtree, the element asked for or another one.
    pub terminal: Option<Vec<u8>>,
}

/// Why a proof does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofError {
    TooManySiblings,
    ElementTooLong,
    /// The ending element has no key.
    NotAnElement,
    /// The ending element's path leaves the asked path above it.
    OffPath,
    /// The proof reaches another root.
    WrongRoot,
}

impl std::fmt::Display for ProofError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooManySiblings => "too many siblings",
            Self::ElementTooLong => "element too long",
            Self::NotAnElement => "not a state element",
            Self::OffPath => "the element is not on the path",
            Self::WrongRoot => "the proof does not reach the root",
        })
    }
}

impl std::error::Error for ProofError {}

/// Checks `proof` for `key` against `root`. `Ok(Some(element))`: the key
/// holds that element; `Ok(None)`: it holds none. `key_of` names an
/// element's key.
pub fn verify<'p>(
    hasher: &impl Hasher,
    root: &Digest,
    key: &[u8],
    proof: &'p StateProof,
    key_of: impl Fn(&[u8]) -> Option<&[u8]>,
) -> Result<Option<&'p [u8]>, ProofError> {
    let depth = proof.siblings.len();
    if depth > MAX_SIBLINGS {
        return Err(ProofError::TooManySiblings);
    }
    let path = path(hasher, key);
    let (mut current, present) = match &proof.terminal {
        None => (EMPTY, None),
        Some(element) => {
            if element.len() > MAX_ELEMENT {
                return Err(ProofError::ElementTooLong);
            }
            let other_key = key_of(element).ok_or(ProofError::NotAnElement)?;
            let other = self::path(hasher, other_key);
            // D-202: the leaf must lie under the asked path, on as many bits
            // as there are siblings.
            if (0..depth).any(|i| bit(&other, i) != bit(&path, i)) {
                return Err(ProofError::OffPath);
            }
            let present = (other_key == key).then_some(element.as_slice());
            (leaf(hasher, &other, element), present)
        }
    };
    for (i, sibling) in proof.siblings.iter().enumerate().rev() {
        current = if bit(&path, i) == 0 {
            node(hasher, &current, sibling)
        } else {
            node(hasher, sibling, &current)
        };
    }
    if current != *root {
        return Err(ProofError::WrongRoot);
    }
    Ok(present)
}

impl Encode for StateProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.siblings.encode(out);
        self.terminal.encode(out);
    }
}

impl Decode for StateProof {
    /// Refuses more than [`MAX_SIBLINGS`] siblings or an element over
    /// [`MAX_ELEMENT`] bytes, whatever the reader's limits.
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let count = reader.seq_len()?;
        if count > MAX_SIBLINGS {
            return Err(DecodeError::Invalid("too many siblings"));
        }
        let mut siblings = Vec::with_capacity(count);
        for _ in 0..count {
            siblings.push(Digest::decode(reader)?);
        }
        let terminal = match u8::decode(reader)? {
            0 => None,
            1 => {
                let element = reader.bytes()?;
                if element.len() > MAX_ELEMENT {
                    return Err(DecodeError::Invalid("element too long"));
                }
                Some(element.to_vec())
            }
            tag => {
                return Err(DecodeError::InvalidTag {
                    type_name: "StateProof end",
                    tag,
                });
            }
        };
        Ok(Self { siblings, terminal })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use sagittarius_crypto::Blake3Hasher;
    use sagittarius_types::{DecodeLimits, decode_exact};
    use std::collections::BTreeMap;

    const H: Blake3Hasher = Blake3Hasher;

    /// Test elements: a one-byte key, then the value.
    fn key_of(element: &[u8]) -> Option<&[u8]> {
        element.get(..1)
    }

    fn element(key: u8, value: u8) -> Vec<u8> {
        vec![key, value]
    }

    /// The root by D-202's definition, from scratch.
    fn reference(items: &BTreeMap<u8, u8>) -> Digest {
        fn subtree(items: &[(Digest, Vec<u8>)], depth: usize) -> Digest {
            match items {
                [] => EMPTY,
                [(path, e)] => leaf(&H, path, e),
                _ => {
                    let split = items.partition_point(|(p, _)| bit(p, depth) == 0);
                    node(
                        &H,
                        &subtree(&items[..split], depth + 1),
                        &subtree(&items[split..], depth + 1),
                    )
                }
            }
        }
        let mut list: Vec<(Digest, Vec<u8>)> = items
            .iter()
            .map(|(&k, &v)| (path(&H, &[k]), element(k, v)))
            .collect();
        list.sort();
        subtree(&list, 0)
    }

    fn tree_of(items: &BTreeMap<u8, u8>) -> StateTree {
        let elements: Vec<(Vec<u8>, Vec<u8>)> = items
            .iter()
            .map(|(&k, &v)| (vec![k], element(k, v)))
            .collect();
        StateTree::build(
            &H,
            elements.iter().map(|(k, e)| (k.as_slice(), e.as_slice())),
        )
    }

    #[test]
    fn empty_and_single() {
        let tree = StateTree::new();
        assert_eq!(tree.root(), EMPTY);
        assert!(tree.is_empty());
        let one = tree_of(&BTreeMap::from([(7, 1)]));
        assert_eq!(one.root(), leaf(&H, &path(&H, &[7]), &[7, 1]));
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn a_version_survives_later_updates() {
        let mut tree = tree_of(&(0..50).map(|k| (k, k)).collect());
        let kept = tree.clone();
        let before = kept.root();
        let proof = kept.prove(&H, &[3]);
        tree.apply(&H, [([3u8].as_slice(), Some([3u8, 99].as_slice()))]);
        tree.apply(&H, [([4u8].as_slice(), None)]);
        assert_ne!(tree.root(), before);
        assert_eq!(kept.root(), before);
        assert_eq!(kept.prove(&H, &[3]), proof);
        assert_eq!(
            verify(&H, &before, &[3], &proof, key_of),
            Ok(Some([3u8, 3].as_slice()))
        );
    }

    #[test]
    fn a_change_that_changes_nothing_keeps_the_nodes() {
        let mut tree = tree_of(&(0..20).map(|k| (k, k)).collect());
        let before = tree.clone();
        tree.apply(&H, [([200u8].as_slice(), None)]);
        assert!(Arc::ptr_eq(
            tree.root.as_ref().unwrap(),
            before.root.as_ref().unwrap()
        ));
    }

    #[test]
    fn decoding_refuses_oversized_proofs() {
        let limits = DecodeLimits::new(u32::MAX, u32::MAX);
        let mut long = StateProof {
            siblings: vec![EMPTY; MAX_SIBLINGS + 1],
            terminal: None,
        };
        assert!(decode_exact::<StateProof>(&long.to_canonical_bytes(), limits).is_err());
        long.siblings.pop();
        assert!(decode_exact::<StateProof>(&long.to_canonical_bytes(), limits).is_ok());
        let wide = StateProof {
            siblings: Vec::new(),
            terminal: Some(vec![0; MAX_ELEMENT + 1]),
        };
        assert!(decode_exact::<StateProof>(&wide.to_canonical_bytes(), limits).is_err());
        assert_eq!(
            verify(&H, &EMPTY, &[0], &long, key_of),
            Err(ProofError::WrongRoot)
        );
        long.siblings.push(EMPTY);
        assert_eq!(
            verify(&H, &EMPTY, &[0], &long, key_of),
            Err(ProofError::TooManySiblings)
        );
        assert_eq!(
            verify(&H, &EMPTY, &[0], &wide, key_of),
            Err(ProofError::ElementTooLong)
        );
    }

    proptest! {
        /// Incremental updates, block by block, equal the definition from
        /// scratch; every key proves what it holds, against that root only.
        #[test]
        fn updates_match_the_definition_and_prove(
            start in prop::collection::btree_map(any::<u8>(), any::<u8>(), 0..40),
            blocks in prop::collection::vec(
                prop::collection::btree_map(any::<u8>(), prop::option::of(any::<u8>()), 0..12),
                1..6,
            ),
        ) {
            let mut items = start;
            let mut tree = tree_of(&items);
            prop_assert_eq!(tree.root(), reference(&items));
            for block in blocks {
                let old = tree.clone();
                let old_items = items.clone();
                let elements: Vec<(Vec<u8>, Option<Vec<u8>>)> = block
                    .iter()
                    .map(|(&k, v)| (vec![k], v.map(|v| element(k, v))))
                    .collect();
                tree.apply(&H, elements.iter().map(|(k, e)| (k.as_slice(), e.as_deref())));
                for (&k, v) in &block {
                    match v {
                        Some(v) => { items.insert(k, *v); }
                        None => { items.remove(&k); }
                    }
                }
                let root = tree.root();
                prop_assert_eq!(root, reference(&items));
                prop_assert_eq!(tree.len(), items.len() as u64);
                prop_assert_eq!(old.root(), reference(&old_items));
                prop_assert_eq!(tree.root(), tree_of(&items).root());
                for k in 0..=255u8 {
                    let proof = tree.prove(&H, &[k]);
                    let want = items.get(&k).map(|&v| element(k, v));
                    let got = verify(&H, &root, &[k], &proof, key_of);
                    prop_assert_eq!(got.map(|e| e.map(<[u8]>::to_vec)), Ok(want.clone()));
                    prop_assert_eq!(tree.get(&H, &[k]).map(<[u8]>::to_vec), want);
                    if items.get(&k) != old_items.get(&k) {
                        prop_assert!(verify(&H, &old.root(), &[k], &proof, key_of).is_err());
                    }
                    let decoded: StateProof = decode_exact(
                        &proof.to_canonical_bytes(),
                        DecodeLimits::new(u32::MAX, u32::MAX),
                    ).unwrap();
                    prop_assert_eq!(decoded, proof);
                }
            }
        }

        /// A changed sibling or ending element never verifies.
        #[test]
        fn tampered_proofs_fail(
            items in prop::collection::btree_map(any::<u8>(), any::<u8>(), 2..40),
            k in any::<u8>(),
            flip in any::<u8>(),
        ) {
            let tree = tree_of(&items);
            let root = tree.root();
            let proof = tree.prove(&H, &[k]);
            if !proof.siblings.is_empty() {
                let mut bad = proof.clone();
                let i = usize::from(flip) % bad.siblings.len();
                let mut bytes = *bad.siblings[i].as_bytes();
                bytes[usize::from(flip) % 32] ^= 1;
                bad.siblings[i] = Digest::new(bytes);
                prop_assert!(verify(&H, &root, &[k], &bad, key_of).is_err());
                let mut short = proof.clone();
                short.siblings.pop();
                prop_assert!(verify(&H, &root, &[k], &short, key_of).is_err());
            }
            if let Some(e) = &proof.terminal {
                let mut bad = proof.clone();
                bad.terminal = Some(vec![e[0], e[1].wrapping_add(1)]);
                prop_assert!(verify(&H, &root, &[k], &bad, key_of).is_err());
                bad.terminal = None;
                prop_assert!(verify(&H, &root, &[k], &bad, key_of).is_err());
            }
        }
    }
}
