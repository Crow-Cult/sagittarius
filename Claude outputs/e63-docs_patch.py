#!/usr/bin/env python3
"""E6.3 doc edits (2026-11-13): decisions D-161 to D-164, protocol.md version 2
section, planning.md E6.3 done, verification.md set provenance. Run from the
repo root."""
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


ROWS = """| D-161 | The system section (E6.3; refines D-149, D-152): on version 2 chains executed state holds the current epoch's validator set and the set pending for the next epoch, as two state elements (`0x10 ‖ epoch ‖ validators`, `0x11 ‖ next_epoch ‖ validators`) whose multiset hash is added lane-wise to the application's in the state root; execution takes the epoch from the height (`(h − 1) / L`), and executing an epoch's first block moves the pending set, or with none the same validators, into the current one; the boundary claim's `next_set_hash` comes from this state | A snapshot alone tells a syncing node which set signs next, the state root commits to it, and finalized heights map to epochs exactly under B1 and B2. Versions 0 and 1 keep their roots. |
| D-162 | Set-change receipts (E6.3): in both applications receipt tag `0x05 ‖ outcome`, with outcomes `0` pending, `1` wrong epoch, `2` already pending, `3` invalid set, `4` no quorum (signers outside the current set or below `W − ⌊(W − 1)/3⌋` power), `5` bad signature, checked in that order with the signature batch last; an entry that does not decode is `Malformed` | Cheap checks first, so junk costs no signature checks; a forged signature is told apart from too few signers. |
| D-163 | Key rule in execution (E6.3): `Verifier::check_key` applies the D-142 registration rule (usable and canonical) to every key of a set change, and validator IDs are derived with the executor's hasher as genesis derives them | Executors stay generic over their hasher and verifier, and genesis and set changes refuse the same keys. |
| D-164 | Snapshots with the system section (E6.3; refines D-100): on version 2 chains the toy executor's snapshot is format 3 and the exchange's format 4, each its earlier contents followed by `epoch u64 ‖ current validators ‖ pending Option<validators>`; versions 0 and 1 keep formats 1 and 2; a restore refuses another format or a system epoch that is not the snapshot height's | One blob per checkpoint, so the checkpoint record and checkpoint sync are unchanged, and the format names the chain version it belongs to. |
"""

edit("docs/decisions.md", [
    ("and D-154 to D-160, the E6.2 version 2 choices, on 2026-11-13);",
     "D-154 to D-160, the E6.2 version 2 choices, and D-161 to D-164, the E6.3 set-change execution choices, on 2026-11-13);"),
    ("\n\n## Unresolved choices", "\n" + ROWS.rstrip("\n") + "\n\n## Unresolved choices"),
])

edit("docs/protocol.md", [
    ("""the block builder adds the kind. Until E6.3 every entry that is not a transaction gets
the `Malformed` receipt (D-157). Fills in `/trades` and `/account/{id}/trades` and
committed transactions in `/tx/{id}` carry their block's `time` (`null` before
version 2).""",
     """the block builder adds the kind (D-157). Fills in `/trades` and `/account/{id}/trades`
and committed transactions in `/tx/{id}` carry their block's `time` (`null` before
version 2).

Set changes execute in both applications (D-161 to D-164). Executed state holds a system
section, two elements in the root's multiset hash beside the application's:

```text
0x10 ‖ epoch u64 ‖ validators Vec<ValidatorEntry>        the current epoch's set
0x11 ‖ next_epoch u64 ‖ validators Vec<ValidatorEntry>   the pending set, if any
Receipt (both applications) = … | 0x05 ‖ outcome u8
outcome = 0 pending | 1 wrong epoch | 2 already pending | 3 invalid set
        | 4 no quorum | 5 bad signature
Snapshot = 0x03 ‖ toy contents ‖ System | 0x04 ‖ exchange contents ‖ System
System   = epoch u64 ‖ current Vec<ValidatorEntry> ‖ pending Option<Vec<ValidatorEntry>>
```

The block at height h belongs to epoch `(h − 1) / L`. Executing the first block of an
epoch moves the pending set, or with none the same validators, into the current one.
A set-change entry is checked in the order of its outcomes: it must name the next
epoch, nothing may be pending, the set must be valid as genesis requires (keys under
D-142 included), its signers must be members of the current set holding quorum power,
and every signature must verify over `SetChangeStatement` for the current epoch; then
it becomes pending. A body that does not decode is `Malformed`, and any other kind of
entry too. The boundary claim's `next_set_hash` is the hash of the pending set, or of
the same validators, for the next epoch."""),
])

edit("docs/planning.md", [
    ("""- [ ] The set-change transaction executes in a system section of state covered by the state
      root, for both applications, and queues the new set for the next boundary.
- [ ] Refusals: not authorized, invalid set, or a change already pending (the second
      required case above).""",
     """- [x] The set-change transaction executes in a system section of state covered by the state
      root, for both applications, and queues the new set for the next boundary (D-161;
      snapshots D-164).
- [x] Refusals: not authorized, invalid set, or a change already pending (the second
      required case above), each with its own receipt (D-162), keys under D-142 (D-163).

Done (2026-11-13): `testkit/tests/epochs.rs` (both applications, weighted quorum, every
refusal, the boundary claim and the takeover at the next epoch, snapshots), and the
independent Python generator agrees on the receipts, the system elements, the state root
and the snapshot after a set change. Submitting set changes to a node (an endpoint, gossip,
the block builder, and a tool to collect signatures) is not in any epic yet; see Next up 31."""),
    ("""31. ~~E6.2 header version 2 with block timestamps.~~ Done (2026-11-13): D-154 to D-160.
    Next E6.3 and E6.4, then E6.5 and the M6 exit gate.""",
     """31. ~~E6.2 header version 2 with block timestamps.~~ Done (2026-11-13): D-154 to D-160.
    ~~E6.3 set changes in execution.~~ Done (2026-11-13): D-161 to D-164. Next E6.4, then
    E6.5 and the M6 exit gate; E6.5's devnet join needs a way to submit set changes."""),
])

edit("docs/verification.md", [
    ("""A set comes only from the genesis file: the only decoder of validator entries is the genesis configuration (`crates/config/src/genesis.rs`), and the only `ValidatorSet::try_new` outside tests builds epoch 0 from it.""",
     """A set comes only from the genesis file or, since E6.3, from a set change signed by a quorum of the current set (D-149, D-162): validator entries are decoded by the genesis configuration (`crates/config/src/genesis.rs`), `SetChange` and the snapshot's system section, and `ValidatorSet::try_new` outside tests builds epoch 0 from genesis or checks a set change (`crates/execution/src/system.rs`)."""),
    ("""Live membership change rejected: no longer applies until M6; covered by construction today (no message, transaction, action or executor path can change the set). Recorded as a required M6 case (planning, Next up 28).""",
     """Live membership change rejected: covered in execution since E6.3: a set changes only through a version 2 set-change entry signed by a quorum of the outgoing set, refused otherwise with its own receipt (`testkit/epochs::a_quorum_signed_change_is_pending_and_a_second_is_refused`, `testkit/epochs::each_refusal_is_its_own_receipt_and_changes_nothing`, `testkit/epochs::quorum_is_power_not_count`, `testkit/epochs::version_1_chains_have_no_system_section`); consensus runs the new set from E6.4."""),
])
