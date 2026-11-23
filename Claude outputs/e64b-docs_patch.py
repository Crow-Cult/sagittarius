#!/usr/bin/env python3
"""E6.4 part 2 doc edits (2026-11-22): decisions D-170 to D-172 (and D-169
extended), protocol.md transport, checkpoint sync and followers, planning.md
E6.4 done, verification.md coverage. Run from the repo root."""
import sys
from pathlib import Path


def edit(path, pairs):
    p = Path(path)
    s = p.read_text()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f"{path}: expected one match for {old[:70]!r}, found {s.count(old)}")
        s = s.replace(old, new)
    p.write_text(s)
    print("edited", path)


ROWS = """| D-170 | Transport membership (E6.4; refines D-75, D-77): any node whose key signs its Noise key for this chain may connect, its ID derived from the key as validator IDs are; the node, not the transport, decides what counts: consensus messages only from the set of the epoch they name (the current one from the store, the next one from execution's pending set), sync and checkpoint requests from anyone within per-peer budgets (64 sync answers a second, bursts of 64; 4 checkpoint offers a minute, bursts of 2); every peer with a configured address is dialed, and when both of a pair dial, both keep the session the lower ID dialed (the higher waits up to a second first); peers are created as they connect, up to 256, evicting an idle one that only dialed in, and the epoch's validators are always admitted; broadcasts reach the current epoch's validators | Followers and joining validators need no change on the validators they use; sets change without restarting the transport, and strangers cost bounded work. |
| D-171 | Epoch proofs in checkpoint sync (E6.4; refines D-130, D-152): from version 2 a `SnapshotRequest` names the epoch the asker holds and the offer carries one `EpochLink` (the boundary state certificate and the next set) per epoch from it to the checkpoint's, at most 1,024; the asker checks them in order from its own set, verifies the checkpoint and its range under the checkpoint epoch's set, and records the epochs with the new base in one transaction; a checkpoint at a boundary leaves the node at the start of the next epoch, rooted at the closing block; a different proof for an epoch already held is refused (`ConflictingEpoch`); each store keeps every boundary certificate as its epoch's proof and never prunes them | One exchange gives a node far behind both the state and the sets to verify it with; refusing a second proof for a held epoch is the defence against keys of a past set (fault assumption across epochs). |
| D-172 | Followers (E6.4; D-153): a node whose key is not in the current set runs without a reducer: it pulls committed ranges one at a time from its finalized tip, from any connected peer, checks each without a block tree (anchored by the last block's QC, C1 on its parent, nothing above the boundary final, `verify_committed`), stores, executes and begins each next epoch itself, polling again at once after progress and every 4Δ otherwise; it signs nothing and answers committed-range requests from its store; at a boundary whose set holds its key it starts validating on the closing block, and a validator outside the next set follows from there; a node that hears an earlier epoch's message from a member of that epoch answers it, within its budget, with a message of its own epoch, so a validator that left and missed the closing commit range-syncs to the boundary (extends D-169); until set changes can be submitted (E6.5), a node's `set_changes` setting puts given set-change entries first in its proposals | Followers lag by two blocks and a poll, add nothing to validators' fan-out, and reuse range sync's format and checks; a leaving validator otherwise hears nothing of the next epoch. |
"""

edit("docs/decisions.md", [
    ("D-165 to D-169, the E6.4 handoff choices, on 2026-11-14);",
     "D-165 to D-169, the E6.4 handoff choices, on 2026-11-14; D-170 to D-172, the E6.4 membership, checkpoint and follower choices, on 2026-11-22);"),
    ("A broadcast of the closing certificate was tried as well and dropped: no scenario needed it once this rule was in. |",
     "A broadcast of the closing certificate was tried as well and dropped: no scenario needed it once this rule was in. A validator that leaves the set hears no next-epoch messages; D-172 adds the reply that wakes it. |"),
    ("\n\n## Unresolved choices", "\n" + ROWS.rstrip("\n") + "\n\n## Unresolved choices"),
])

edit("docs/protocol.md", [
    ("""SnapshotRequest  = request_id u64 ‖ above u64
SnapshotResponse = request_id u64 ‖ (0x00 | 0x01 ‖ StateCertificate ‖ snapshot Bytes
                   ‖ blocks Vec<Block> ‖ tip_qc QuorumCertificate)""",
     """SnapshotRequest  = request_id u64 ‖ above u64 ‖ epoch u64 (version 2, D-171)
SnapshotResponse = request_id u64 ‖ (0x00 | 0x01 ‖ StateCertificate ‖ snapshot Bytes
                   ‖ blocks Vec<Block> ‖ tip_qc QuorumCertificate
                   ‖ epochs Vec<EpochLink> (version 2, at most 1,024))
EpochLink        = StateCertificate (at a boundary) ‖ next validators Vec<ValidatorEntry>"""),
    ("""snapshot restores to the certified root; it then replaces its finalized
history with the range. At start-up a node asks connected peers in turn for
a checkpoint more than `snapshot_sync_gap` above its tip and takes the first
that checks.""",
     """snapshot restores to the certified root; it then replaces its finalized
history with the range. At start-up a node asks connected peers in turn for
a checkpoint more than `snapshot_sync_gap` above its tip and takes the first
that checks.

On version 2 chains the request names the epoch the asker holds, and the offer
proves each later epoch's set up to the checkpoint's (D-171): link `e` is the
state certificate at `e`'s boundary, signed by `e`'s set, and the set its
`next_set_hash` names. The asker checks the links in order from its own set,
then the checkpoint and its range under the checkpoint epoch's set (the range
ends at the boundary, with its bridge, when the checkpoint is one), and records
the epochs with the new base in one transaction. A checkpoint at a boundary
leaves it at the start of the next epoch, rooted at the closing block. It
refuses a link that contradicts an epoch it already holds."""),
    ("""A peer is accepted only if its consensus key is in the validator set and the
signature covers the Noise static key it proved in the handshake; that
validator is the sender of every message on the session.""",
     """A peer is accepted if the signature covers the Noise static key it proved in
the handshake for this chain; its ID, derived from its key as validator IDs
are, is the sender of every message on the session. Any node may connect: the
node counts consensus messages only from the set of the epoch they name, and
answers sync and checkpoint requests within per-peer budgets (D-170)."""),
    ("""Delivery is per-session ordered and best effort. The lower validator ID dials.""",
     """Delivery is per-session ordered and best effort. A node dials every peer it
has an address for; when both of a pair dial, both keep the session the lower
ID dialed, and the higher waits up to a second before dialing. Peers are added
as they connect, up to 256 (D-170). Broadcasts reach the current epoch's
validators."""),
    ("""A node whose key is not in the current set runs as a follower: it syncs,
executes, keeps epoch records and serves reads, and never signs. It becomes a
validator at the start of the first epoch whose set contains its key. A
validator leaving the set becomes a follower and keeps serving sync. Followers
are also the base for a read gateway (W1).""",
     """A node whose key is not in the current set runs as a follower: it syncs,
executes, keeps epoch records and serves reads, and never signs. It becomes a
validator at the start of the first epoch whose set contains its key. A
validator leaving the set becomes a follower and keeps serving sync. Followers
are also the base for a read gateway (W1).

A follower has no reducer (D-172). It asks a connected peer for the committed
range above its finalized tip, one request at a time, and checks the answer as
range sync does but without a block tree: every block anchored by the last
block's QC, the last block's justify a QC for its parent in the view before
(C1), nothing above the epoch's boundary made final. It stores and executes the
blocks, begins the next epoch itself at a boundary, and asks again at once, or
after 4Δ when nothing new came. A node that hears a message of an earlier epoch
from a member of that epoch answers, within its budget, with a `NewView` of its
own epoch (`EpochStart`), so a validator that left the set and missed the
closing commit range-syncs to the boundary (D-169)."""),
])

edit("docs/planning.md", [
    ("""- [ ] Range sync and certified checkpoint sync across one or more epoch changes. Range sync
      to a boundary and on into the next epoch works for a validator of both epochs (the
      `epoch-crashes` scenario); part 2 adds the epoch-proof chain, checkpoint sync, and
      followers (D-153) for nodes outside the set.""",
     """- [x] Range sync and certified checkpoint sync across one or more epoch changes: range
      sync for validators (part 1), followers pulling committed ranges across boundaries
      (D-172), and checkpoint offers proving every later epoch's set (D-171); transport
      membership for nodes outside the set (D-170)."""),
    ("""and four golden vectors (`EpochStart`, epoch 1's first header and ID, a `NewView`). A
validator removed by a set change refuses to start after the handoff until followers
exist (part 2).""",
     """and four golden vectors (`EpochStart`, epoch 1's first header and ID, a `NewView`).

Part 2 done (2026-11-22): D-170 to D-172. `network/tests/transport.rs` (a node without an
address is reached by its dial, a follower's key admitted and outside the audience, both
dialing keep one session, a bounded peer table), `consensus/tests/committed.rs`
(a follower's range check, the suffix as bridge), `node/tests/followers.rs` (a follower
keeps pace and signs nothing; a set change swaps a validator and a follower at height
1,000; a node proves a checkpoint at 1,500 from genesis), the checkpoint unit tests
(links checked one by one; a checkpoint at a boundary installs into the next epoch),
`storage/tests/epochs.rs` (proofs kept, a conflicting one refused), and three golden
vectors (a boundary certificate, an epoch link, a version 2 snapshot request). Until set
changes can be submitted, `NodeSpec::set_changes` stands in (E6.5)."""),
    ("""handoff in consensus and storage, done (2026-11-14): D-165 to D-169. Next E6.4 part 2
    (sync across epochs, followers), then E6.5 and the M6 exit gate; E6.5's devnet join needs
    a way to submit set changes.""",
     """handoff in consensus and storage, done (2026-11-14): D-165 to D-169. ~~E6.4 part 2,
    sync across epochs and followers.~~ Done (2026-11-22): D-170 to D-172. Next E6.5 and the
    M6 exit gate; E6.5's devnet join needs a way to submit set changes."""),
])

edit("docs/verification.md", [
    ("(34 protocol version 2 entries: 24 since E6.2, 30 with E6.3, 34 with E6.4)",
     "(37 protocol version 2 entries: 24 since E6.2, 30 with E6.3, 34 with E6.4 part 1, 37 with part 2)"),
    ("and since E6.4 the epoch start certificate, epoch 1's first header and a `NewView` carrying it)",
     "and since E6.4 the epoch start certificate, epoch 1's first header and a `NewView` carrying it, a boundary certificate, an epoch link and a version 2 snapshot request)"),
    ("| An identity verifies only for its Noise key, chain, and validator set | `network/identity::identities_verify_only_for_their_key_chain_and_set` |",
     "| An identity verifies only for its Noise key and chain; any usable key proves its own ID (D-170) | `network/identity::identities_verify_only_for_their_key_and_chain` |"),
    ("| Impostor keys, another chain, and a dialer that should accept are refused (exact count) | `impostors_other_chains_and_wrong_dialers_are_refused` |\n| Only the lower ID dials | `only_the_lower_id_dials` |",
     "| Impostor keys and another chain are refused (exact count); a key outside the set is admitted (D-170) | `impostors_other_chains_and_wrong_dialers_are_refused` |\n| A node without an address for a peer is reached by its dial; a follower is admitted but not in the broadcast audience (D-170) | `a_peer_without_an_address_is_reached_by_its_dial` |\n| When both dial, one session survives: the lower ID's | `both_dialing_keep_the_lower_ids_session`, `simultaneous_dials_settle_on_one_session`, `network::transport::tests::the_lower_ids_dial_wins_and_newer_dials_replace` |\n| The peer table is bounded; an idle dial-in makes room | `the_peer_table_is_bounded` |"),
    ("`network::identity::identities_verify_only_for_their_key_chain_and_set`), data directories refused",
     "`network::identity::identities_verify_only_for_their_key_and_chain`), data directories refused"),
    ("`network::identity::identities_verify_only_for_their_key_chain_and_set`, the ZIP-215",
     "`network::identity::identities_verify_only_for_their_key_and_chain`, the ZIP-215"),
    ("| A data directory runs one node; a key outside the set is refused | `a_data_directory_runs_one_node` |",
     "| A data directory runs one node; a key outside the set runs as a follower (D-153) | `a_data_directory_runs_one_node` |"),
])
