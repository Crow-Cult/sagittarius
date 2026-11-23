#!/usr/bin/env python3
"""E6.5 and the M6 exit gate: docs patch. Usage: docs_patch.py REPO_ROOT"""
import sys
from pathlib import Path

ROOT = Path(sys.argv[1])
TLC = {
    "date": "2026-11-22",
    "equal": "2 h 11 min",
    "weighted": "36 min 37 s",
    "heavy": "20 min 35 s",
    "epochs": "11 min 17 s",
}


def patch(rel, pairs):
    path = ROOT / rel
    text = path.read_text()
    for old, new in pairs:
        count = text.count(old)
        if count != 1:
            raise SystemExit(f"{rel}: expected one match, found {count}: {old[:80]!r}")
        text = text.replace(old, new)
    path.write_text(text)
    print(f"patched {rel} ({len(pairs)} edits)")


# ---------------------------------------------------------------- decisions
D173 = (
    "| D-173 | Submitting set changes (E6.5; D-149, D-162): `sagittarius-node set-change "
    "propose` writes a change file from a node's `GET /validators` (the executed epoch, its "
    "set in set order, the pending set) and the proposed set; each validator of the current "
    "set checks the file against its genesis and signs the statement offline with its own key "
    "(`sign`); `submit` assembles the signatures in set order and posts the entry to "
    "`POST /set-change` on one or more nodes. A node checks an entry with execution's rules "
    "against its executed state and answers `accepted`, `known`, or 400 with the refusal's "
    "name; it gossips an accepted entry once to the connected validators as "
    "`ConsensusMsg::SetChange` (tag `0x0B`, version 2 only), which receivers check the same "
    "way and never forward. A node holds at most 8 entries, puts the one for the next epoch "
    "first in its proposals while no set is pending, and drops the rest after each executed "
    "batch. The test-only `NodeSpec::set_changes` is gone; `/status` reports `epoch`, "
    "`follower` and `proposals_sent`, and metrics count entries held and refused | No key or "
    "governance path beyond D-149's quorum signatures: the tool only carries the statement "
    "between operators, and a node refuses whatever execution would refuse, so a refused "
    "entry never takes block space. Gossip is a shortcut: any node holding the entry proposes "
    "it when it leads, so one accepting node is enough. |"
)
D174 = (
    "| D-174 | Version 2 by default (E6.5; ends D-158's opt-in): the genesis builder and "
    "`sagittarius-node genesis` choose protocol version 2 for both applications, with "
    "`epoch_length` 10,000, unless asked otherwise; `scripts/devnet.py` and `scripts/bench.py` "
    "run version 2 with 1,000-block epochs; test fixtures (`TestNetwork::new`, the simulator's "
    "`Setup`) keep their pinned versions 0 and 1, and `TestNetwork::v2` and the `version` "
    "fixture key select 2 | New chains get epochs and block times without a flag, while the "
    "version 0 and 1 vectors, fixture traces and M3 scenarios keep proving the older versions. "
    "Short epochs make the devnet and the baseline cross a boundary every few seconds; the "
    "baseline still meets every target. |"
)
D175 = (
    "| D-175 | Membership in the simulator (E6.5; mirrors D-170, D-172): a fixture may add "
    "keys outside the genesis set (`followers = n`), each run by a node that follows by "
    "committed ranges with the node's checks (`verify_committed`) until a set holds its key; "
    "members are numbered genesis keys first, then the extra ones, and `set_change.E` gives "
    "every member's power (0 leaves it out); nodes broadcast to the current set only and answer "
    "a member of an earlier epoch with a `NewView` of their own; the forged-attribution oracle "
    "reads signers from the set of the QC's epoch | Joining, leaving and replacing a key run on "
    "the rules the binary runs, under the simulator's faults, partitions and Byzantine "
    "programs. |"
)
D176 = (
    "| D-176 | Re-gossip and idempotent submission (E6.5 follow-up; refines D-173): a node "
    "re-sends the set-change entries its own operator submitted to the current set every 2 s "
    "while it holds them and no set is pending, and a receiver answers a held entry as known "
    "before any signature check; `POST /set-change` answers 200 `pending` when the executed "
    "pending set and next epoch are the entry's, and 400 `already-pending` only for a "
    "different change | The single send reached only peers whose sessions were up or queued; "
    "only the submitting node re-sends, so traffic stays one entry per 2 s per operator "
    "submission, and a retry after inclusion is not reported as an error. |"
)
D177 = (
    "| D-177 | State certificates in committed ranges (E6.5 follow-up; refines D-127, D-172): "
    "from version 2 a `SyncResponse` may end with the state certificates its server stores at "
    "certified heights from 50 below its first block to its last, in height order, within the "
    "response cap (absent exactly when there are none, so one encoding); a follower verifies "
    "each under its epoch's set, keeps it only for a block it finalized, compares it with its "
    "own root (a difference stops it, as for validators) and stores it, so followers answer "
    "`/certificate/{h}`, hold boundary proofs and serve checkpoint sync | Pull-based and "
    "consistent with the blocks a follower executes; the lookback covers certificates that "
    "formed after the follower took their heights. |"
)
D178 = (
    "| D-178 | Sending the closing QC (E6.5 follow-up; refines D-151 B2, D-169): a validator "
    "that commits its epoch's closing block first broadcasts the QC that committed it, once, "
    "in a `NewView` to that epoch's validators, then stops acting in the epoch | The QC's "
    "collector was the only node that knew of the close; the others waited for a view timeout "
    "or a range sync, about 1 to 1.7 s per boundary under load in the baseline. With the "
    "broadcast, boundary gaps are at most about 0.2 s; D-169 still covers those that miss it. |"
)
patch("docs/decisions.md", [
    (
        "D-170 to D-172, the E6.4 membership, checkpoint and follower choices, on 2026-11-22)",
        "D-170 to D-172, the E6.4 membership, checkpoint and follower choices, and D-173 to "
        "D-175, the E6.5 submission, default and simulator choices, on 2026-11-22; D-176 to "
        "D-178, the E6.5 follow-up fixes, on 2026-11-23)",
    ),
    (
        "; until set changes can be submitted (E6.5), a node's `set_changes` setting puts given "
        "set-change entries first in its proposals |",
        "; set changes are submitted as D-173 describes (E6.5) |",
    ),
    (
        "range-syncs to the boundary (extends D-169); set changes are submitted as D-173 "
        "describes (E6.5) | Followers lag by two blocks and a poll, add nothing to validators' "
        "fan-out, and reuse range sync's format and checks; a leaving validator otherwise hears "
        "nothing of the next epoch. |\n",
        "range-syncs to the boundary (extends D-169); set changes are submitted as D-173 "
        "describes (E6.5) | Followers lag by two blocks and a poll, add nothing to validators' "
        "fan-out, and reuse range sync's format and checks; a leaving validator otherwise hears "
        "nothing of the next epoch. |\n" + "\n".join([D173, D174, D175, D176, D177, D178]) + "\n",
    ),
])

# ---------------------------------------------------------------- protocol
patch("docs/protocol.md", [
    (
        "                     | 0x02 ‖ epoch u64   (EpochStart, epoch > 0; version 2, D-166)\n",
        "                     | 0x02 ‖ epoch u64   (EpochStart, epoch > 0; version 2, D-166;\n"
        "                                          versions 0 and 1 refuse the tag)\n",
    ),
    (
        "SyncResponse = request_id u64 ‖ blocks Vec<Block> ‖ tip_qc Option<QuorumCertificate>\n",
        "SyncResponse = request_id u64 ‖ blocks Vec<Block> ‖ tip_qc Option<QuorumCertificate>\n"
        "               [‖ certificates Vec<StateCertificate>]   (version 2, D-177: present\n"
        "               only when not empty, at most max_sync_blocks)\n",
    ),
    (
        "A validator of epoch e stops proposing, voting and sending timeouts in epoch e\n"
        "once it holds a closing proof;",
        "A validator of epoch e stops proposing, voting and sending timeouts in epoch e\n"
        "once it holds a closing proof, after broadcasting once, in a `NewView`, the QC\n"
        "that committed the closing block (D-178);",
    ),
    (
        "own epoch (`EpochStart`), so a validator that left the set and missed the\n"
        "closing commit range-syncs to the boundary (D-169).\n",
        "own epoch (`EpochStart`), so a validator that left the set and missed the\n"
        "closing commit range-syncs to the boundary (D-169). The committed ranges a follower\n"
        "pulls carry the state certificates of their heights (D-177): it verifies each under\n"
        "its epoch's set, compares it with its own root and stores it, so it serves\n"
        "certificates and checkpoints like a validator.\n",
    ),
    (
        "  and so of `CERTIFY_EVERY` (10). Default 10,000; tests use 1,000 (D-150).",
        "  and so of `CERTIFY_EVERY` (10). Default 10,000; tests, the devnet and the baseline\n"
        "  use 1,000 (D-150, D-174). New chains are version 2 unless asked otherwise (D-174).",
    ),
    (
        "- Anyone may submit one; it needs no sender, nonce or fee. There is no\n"
        "  governance or administrator key.\n",
        "- Anyone may submit one; it needs no sender, nonce or fee. There is no\n"
        "  governance or administrator key.\n"
        "- Submission (D-173): `sagittarius-node set-change propose | sign | submit` carries\n"
        "  the statement between the current validators, who each sign offline, and posts the\n"
        "  assembled entry to `POST /set-change`. A node checks it with the execution rules\n"
        "  below against its executed state, gossips an accepted entry once as\n"
        "  `ConsensusMsg::SetChange` (receivers check it the same way and never forward it),\n"
        "  holds at most 8, and puts the one for the next epoch first in its proposals while\n"
        "  no set is pending. The node an operator submitted to re-sends that entry every 2 s\n"
        "  until a set is pending; a re-submission after inclusion answers `pending` (D-176).\n",
    ),
    (
        "             | 0x08 StateVote | 0x09 SnapshotRequest | 0x0A SnapshotResponse\n"
        "               (D-127, D-130: outside consensus; the reducer ignores them)\n",
        "             | 0x08 StateVote | 0x09 SnapshotRequest | 0x0A SnapshotResponse\n"
        "               (D-127, D-130: outside consensus; the reducer ignores them)\n"
        "             | 0x0B SetChange (version 2, D-173: a gossiped set-change entry without\n"
        "               its kind byte; outside consensus)\n",
    ),
    (
        "- Cross-epoch replay: B3; tested in E6.4.\n"
        "- A live set change accepted only as the specified set-change entry, with a\n"
        "  quorum of the outgoing set: D-149; tested in E6.3.\n",
        "- Cross-epoch replay: B3; tested in E6.4, and under a different set at the M6\n"
        "  exit gate.\n"
        "- A live set change accepted only as the specified set-change entry, with a\n"
        "  quorum of the outgoing set: D-149; tested in E6.3; nodes apply the same checks to\n"
        "  submitted and gossiped entries (D-173, E6.5).\n",
    ),
    (
        "gave the recorded counts for all three passing configurations (`equal` in 1 h 50 min,\n"
        "`weighted` in 30 min 58 s, `heavy` in 15 min 37 s) and every expected violation.\n",
        "gave the recorded counts for all three passing configurations (`equal` in 1 h 50 min,\n"
        "`weighted` in 30 min 58 s, `heavy` in 15 min 37 s) and every expected violation.\n"
        f"At the M6 exit gate ({TLC['date']}, the same container, run alone apart from test\n"
        "builds in `heavy`'s first minutes) all twelve\n"
        "configurations gave their expected outcome with the recorded distinct-state counts:\n"
        f"`equal` in {TLC['equal']}, `weighted` in {TLC['weighted']}, `heavy` in "
        f"{TLC['heavy']}, `epochs` in {TLC['epochs']}, and all eight negative controls and\n"
        "witnesses.\n",
    ),
])

# ---------------------------------------------------------------- implementation plan
patch("docs/implementation-plan.md", [
    (
        "the evidence is the [M5 exit gate](verification.md#m5-exit-gate). Epics, tasks, and "
        "subtasks are tracked in [planning](planning.md).",
        "the evidence is the [M5 exit gate](verification.md#m5-exit-gate). M6 is complete: "
        "version 2 headers with block timestamps (E6.2), set changes in execution (E6.3), one "
        "reducer per epoch with sync, followers and checkpoint proofs across epochs (E6.4), and "
        "set-change submission, simulator membership scenarios and a devnet where a validator "
        "joins and one leaves (E6.5), checked against `spec/tla/Epochs.tla`; version 2 is the "
        "default for new chains, and the evidence is the [M6 exit "
        "gate](verification.md#m6-exit-gate). Epics, tasks, and subtasks are tracked in "
        "[planning](planning.md).",
    ),
    (
        "signatures from one epoch refused in another, set changes accepted only as the\n"
        "specified transaction, and timestamps within their bounds.\n",
        "signatures from one epoch refused in another, set changes accepted only as the\n"
        "specified transaction, and timestamps within their bounds.\n"
        "\n"
        "Status (2026-11-22): met. The handoff model passes TLC with its negative controls\n"
        "caught; validators join, leave and replace a compromised key in the simulator under\n"
        "crashes, a partition across the boundary and a Byzantine outgoing member, and on the\n"
        "devnet while clients trade; signatures of one epoch are refused under another epoch's\n"
        "different set; sets change only through the quorum-signed entry; and block times stay\n"
        "within their bounds; see the [M6 exit gate](verification.md#m6-exit-gate).\n",
    ),
])

# ---------------------------------------------------------------- planning
patch("docs/planning.md", [
    (
        "Status: updated 2026-11-13. M0 to M5 are complete (M5 closed at its exit gate on "
        "2026-11-10). Next are M6, epoch reconfiguration and block timestamps, and in parallel "
        "W1, a trading web app owned by the frontend side; M7, decision records and team "
        "workflow, follows M6.",
        "Status: updated 2026-11-23. M0 to M6 are complete (M6 closed at its exit gate on "
        "2026-11-22). Next is M7, decision records and team workflow, and in parallel W1, a "
        "trading web app owned by the frontend side.",
    ),
    (
        "| M6 | Epoch reconfiguration and block timestamps (D-135, D-138) | Not started |",
        "| M6 | Epoch reconfiguration and block timestamps (D-135, D-138) | Done |",
    ),
    (
        "Next E6.5 and the\n    M6 exit gate; E6.5's devnet join needs a way to submit set changes.",
        "~~E6.5 and the\n    M6 exit gate.~~ Done (2026-11-22): D-173 to D-175; see the\n"
        "    [M6 exit gate](verification.md#m6-exit-gate).",
    ),
    (
        "- [ ] Cross-epoch replay under each epoch's own set:",
        "- [x] Cross-epoch replay under each epoch's own set:",
    ),
    (
        "`testkit/certs::signatures_over_another_epoch_do_not_certify_this_one`.)\n"
        "- [ ] Live membership change rejected:",
        "`testkit/certs::signatures_over_another_epoch_do_not_certify_this_one`.)\n"
        "      Done (2026-11-22): `testkit/handoff::nothing_signed_in_one_epoch_verifies_under_another_set`.\n"
        "- [x] Live membership change rejected:",
    ),
    (
        "      rejected (today no path can change the set at all).",
        "      rejected. Done (2026-11-22): only a quorum-signed set-change entry changes the set\n"
        "      (D-149, D-162), and nodes check submitted and gossiped entries the same way (D-173).",
    ),
    (
        "the block builder, and a tool to collect signatures) is not in any epic yet; see Next up 31.",
        "the block builder, and a tool to collect signatures) is not in any epic yet; see Next up 31.\n"
        "Done in E6.5 (D-173).",
    ),
    (
        "Until set\nchanges can be submitted, `NodeSpec::set_changes` stands in (E6.5).",
        "`NodeSpec::set_changes`\nstood in for submitting set changes until E6.5 (D-173).",
    ),
    (
        "- [ ] Scenarios: add a validator, remove one, replace a compromised key, and a handoff under\n"
        "      partition, crashes and a Byzantine outgoing member.\n"
        "- [ ] Devnet: a fifth process joins and one leaves while clients trade; the baseline still\n"
        "      meets its targets.\n"
        "- [ ] Make protocol version 2 the default for new chains (D-158), and re-record the\n"
        "      fixtures, vectors and reports that change.\n"
        "- [ ] M6 exit gate: the roadmap's criteria and both required cases, with the full TLC set.\n"
        "\n"
        "Done when: the M6 exit gate passes.\n",
        "- [x] Scenarios: add a validator, remove one, replace a compromised key, and a handoff under\n"
        "      partition, crashes and a Byzantine outgoing member.\n"
        "- [x] Devnet: a fifth process joins and one leaves while clients trade; the baseline still\n"
        "      meets its targets.\n"
        "- [x] Make protocol version 2 the default for new chains (D-158), and re-record the\n"
        "      fixtures, vectors and reports that change.\n"
        "- [x] M6 exit gate: the roadmap's criteria and both required cases, with the full TLC set.\n"
        "\n"
        "Done when: the M6 exit gate passes. Done (2026-11-22): D-173 to D-175. Set changes are\n"
        "submitted with `sagittarius-node set-change propose | sign | submit` and `POST\n"
        "/set-change`, checked by execution's rules and gossiped once (D-173); version 2 is the\n"
        "default for new chains, the devnet and the baseline (D-174); simulator nodes run D-172\n"
        "followers for keys outside the genesis set (D-175). The `epoch-add`, `epoch-remove`,\n"
        "`epoch-replace-key`, `epoch-partition` and `epoch-byzantine-outgoing` scenarios join the\n"
        "M3 report (the three E6.4 epoch scenarios were re-recorded: nodes now broadcast to the\n"
        "current set and answer earlier epochs' members); the devnet adds a fifth process and\n"
        "removes v3 while the client trades; the baseline, rerun at 1,000-block epochs, meets\n"
        "every target; one golden vector (a gossiped set change). Evidence: the\n"
        "[M6 exit gate](verification.md#m6-exit-gate). Follow-up (2026-11-23): D-176 to D-178\n"
        "fix the gate's findings: set-change re-gossip and idempotent re-submission, state\n"
        "certificates for followers in committed ranges (one more golden vector), the closing\n"
        "QC broadcast that removed a 1 to 1.7 s stall per boundary under load (baseline rerun),\n"
        "version 0 and 1 decoders refusing `EpochStart`, and a devnet agreement check that\n"
        "allows checkpoint-synced nodes.\n",
    ),
])

# ---------------------------------------------------------------- verification
patch("docs/verification.md", [
    (
        "(37 protocol version 2 entries: 24 since E6.2, 30 with E6.3, 34 with E6.4 part 1, 37 with part 2)",
        "(39 protocol version 2 entries: 24 since E6.2, 30 with E6.3, 34 with E6.4 part 1, 37 with part 2, 39 with E6.5)",
    ),
    (
        "a boundary certificate, an epoch link and a version 2 snapshot request):",
        "a boundary certificate, an epoch link and a version 2 snapshot request, and since E6.5 "
        "a gossiped set change and a committed range carrying a state certificate):",
    ),
    (
        "`safety/epochs::each_epoch_starts_fresh_at_its_root_after_the_last_sequence` (a journal "
        "record of one epoch refused in another). Wrong block or view:",
        "`safety/epochs::each_epoch_starts_fresh_at_its_root_after_the_last_sequence` (a journal "
        "record of one epoch refused in another); and since the M6 exit gate under a different "
        "set, `testkit/handoff::nothing_signed_in_one_epoch_verifies_under_another_set` (epoch 1 "
        "drops a validator, reweights the rest and adds a key: QCs, TCs, state certificates, "
        "votes, timeouts, state votes and proposals of either epoch refused in the other, "
        "labelled or relabelled, all signed by members of both sets). Wrong block or view:",
    ),
    (
        "the `epoch-set-change` scenario). |",
        "the `epoch-set-change` scenario); since E6.5 the node applies the same checks to entries "
        "submitted through `POST /set-change` and to gossiped ones "
        "(`node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`), "
        "and the `epoch-add`, `epoch-remove`, `epoch-replace-key`, `epoch-partition` and "
        "`epoch-byzantine-outgoing` scenarios change the set under faults. |",
    ),
    (
        "\n## Simulator contract\n",
        "\n" + Path(__file__).with_name("m6_section.md").read_text() + "\n## Simulator contract\n",
    ),
])

# ---------------------------------------------------------------- README
patch("README.md", [
    (
        "; M5 in progress: the [spot order book](docs/orderbook.md) is specified, built, and running",
        "; M5 complete: the [spot order book](docs/orderbook.md) is specified, built, and running",
    ),
    (
        "and read endpoints for books, accounts and trades**. The stack is Rust.",
        "and read endpoints for books, accounts and trades; M6 complete: epochs with live "
        "validator-set changes and block timestamps (protocol version 2, the default for new "
        "chains)**. The stack is Rust.",
    ),
    (
        "python3 scripts/devnet.py                          # four validator processes on the "
        "exchange; kill, restart, and check (--app key-value for the toy)\n",
        "python3 scripts/devnet.py                          # four validator processes on the "
        "exchange; kill, restart, and check (--app key-value for the toy);\n"
        "                                                   # on version 2 (the default) a fifth "
        "process joins and v3 leaves at the boundary\n",
    ),
    (
        "curl -s localhost:26700/status; curl -s localhost:26700/metrics\n",
        "curl -s localhost:26700/status; curl -s localhost:26700/metrics\n"
        "sagittarius-node set-change propose --genesis genesis.hex --api 127.0.0.1:26700 "
        "--validator <key>:1 ... --out change.json   # D-173\n"
        "sagittarius-node set-change sign --genesis genesis.hex --change change.json --key "
        "v0/keys/consensus.key --out v0.sig   # each current validator\n"
        "sagittarius-node set-change submit --genesis genesis.hex --change change.json "
        "--signature v0.sig ... --api 127.0.0.1:26700\n",
    ),
])
print("ok")
