#!/usr/bin/env python3
"""E6.4 part 1 doc edits (2026-11-14): decisions D-165 to D-169, protocol.md
boundary wording (EpochStart pinned to the root, bridged commit proofs) and
encodings, planning.md E6.4 part 1, verification.md cross-epoch coverage.
Run from the repo root."""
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


ROWS = """| D-165 | One reducer per epoch (E6.4; refines D-151 B3): `CertVerifier`, `BlockValidator` and `Engine` own their epoch's set (`ValidatorSet` shares its validators behind an `Arc`), verifier and hasher; when the closing block is final and executed, the reducer emits `EpochClosed`, the runtime records the handoff in the block store (an `EPOCHS` table: the closed epoch's record with its closing block, the next one's record with the set execution chose) and builds the next epoch's engine and reducer state rooted at the closing block at view 0, with fresh pacemaker, reputation window, vote buffers and timers; messages name their epoch: earlier epochs' are dropped, the next epoch's are buffered (at most 1,024) until the handoff; a validator outside the next set stops consensus (retires) | Each epoch's rules see exactly one set, so a certificate cannot be checked against the wrong one, and the handoff is a runtime step between two pure reducers rather than a mode inside one. |
| D-166 | The epoch start certificate (E6.4; refines D-151 B2): `ParentCertificate::EpochStart(e)` = `0x02 ‖ e u64`, never for epoch 0, justifies only a child of epoch e's root (the closing block of epoch e − 1) and only under epoch e's set, ranks as view 0, and carries no signatures: every validator of epoch e has finalized and executed the root, with its commit proof in its store, before it acts in e (as the genesis certificate is pinned to the genesis block) | One certificate kind per epoch start, the same size for every set; the closing proof is already on each node's disk (D-168), and a node that lacks it cannot be in epoch e. |
| D-167 | Safety state per epoch (E6.4; refines D-35): `SafetyRecord` format 1 is `0x01 ‖ epoch u64 ‖` the format 0 fields; format 0 records read as epoch 0; recovery for epoch e starts at e's root with nothing voted, takes only epoch e's records, checks journal sequences across all records, and refuses a record of a later epoch (`FutureEpoch`) or a halt recorded in an earlier epoch with no record since (`HaltedInEarlierEpoch`) | Views restart at each epoch, so an earlier epoch's last vote must not block the new one, while a journal ahead of the store, or a halt, still stops the node. |
| D-168 | Finality at the boundary (E6.4; D-151 B1): finality batches stop at the boundary H_e; a commit whose tip X lies above H_e finalizes up to H_e, and its `CommitProof` gains `bridge`, the suffix blocks from H_e's child to X, so `proves(T_e)` links T_e, the bridge, X and X's child; storage appends the bridge (a block sequence) to the proof only when it is non-empty; committed ranges stop at their epoch's boundary and a sync answer ends with the bridge, the child and its QC | Suffix blocks are never final, yet the proof that T_e is final must reach past them; version 0 and 1 proofs and stores keep their bytes. |
| D-169 | Catching up to a closed epoch (E6.4, found by the simulator): a reducer that receives any message of a later epoch range-syncs up to its boundary without waiting for half a sync window, one fetch in flight and a retry, at another peer, on each such message; the runtime passes those messages to it as well as buffering them | Validators that closed stop sending epoch e messages, so one that missed the closing commit could otherwise wait below the boundary for ever; the next epoch's traffic is the signal that the closing block is final somewhere. A broadcast of the closing certificate was tried as well and dropped: no scenario needed it once this rule was in. |
"""

edit("docs/decisions.md", [
    ("D-161 to D-164, the E6.3 set-change execution choices, on 2026-11-13);",
     "D-161 to D-164, the E6.3 set-change execution choices, on 2026-11-13; D-165 to D-169, the E6.4 handoff choices, on 2026-11-14);"),
    ("\n\n## Unresolved choices", "\n" + ROWS.rstrip("\n") + "\n\n## Unresolved choices"),
])

edit("docs/protocol.md", [
    ("ParentCertificate  = 0x00 (genesis) | 0x01 ‖ QuorumCertificate\n",
     "ParentCertificate  = 0x00 (genesis) | 0x01 ‖ QuorumCertificate\n"
     "                     | 0x02 ‖ epoch u64   (EpochStart, epoch > 0; version 2, D-166)\n"),
    ("""- **B2 Closing.** The closing block T_e is epoch e's finalized block at height
  H_e. Its closing proof is a C1 commit of an epoch-e block X at height ≥ H_e
  that descends from T_e: QC(X), the QC of X's child in the next view, and the
  headers from T_e to X. The first block of epoch e + 1 has parent T_e, height
  H_e + 1, and as justify the closing proof (a new `ParentCertificate` kind,
  `EpochStart`), which ranks as view 0 for the vote rule, as genesis does.""",
     """- **B2 Closing.** The closing block T_e is epoch e's finalized block at height
  H_e. Its closing proof is a C1 commit of an epoch-e block X at height ≥ H_e
  that descends from T_e: QC(X), the QC of X's child in the next view, and the
  headers from T_e to X (the commit proof's `bridge`, D-168). Every node stores
  it with T_e. The first block of epoch e + 1 has parent T_e, height H_e + 1,
  and as justify `EpochStart(e + 1)`, a certificate without signatures pinned
  to T_e (D-166), which ranks as view 0 for the vote rule, as genesis does."""),
    ("""A validator of epoch e stops proposing, voting and sending timeouts in epoch e
once it holds a closing proof; it keeps answering sync for epoch e. A validator
of epoch e + 1 acts in it once it has executed T_e, which tells it S_{e+1} (the
runtime hands the reducer an `EpochStart(e + 1, set)` input).""",
     """A validator of epoch e stops proposing, voting and sending timeouts in epoch e
once it holds a closing proof; it keeps answering sync for epoch e. A validator of epoch e + 1 acts in it
once it has executed T_e, which tells it S_{e+1}: the runtime records the handoff
in its store and starts a new reducer for epoch e + 1 rooted at T_e (D-165).
Messages name their epoch; a node drops earlier epochs' messages, buffers the
next epoch's until its handoff, and range-syncs up to its boundary when it sees
them (D-169). The safety journal's records carry their epoch, and each epoch
recovers only its own (D-167):

```text
SafetyRecord = 0x01 ‖ epoch u64 ‖ last_voted_view u64 ‖ last_proposed_view u64
               ‖ locked_qc ParentCertificate ‖ halt Option<HaltEvidence> ‖ authorization
               (format 0, before epochs: 0x00 ‖ the same without the epoch, read as epoch 0)
```"""),
])

edit("docs/planning.md", [
    ("""- [ ] Each epoch's certificates, votes, timeouts, proposals and state votes verify only under
      that epoch's set (the first required case above).
- [ ] The reducer ends an epoch at the boundary commit and starts the next at view 0; the
      pacemaker, reputation and vote buffers reset; the safety journal records the epoch.
- [ ] Range sync and certified checkpoint sync across one or more epoch changes.
- [ ] Crash points through the handoff: a node killed at each one restarts in the right epoch.""",
     """- [x] Each epoch's certificates, votes, timeouts, proposals and state votes verify only under
      that epoch's set (the first required case above; D-165, D-166).
- [x] The reducer ends an epoch at the boundary commit and starts the next at view 0; the
      pacemaker, reputation and vote buffers reset; the safety journal records the epoch
      (D-165 to D-169).
- [ ] Range sync and certified checkpoint sync across one or more epoch changes. Range sync
      to a boundary and on into the next epoch works for a validator of both epochs (the
      `epoch-crashes` scenario); part 2 adds the epoch-proof chain, checkpoint sync, and
      followers (D-153) for nodes outside the set.
- [x] Crash points through the handoff: a node killed at each one restarts in the right epoch.

Part 1 done (2026-11-14): `testkit/tests/handoff.rs` (the `EpochStart` codec and pinning,
certificates that do not cross epochs, empty suffix blocks, bridged commit proofs),
`safety/tests/epochs.rs`, `storage/tests/epochs.rs` (begin an epoch only on its boundary,
reopen, and a kill at each crash point of the handoff), `sim/tests/epochs.rs`,
`node/tests/epochs.rs` (four processes cross height 1,000 and one restarts in epoch 1),
the `epoch-handoff`, `epoch-set-change` and `epoch-crashes` scenarios in the M3 report,
and four golden vectors (`EpochStart`, epoch 1's first header and ID, a `NewView`). A
validator removed by a set change refuses to start after the handoff until followers
exist (part 2)."""),
    ("""    ~~E6.3 set changes in execution.~~ Done (2026-11-13): D-161 to D-164. Next E6.4, then
    E6.5 and the M6 exit gate; E6.5's devnet join needs a way to submit set changes.""",
     """    ~~E6.3 set changes in execution.~~ Done (2026-11-13): D-161 to D-164. E6.4 part 1, the
    handoff in consensus and storage, done (2026-11-14): D-165 to D-169. Next E6.4 part 2
    (sync across epochs, followers), then E6.5 and the M6 exit gate; E6.5's devnet join needs
    a way to submit set changes."""),
])

edit("docs/verification.md", [
    ("`testkit/vectors::rust_matches_independent_python_v2_vectors` (24 protocol version 2 entries since E6.2)",
     "`testkit/vectors::rust_matches_independent_python_v2_vectors` (34 protocol version 2 entries: 24 since E6.2, 30 with E6.3, 34 with E6.4)"),
    ("(a version 2 proposal, boundary and ordinary state votes, the version 2 genesis, a set change, epoch records)",
     "(a version 2 proposal, boundary and ordinary state votes, the version 2 genesis, a set change, epoch records, and since E6.4 the epoch start certificate, epoch 1's first header and a `NewView` carrying it)"),
    ("(signatures over another epoch's statements are refused); a second epoch's own set is an M6 case.",
     "(signatures over another epoch's statements are refused); since E6.4 a second epoch's own set: `testkit/handoff::certificates_and_votes_do_not_cross_epochs` (QCs, TCs, votes and timeouts of epoch 0 refused by epoch 1 under the same validators and the reverse, labelled or relabelled), `safety/epochs::each_epoch_starts_fresh_at_its_root_after_the_last_sequence` (a journal record of one epoch refused in another)."),
    ("timeout statement are refused (`testkit/certs::signatures_over_another_epoch_do_not_certify_this_one`); a second epoch's own set is an M6 case.",
     "timeout statement are refused (`testkit/certs::signatures_over_another_epoch_do_not_certify_this_one`); since E6.4 a second epoch's own set, `testkit/handoff::certificates_and_votes_do_not_cross_epochs` (TCs and timeouts of one epoch refused in the other)."),
    ("consensus runs the new set from E6.4.",
     "since E6.4 consensus runs it from the next epoch, starting at `EpochStart` pinned to the closing block (`testkit/handoff::epoch_start_verifies_only_at_its_own_epochs_root`, `sim/tests/epochs.rs`, the `epoch-set-change` scenario)."),
    ("| Epoch | Epoch 0 only: `types::cert::rejects_malformed_certificates` and `types::block::rejects_each_validity_rule` (wrong epoch). Transitions are later |",
     "| Epoch | `types::cert::rejects_malformed_certificates` and `types::block::rejects_each_validity_rule` (wrong epoch); transitions since E6.4: `testkit/handoff` (the start certificate, suffix blocks, bridged proofs), `safety/epochs`, `storage/epochs`, `sim/epochs`, `node/epochs` |"),
])
