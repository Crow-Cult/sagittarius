## M6 coverage

E6.1 to E6.4 are recorded in the matrix above (Encoding/crypto, QC, TC, Genesis/epochs)
and in [planning](planning.md#m6--epoch-reconfiguration-and-block-timestamps-d-135-d-138).

### Membership changes (E6.5)

Decisions D-173 to D-175. Members in the simulator are numbered genesis keys first,
then the keys outside the genesis set.

| Requirement | Tests |
| --- | --- |
| Add a validator, remove one, replace a compromised key | Catalog scenarios in the [M3 report](m3-acceptance.md): `epoch-add` (a fifth key follows epoch 0 by committed ranges and proposes in epoch 1), `epoch-remove` (the removed validator is cut off across the boundary, misses the closing commit, is woken by an epoch 0 answer and follows epoch 1 without signing), `epoch-replace-key` (the old key replays its messages while its seat moves to a fresh key). `sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report` asserts each epoch's members and that every member of epoch 1 proposed in it. Separate processes: `node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`. |
| Handoff under partition, crashes and a Byzantine outgoing member | `epoch-partition` (validator 3 cut off across the boundary while the joining node is down: epoch 1 has no quorum until the joiner restarts, then 3 catches up into epoch 1), `epoch-byzantine-outgoing` (the removed validator twinned and equivocating until the boundary; 6 equivocations caught), `epoch-crashes` (E6.4: every node crashes around the boundary). Each with the D-50 liveness bound after GST and the fork, regression and forged-attribution oracles at every event. |
| Followers in the simulator (D-175) | `sim/tests/epochs::a_key_outside_the_set_follows_across_the_boundary` (a key outside the set follows across a boundary that leaves it out, signs nothing, is sent none of the set's broadcasts, and reaches the validators' roots). |
| Submission (D-173) | `node::set_change::tests::a_proposal_round_trips_signs_and_assembles_in_set_order` (a tampered file refused, a key outside the set cannot sign, signatures assembled in set order), `node::set_change::tests::the_pool_is_bounded_proposes_for_the_next_epoch_and_prunes`; the swap test above (accepted, then known or already pending; a truncated and a wrong-epoch entry refused with execution's reason; gossiped to the other three; an epoch 0 change gossiped in epoch 1 refused and not held; `GET /validators` and `/status` after the boundary); `network::frame::tests::a_set_change_frame_is_version_2_only`; the golden vector `msg_set_change`. |
| Devnet | `scripts/devnet.py`: on version 2 (the default) a fifth process follows; `set-change propose`, `sign` by all four and `submit` move it in and v3 out while the client trades; every node reports the new set, the fifth proposes, v3 follows, and 10 more transactions commit on all five. Version 1 runs the earlier checks unchanged. |
| Version 2 by default (D-174) | `config::genesis::tests::the_builder_defaults_to_version_2`, `node/tests/cli::an_exchange_genesis_and_order_transactions` (version 2 and 10,000-block epochs unless asked; versions 0 and 1 on request). The [baseline](m4-baseline.md), rerun at 1,000-block epochs, meets every target. |

Negative controls (mutants), each caught by the tests named above: a node that does not
gossip an accepted entry, never prunes its entries, keeps them once a set is pending, holds
any number, admits gossiped entries unchecked, admits entries execution refuses, proposes
while a set is pending, or proposes an entry for another epoch; a signer outside the current
set; simulator nodes that broadcast to followers; no answer to an earlier epoch's member
(caught once `epoch-remove` cut the leaver off across the boundary); and state votes accepted
in another epoch (caught by the cross-set test below). The new tests found that the
forged-attribution oracle read signers from the genesis set (fixed by D-175).

### Follow-up fixes (E6.5, 2026-11-23)

Decisions D-176 to D-178, from the findings reported at the gate.

| Finding | Fix and tests |
| --- | --- |
| Set-change gossip reached only peers connected or queued at that moment | D-176: the submitting node re-sends its own entries every 2 s. `node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary` now submits to node 1 while it runs alone, then starts node 0, restarts it (emptying its pool) and checks it hears of the change again, and that re-sent copies are not admitted twice; `node::set_change::tests::the_pool_is_bounded_proposes_for_the_next_epoch_and_prunes` (own entries). |
| A re-submission after inclusion answered 400 `already-pending` | D-176: 200 `pending` when the pending set is the entry's; another change stays `already-pending` (the swap test). |
| Followers had no state certificates | D-177: committed ranges carry them. `node/tests/followers::a_checkpoint_in_a_later_epoch_is_proven_from_genesis` (a checkpoint-synced follower holds a certificate at every certified height it followed, and a node that reaches only that follower checkpoint-syncs from it and follows it), `node/tests/followers::a_follower_refuses_forged_certificates` (a relay that tampers every certificate: the follower follows but stores none), `consensus/tests/certify::a_received_certificate_is_checked_against_the_own_root_once`; the golden vector `msg_sync_response_certified` (a version 1 decoder refuses it; an explicit empty list is not a second encoding). |
| Each block cost more on version 2 | Traced to the epoch boundary: the closing QC's collector was the only node to know of the close, and the others waited about 1 to 1.7 s under load. D-178: it broadcasts that QC once. `sim/tests/epochs::the_closing_qc_reaches_every_validator_without_a_timeout_or_a_sync` (no timeout and no range sync on a healthy network); boundary gaps in the baseline fell to at most about 0.2 s, and the [baseline](m4-baseline.md) was rerun. The epoch scenarios of the M3 report were re-recorded. |
| Version 0 and 1 decoders accepted the `EpochStart` tag | `ParentCertificate` decodes per version: `testkit/handoff::epoch_start_has_one_encoding_and_never_names_epoch_0` (a `NewView`, a `TimeoutMsg` and a block header with tag 2 refused at versions 0 and 1). |
| The devnet's agreement check failed on nodes restored from a checkpoint | `scripts/devnet.py` asks each node only for heights above the one it synced from. |
| README status said M5 in progress | Updated. |

Mutants for the follow-up, each caught: no re-arm of the re-gossip timer, no known-check
before signature checks, `pending` for any pending set, re-gossip of entries not the
node's own, an own mark lost when an entry is known, no certificates attached, no lookback,
refused certificates not counted, an explicit empty certificate list accepted, no closing
broadcast, and a received certificate counted twice. Two survived and were handled: a
height check redundant with the finalized-block check (removed), and dropping the node's
own-root comparison, which no node-level test reaches (the comparison itself is tested in
`consensus/tests/certify`; a node-level divergence test needs a way to make one node's
execution differ, and is left open). The regression fixtures `split-heals-with-clients`
and `twins-and-forgery` were re-recorded: their traces print each event, and a sync
response now shows its (empty) certificate list.

### M6 exit gate

Reviewed 2026-11-22 against the exit gate of the [implementation plan](implementation-plan.md#m6--epoch-reconfiguration-and-block-timestamps).

| Exit criterion (implementation plan) | Evidence |
| --- | --- |
| The TLA+-checked handoff with its negative controls | `spec/tla/Epochs.tla` (rules B1 to B3) passes as `epochs`; `epochs_nocommit` (B2 broken) and `epochs_notruncate` (B1 broken) report `Safety`; the witnesses `witness_epoch_commit` and `witness_suffix` show epoch 1 commits and suffix blocks are certified ([protocol](protocol.md#safety-model-check)). |
| Live set changes that stay safe and live under crashes, partitions and a Byzantine outgoing member | The E6.5 scenarios above with `epoch-set-change` and `epoch-crashes`; `node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`; `node/tests/epochs.rs`; the devnet's join and leave while trading. |
| Signatures from one epoch refused in another (the first required case) | `testkit/handoff::nothing_signed_in_one_epoch_verifies_under_another_set` (under a different set, every kind of signed data, signers in both sets), `testkit/handoff::certificates_and_votes_do_not_cross_epochs` (the same validators), `testkit/handoff::epoch_start_verifies_only_at_its_own_epochs_root`, `safety/epochs::each_epoch_starts_fresh_at_its_root_after_the_last_sequence`. |
| Set changes accepted only as the specified transaction (the second required case) | `testkit/epochs::a_quorum_signed_change_is_pending_and_a_second_is_refused`, `testkit/epochs::each_refusal_is_its_own_receipt_and_changes_nothing`, `testkit/epochs::quorum_is_power_not_count`, `testkit/epochs::version_1_chains_have_no_system_section`, `testkit/epochs::the_pending_set_takes_over_at_the_boundary`; the node refuses submitted and gossiped entries by the same checks (swap test); golden vectors `set_change`, `set_change_entry`, `msg_set_change`. |
| Timestamps within their bounds | `consensus/tests/timestamps::a_block_too_far_ahead_is_kept_but_not_voted_for`, `consensus/tests/timestamps::a_block_within_the_clock_bound_gets_a_vote`, `consensus/tests/timestamps::block_rules_check_timestamp_presence_and_order`, `consensus/tests/timestamps::the_proposer_uses_its_clock_and_stays_above_the_parent`; the `clock-skew` scenario and the simulator's check that no vote is signed beyond its node's clock bound. |
| Full TLC set at every milestone gate (rule of 2026-11-10) | All twelve configurations as expected on the 2-core container (2026-11-22; run alone apart from test builds in `heavy`'s first minutes): `equal` 2 h 11 min, `weighted` 36 min 37 s, `heavy` 20 min 35 s, `epochs` 11 min 17 s, all pass with the recorded state counts; `nolock`, `broken`, `witness_commit`, `witness_fork`, `epochs_nocommit`, `epochs_notruncate`, `witness_epoch_commit` and `witness_suffix` report their violations. |

The full verification run passes: formatting, clippy (the workspace, and the simulator
without default features), every workspace test, the core-dependency rule, the independent
vectors, the M3 report check, the devnet at versions 1 and 2, and this document's
citations (`scripts/check_verification.py`).
