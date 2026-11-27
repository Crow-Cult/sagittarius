# Verification strategy

This is a test specification. M1 to M4 are implemented and tested, and M5 is
up to its exit gate; each milestone's coverage section below names the tests
([M1](#m1-coverage), [M2](#m2-coverage), [M3](#m3-coverage),
[M4](#m4-coverage), [M5](#m5-coverage)). The [invariant test
matrix](#invariant-test-matrix) was reviewed area by area on 2026-11-10; its
third column holds the verdicts, and `scripts/check_verification.py` keeps every
test this document cites in existence. Use Rust unit tests plus `proptest` for
generated schedules and values; preserve failing seeds and minimized traces.

## Invariant test matrix

| Area | Required cases | Verified (review of 2026-11-10) |
| --- | --- | --- |
| Identity/membership | Key-derived ID mismatch; duplicate IDs/keys; wrong ordering; empty/zero-weight set; inactive member; maximum size; checked sum overflow. | Key-derived ID mismatch: covered, `types::validator::rejects_invalid_entries`, `crypto/tests/validator_set::id_must_match_key_under_blake3_scheme` (real BLAKE3), `config::genesis::rejects_each_class_of_invalid_genesis`. Duplicate IDs: covered, same tests. Duplicate keys: covered; byte-identical keys give the same ID, and since D-142 a non-canonical encoding of a point cannot register (`crypto/tests/zip215::validators_need_canonical_keys_signature_checks_do_not`, `config::genesis::rejects_each_class_of_invalid_genesis`). Wrong ordering, empty set, zero weight, 128 accepted and 129 refused: covered, `types::validator::rejects_invalid_entries`, `config::genesis::rejects_each_class_of_invalid_genesis`. Inactive member: no longer applies (no validator status until M6, D-02, D-135). Checked sum overflow: covered, safe by construction (128 · (2^64 − 1) < 2^71 in a u128) and pinned by `types::validator::the_largest_set_at_the_largest_power_does_not_overflow`, `types::quorum::no_overflow_at_maximum_total`, `crypto::leader::reduce_handles_largest_modulus_without_overflow`. |
| Quorum math | W=1,2,3,4,5,6,7 gives quorum 1,2,3,3,4,5,5 and weak quorum 1,1,2,2,2,3,3; boundary totals; no double counting; unknown signer. | Thresholds for W = 1 to 7: covered, `types::quorum::matches_verification_table`. Boundary totals: covered, `types::quorum::no_overflow_at_maximum_total` (exact at W = u128::MAX and at the largest reachable total 128 · u64::MAX; tightened in this review), `equals_two_thirds_plus_one` (proptest, W up to u128::MAX / 2), `types::cert::exact_quorum_passes_and_one_unit_below_fails`, `qc_verifies_exactly_when_signers_hold_quorum` (proptest). No double counting: covered, `types::validator::power_counts_each_validator_once`, `types::bitmap::from_indices_rejects_duplicates_and_range`, `types::cert::assembled_quorum_certificate_matches_the_signed_one` (duplicate voter refused), `pacemaker/timeouts::join_at_weak_quorum_and_form_tc_at_quorum` (a duplicate timeout sender counts once), and the leader's vote collector directly, added in this review: `consensus::votes::tests::a_voter_counts_once_per_view_even_for_another_block`, `quorum_is_power_per_block_reached_exactly_at_the_threshold`, `views_below_a_reset_are_dropped`. Unknown signer: covered, `types::validator::power_counts_each_validator_once`, `types::cert::votes_and_timeouts_verify_membership_and_signature`, `types::bitmap::rejects_bits_beyond_the_set`. |
| Weighted fault model | Few heavy validators versus many light ones; count quorum without power fails; quorum intersection contains honest power when 3B<W. | Few heavy versus many light: covered, `types::validator::heavy_validator_cannot_be_outvoted_by_count`, `types::cert::weighted_power_decides_not_signer_count` (three light validators cannot certify, the heavy one alone can), `qc_verifies_exactly_when_signers_hold_quorum` (random powers 1 to 100), simulator scenario `unequal-stake` (powers 1, 2, 3, 4 with the power-3 validator silent; [M3 report](m3-acceptance.md)), TLC `heavy` and `weighted`. Count quorum without power fails: covered, same unit tests, and `types::cert::assembled_quorum_certificate_matches_the_signed_one` (light votes below quorum). Quorum intersection holds honest power when 3B < W: covered, `types::quorum::two_quorums_overlap_in_more_than_byzantine_power` and `weak_quorum_exceeds_byzantine_power` (proptests at the largest tolerated B), and TLC `Safety`, `OneCertificatePerView` with Byzantine power at the bound. TLC re-run in this review (2026-11-10, 2-core Linux): `heavy` 10,965,672 distinct states in 15 min 50 s, `weighted` 26,956,095 in 32 min, both pass with the same state counts as on 2026-10-31; the four negative controls fail as expected. TLC is not part of any automated check. |
| Encoding/crypto | Golden bytes/hashes; alternate encodings; trailing bytes; bad signatures; chain/version/domain/statement-kind/epoch replay; scheme mismatch; key registration rules. | Golden bytes and hashes: covered, `testkit/vectors::rust_matches_independent_python_vectors` (67 entries from the independent Python generator), `testkit/vectors::rust_matches_independent_python_v2_vectors` (39 protocol version 2 entries: 24 since E6.2, 30 with E6.3, 34 with E6.4 part 1, 37 with part 2, 39 with E6.5), `orderbook/tests/vectors::orderbook_vectors_match_the_independent_generator` (19), `crypto/tests/zip215::rust_matches_the_independent_python_verdicts` (72 signature cases since the E5.6 audit), `crypto::hash::golden_vectors`, and `types::domain::tests::context_strings_are_distinct`, `crypto::hash::same_bytes_hash_differently_per_domain` (all 17 domains since E6.2, 20 since E8.2). Alternate encodings and trailing bytes: covered, primitives by `types::codec` tests (`integers_are_big_endian_fixed_width`, `bool_accepts_only_zero_and_one`, `option_rejects_unknown_tag`, `sequence_length_is_checked_before_allocation`, `rejects_trailing_bytes`, `rejects_truncated_input`) and unknown tags by `types::cert::codec_round_trips_and_rejects_unknown_tags`; the composite wire types since this review by `testkit/vectors::every_golden_encoding_is_the_only_encoding_of_its_value` (11 messages, transactions, genesis, executor bodies and receipts) and `orderbook/tests/vectors::every_golden_encoding_is_the_only_encoding_of_its_value` (bodies, receipt, exchange genesis, genesis v1), and since E6.2 `testkit/vectors::every_v2_golden_encoding_is_the_only_encoding_of_its_value` (a version 2 proposal, boundary and ordinary state votes, the version 2 genesis, a set change, epoch records, and since E6.4 the epoch start certificate, epoch 1's first header and a `NewView` carrying it, a boundary certificate, an epoch link and a version 2 snapshot request, and since E6.5 a gossiped set change and a committed range carrying a state certificate): every single-byte change decodes to nothing or re-encodes to exactly the changed bytes (over 10,000 decodable changes), and an appended byte is refused. Bad signatures: covered, `testkit/certs::tampered_certificates_are_rejected`, `types::cert::votes_and_timeouts_verify_membership_and_signature`, `types::transaction::signed_transaction_verifies_and_binds_every_field`, `crypto::ed25519::rejects_wrong_key_and_tampered_statement`, `network::identity::identities_verify_only_for_their_key_and_chain`, the ZIP-215 suite in `crypto/tests/zip215`. Replay across chain: covered, `testkit/certs::signatures_do_not_cross_chains`, `types::transaction::signed_transaction_verifies_and_binds_every_field` (other context). Version: covered, the version is part of the genesis configuration, so it changes the chain ID (`config::genesis::every_field_changes_the_chain_id_and_genesis_block`), and it is encoded in every context (`types::context::encodes_as_chain_id_then_version`). Domain: covered, `crypto::ed25519::signature_does_not_transfer_across_domains`. Statement kind: covered, `types::statement::vote_and_proposal_with_same_fields_do_not_share_signatures`, and a vote signature replayed as a timeout in `types::cert::votes_and_timeouts_verify_membership_and_signature`. Epoch: covered for one epoch, since the QC review: a certificate naming another epoch is refused before any signature is checked (`types::cert::rejects_malformed_certificates`), and signatures made over another epoch's statements do not verify in a certificate that claims this epoch (`testkit/certs::signatures_over_another_epoch_do_not_certify_this_one`, for QCs, TCs and state certificates); verifying under a second epoch's own validator set waits for M6 (planning, Next up 28). Scheme mismatch: covered, the scheme is fixed by the protocol version (D-139) and a certificate proof tag other than individual Ed25519 is refused (`types::cert::codec_round_trips_and_rejects_unknown_tags`). Key registration rules: covered, see Identity/membership (weak, malformed, non-canonical keys, ID mismatch). |
| QC | Exact quorum passes; one power unit below fails; bitmap bits beyond the set size; signature count not equal to popcount; unknown proof tag; signature from another epoch or chain ID; wrong block/view. | Exact quorum passes and one power unit below fails: covered, `types::cert::exact_quorum_passes_and_one_unit_below_fails`, `qc_verifies_exactly_when_signers_hold_quorum` (proptest, random powers), `testkit/certs::real_qc_verifies_exactly_at_quorum` (proptest, real Ed25519), `equal_weights_need_three_of_four`, `one_heavy_validator_against_many_light_ones`. Bits beyond the set size: covered, `types::cert::rejects_malformed_certificates`, `testkit/certs::tampered_certificates_are_rejected`, `types::bitmap::rejects_bits_beyond_the_set`. Signature count not equal to popcount: covered for certificates built in memory (`types::cert::rejects_malformed_certificates`, `SignatureCount`); on the wire the count is the popcount, so a short proof is a truncated encoding (`types::cert::codec_round_trips_and_rejects_unknown_tags`, and the one-encoding tests of Encoding/crypto). Unknown proof tag: covered, `types::cert::codec_round_trips_and_rejects_unknown_tags`. Signature from another chain: covered, `types::cert::rejects_malformed_certificates`, `testkit/certs::signatures_do_not_cross_chains`. Another epoch: covered for one epoch, `types::cert::rejects_malformed_certificates` (an epoch label is refused) and, added in this review, `testkit/certs::signatures_over_another_epoch_do_not_certify_this_one` (signatures over another epoch's statements are refused); since E6.4 a second epoch's own set: `testkit/handoff::certificates_and_votes_do_not_cross_epochs` (QCs, TCs, votes and timeouts of epoch 0 refused by epoch 1 under the same validators and the reverse, labelled or relabelled), `safety/epochs::each_epoch_starts_fresh_at_its_root_after_the_last_sequence` (a journal record of one epoch refused in another); and since the M6 exit gate under a different set, `testkit/handoff::nothing_signed_in_one_epoch_verifies_under_another_set` (epoch 1 drops a validator, reweights the rest and adds a key: QCs, TCs, state certificates, votes, timeouts, state votes and proposals of either epoch refused in the other, labelled or relabelled, all signed by members of both sets). Wrong block or view: covered, `types::cert::rejects_malformed_certificates` (relabelled block and view, swapped signatures), `types::cert::genesis_certificate_is_pinned_to_the_genesis_block` and `types::block::justify_must_certify_the_parent_in_its_round` (a justify for another block). Note for Sync/storage: anchored blocks take their parent QC without signature checks by design (D-80, `CertVerifier::vouch_parent`); that area reviews it. |
| Halting | Two valid QCs for one view halt voting, proposing, and timeouts; the halt flag and evidence survive restart; sync requests are still answered; identical duplicate QCs do not halt. | Two valid QCs for one view halt: covered, `consensus/reducer::conflicting_certificates_halt_the_node_but_sync_is_still_answered`, `consensus/traces::only_certificates_for_different_blocks_in_one_view_halt`, and the commit form of H1 in `consensus/traces::a_commit_that_would_replace_finalized_history_halts_the_node`. Halts voting, proposing and timeouts: covered; votes and timeouts by the reducer test above, `safety/vote_rule::a_certificate_conflicting_with_the_lock_yields_halt_evidence`, `safety/intents::halt_withholds_signatures_already_in_flight`, `pacemaker/timeouts::halt_cancels_timers_and_ignores_every_later_input`; proposals were enforced but untested until this review: `safety/recovery::halt_and_its_evidence_survive_restart` (the leader's proposal is refused, with a near miss) and `consensus/reducer::a_halt_survives_a_restart_and_a_halted_leader_never_proposes`. Halt flag and evidence survive restart: **was a bug, fixed in this review.** The safety journal kept the halt and signing stayed refused (`safety/recovery::halt_and_its_evidence_survive_restart`, `a_halt_that_never_became_durable_is_not_recovered`), so safety held; but the consensus state was rebuilt without it, so a restarted halted node armed timers, changed views, and reported itself healthy in `/status` and `/metrics`. The reducer now restores the halt from the recovered safety state, emits it again at start, and keeps the pacemaker stopped: `consensus/reducer::a_halt_survives_a_restart_and_a_halted_leader_never_proposes` and, end to end, `node/tests/halt::a_node_restarted_with_a_halt_in_its_journal_stays_halted` (both fail without the fix). Sync requests still answered: covered, the two reducer tests above (before and after a restart). Identical duplicate QCs do not halt: covered, `consensus/traces::only_certificates_for_different_blocks_in_one_view_halt` (same block, different signers), and the certified-fork near miss in `a_commit_that_would_replace_finalized_history_halts_the_node`. |
| TC | Mixed views/epochs; duplicate sender; one power unit below quorum; signature over a different view or context. | Mixed views: covered, certificate assembly refuses them (`types::cert::assembled_timeout_certificate_matches_the_signed_one`, `MixedStatements`), and since this review the collector is shown never to add timeouts across views: `pacemaker/timeouts::timeouts_for_different_views_never_add_up` (three senders in three views neither join nor certify; in one view they do), with `current_view_timeouts_survive_a_senders_future_timeout`, `a_sender_flooding_future_views_holds_one_buffer_slot`, `timeouts_below_the_current_view_are_ignored`. Mixed epochs: covered for one epoch, a certificate or a single timeout labelled with another epoch is refused (`types::cert::timeout_certificate_signs_only_the_view`, added in this review), and signatures over another epoch's timeout statement are refused (`testkit/certs::signatures_over_another_epoch_do_not_certify_this_one`); since E6.4 a second epoch's own set, `testkit/handoff::certificates_and_votes_do_not_cross_epochs` (TCs and timeouts of one epoch refused in the other). Duplicate sender: covered, `types::cert::assembled_timeout_certificate_matches_the_signed_one` (refused by the signer bitmap), `pacemaker/timeouts::join_at_weak_quorum_and_form_tc_at_quorum` (counts once). One power unit below quorum: covered, `types::cert::timeout_certificate_signs_only_the_view` (2 of 3), `assembled_timeout_certificate_matches_the_signed_one` (weighted), `pacemaker/timeouts::weak_quorum_and_quorum_are_measured_in_power_not_count`. Signature over a different view or context: covered, `types::cert::timeout_certificate_signs_only_the_view` (relabelled view; a vote signature for the same view; since this review, a whole certificate under another chain's verifier), `assembled_timeout_certificate_matches_the_signed_one` (a timeout verified under another chain cannot join), `types::cert::votes_and_timeouts_verify_membership_and_signature` (a vote signature replayed as a timeout). |
| HotStuff-2 view change | Leader entering by TC waits `max(2Δ, timer/3)` before proposing; the deadline moves earlier when a `NewView` raises `high_qc`; early proposal when a previous-view QC arrives; genesis rejects `base < 4Δ`; `NewView` with invalid or future QC; QC withheld by a Byzantine aggregator and revealed after the wait raises `high_qc` but not the lock; proposal without valid entry evidence rejected. | Read against the transition table (E1, P1, P1a, P1b, N1, T1). Leader entering by TC waits `max(2Δ, timer/3)`: covered, `pacemaker/view_change::leader_entering_by_tc_waits_max_of_two_delta_and_a_third_of_the_timer` (750 ms exactly at k = 2, nothing at 749 ms), `long_backoff_lengthens_the_wait_to_a_third_of_the_timer` (3,796 ms at k = 6). The deadline moves earlier when a `NewView` raises `high_qc` (P1a): covered at the pacemaker, `pacemaker/view_change::new_view_raising_high_qc_moves_the_deadline_earlier` (500 ms; and at once when the new deadline has passed); through the reducer's N1 path only since this review, `consensus/reducer::a_valid_new_view_ends_the_leader_wait_and_invalid_ones_are_ignored`. Early proposal when a previous-view QC arrives: covered, `pacemaker/view_change::previous_view_qc_ends_the_wait_at_once_and_drops_the_entry_tc`, `leader_entering_by_qc_proposes_at_once_without_entry_tc`. Genesis rejects `base < 4Δ`: covered, `types::params::tests::timing_boundaries`, `config::genesis::rejects_each_class_of_invalid_genesis` (`base = 4Δ − 1`), `pacemaker/timers::invalid_timing_is_rejected_by_the_config`. `NewView` with invalid or future QC: was partial (a QC not below the view only), **now covered**: `types::message::new_view_certificate_must_be_below_the_view` adds a forged and a sub-quorum QC, and the reducer test above shows all three are ignored (no `high_qc` change, no proposal). QC withheld by a Byzantine aggregator and revealed after the wait raises `high_qc` but not the lock: covered, `pacemaker/view_change::certificate_revealed_after_the_proposal_does_not_repropose`, `consensus/traces::an_observed_certificate_raises_high_qc_but_not_the_lock` (with the locked near miss), simulator scenario `delayed-qc`. Proposal without valid entry evidence rejected: covered, `types::message::proposal_after_timeout_needs_the_previous_view_tc` (missing, wrong-view and sub-quorum entry TC), `happy_path_proposal_needs_no_entry_tc`, `pacemaker/timers::qc_at_the_last_view_never_yields_a_proposal_without_entry_evidence`. |
| Genesis/epochs | Forged empty QC rejected; only pinned genesis accepted; arbitrary epoch/set injection rejected; live membership change rejected. | Forged empty QC rejected: covered, `types::cert::rejects_malformed_certificates` (no signers: below quorum), `types::cert::genesis_certificate_is_pinned_to_the_genesis_block` (the genesis certificate justifies only the genesis block), `types::block::rejects_each_validity_rule` (a genesis certificate on a non-genesis parent). Only the pinned genesis accepted: covered; the chain ID is the hash of the whole genesis configuration (`config::genesis::every_field_changes_the_chain_id_and_genesis_block`), so another genesis is another chain: peers refused at the handshake (`network/tests/transport::impostors_other_chains_and_wrong_dialers_are_refused`, `network::identity::identities_verify_only_for_their_key_and_chain`), data directories refused (`storage/tests/store::a_directory_is_locked_and_bound_to_its_chain`), certificates refused (`testkit/certs::signatures_do_not_cross_chains`), and the safety journal refused under another verifier (`safety/recovery::recovery_rejects_journals_that_lost_or_rewrote_acknowledged_records`, `VerifierMismatch`). Arbitrary epoch or set injection rejected: covered. A set comes only from the genesis file or, since E6.3, from a set change signed by a quorum of the current set (D-149, D-162): validator entries are decoded by the genesis configuration (`crates/config/src/genesis.rs`), `SetChange` and the snapshot's system section, and `ValidatorSet::try_new` outside tests builds epoch 0 from genesis or checks a set change (`crates/execution/src/system.rs`). Every signed message checks its epoch: block headers (`types::block::rejects_each_validity_rule`), QCs (`types::cert::rejects_malformed_certificates`), TCs and timeouts (`types::cert::timeout_certificate_signs_only_the_view`), and since this review votes (`types::cert::votes_and_timeouts_verify_membership_and_signature`) and state votes and certificates (`types::state_cert::tests::votes_assemble_into_a_certificate_that_verifies`). Live membership change rejected: covered in execution since E6.3: a set changes only through a version 2 set-change entry signed by a quorum of the outgoing set, refused otherwise with its own receipt (`testkit/epochs::a_quorum_signed_change_is_pending_and_a_second_is_refused`, `testkit/epochs::each_refusal_is_its_own_receipt_and_changes_nothing`, `testkit/epochs::quorum_is_power_not_count`, `testkit/epochs::version_1_chains_have_no_system_section`); since E6.4 consensus runs it from the next epoch, starting at `EpochStart` pinned to the closing block (`testkit/handoff::epoch_start_verifies_only_at_its_own_epochs_root`, `sim/tests/epochs.rs`, the `epoch-set-change` scenario); since E6.5 the node applies the same checks to entries submitted through `POST /set-change` and to gossiped ones (`node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`), and the `epoch-add`, `epoch-remove`, `epoch-replace-key`, `epoch-partition` and `epoch-byzantine-outgoing` scenarios change the set under faults. |
| Blocks/proposals | Wrong parent/height/QC/view/leader/signature/payload hash; missing ancestors; oversized or unavailable payload; malformed reference batches. | No gaps found. Wrong parent, height, epoch, unknown proposer, round not above the justify view, payload hash: covered, `types::block::rejects_each_validity_rule`. Wrong QC: covered, `types::block::justify_must_certify_the_parent_in_its_round` (genesis certificate on a non-genesis parent, a justify from another view), `types::cert::genesis_certificate_is_pinned_to_the_genesis_block` (a justify for another block), `consensus/tree::an_orphan_must_carry_a_justify_that_certifies_its_parent`, `an_orphan_justify_for_another_block_cannot_point_a_fetch_elsewhere`. Wrong leader and signature: covered, `types::message::proposal_must_come_from_the_leader_with_its_signature`, `proposal_signature_checks_without_the_parent`, and through the tree, `consensus/tree::invalid_proposals_change_nothing` (wrong leader, tampered payload, re-signed round; nothing stored, buffered or fetched). Missing ancestors: covered, `consensus/tree::a_missing_parent_is_fetched_and_the_orphan_connects`, `a_response_in_any_order_connects`, `fetched_blocks_are_accepted_only_when_wanted`, `the_orphan_pool_is_bounded_in_blocks_and_bytes`, `consensus/traces::a_commit_waits_for_missing_ancestors_and_fires_when_they_arrive`. Oversized payload: covered at every limit, `types::payload::tests::validation_enforces_each_limit_at_the_boundary` (transaction size, count, bytes), `decoding_rejects_oversized_input_before_copying`, `types::block::rejects_each_validity_rule` (an oversized transaction under a matching hash), `types::block::block_codec_round_trips_under_limits`, `network::frame::caps_unknown_tags_and_garbage_are_errors`. Unavailable payload: covered by construction (D-18: payloads travel inline in the block, so a node has the payload of every block it validates; a payload that does not match the header is refused, above). Malformed reference batches: no longer applies (D-18: no reference batches until a later protocol version adds a DAG or digest mode). |
| Leader election | Same inputs give the same leader; single validator always leads; sampled frequencies track voting power over many views; boundary values of `r` map to the correct validator; changing the set hash changes the schedule. | Same inputs give the same leader: covered, `crypto::leader::tests::schedule_is_deterministic_and_depends_on_set_hash` and the independent Python vectors `leader_indices_v1_v32`, `leader_among_without_0_v1_v32`, `leader_among_1_3_v1_v32` (`testkit/vectors`). Single validator always leads: covered, `crypto::leader::tests::single_validator_always_leads`. Frequencies track voting power: covered, `crypto::leader::tests::frequency_tracks_voting_power` (within 5% over 20,000 views at powers 10 to 40). Boundary values of `r`: covered, `types::validator::power_points_map_to_stake_intervals` (both edges of every interval), `the_largest_set_at_the_largest_power_does_not_overflow`, `crypto::leader::tests::reduce_matches_u128_arithmetic_when_high_bytes_are_zero`, `reduce_handles_largest_modulus_without_overflow`. Changing the set hash changes the schedule: covered, `schedule_is_deterministic_and_depends_on_set_hash`; and since this review the epoch too, `crypto::leader::tests::schedule_depends_on_the_epoch`. Beyond the matrix, D-102 to D-105 (written after it): `leader_among` was covered (`crypto::leader::tests::leader_among_everyone_is_the_d13_leader_and_respects_the_mask`, Python vectors) and the system by simulator scenarios `crashed-validator`, `slow-validator`, `dropped-votes`, but the selection rule had no unit test; added in this review: `consensus::reputation::tests::on_track_leaders_follow_the_d104_rule_in_every_branch` (an active D-13 leader keeps its view; an inactive one hands it to the sample among active validators other than the parent's proposer; the proposer alone if no one else is active; the D-13 leader if no one is), `a_backup_is_never_the_d13_leader_unless_it_is_alone`, `activity_records_each_certificate_signer_at_its_height_and_never_falls`. |
| Rounds/timers | Stale and duplicate timers; monotonic views; checked u64 exhaustion; ×1.5 growth reaching the cap; reset after an observed QC; huge `k` does not loop or overflow; old generation after cancellation; invalid evidence cannot advance view. | No gaps found. Stale and duplicate timers, and old generations after cancellation: covered, `pacemaker/timers::stale_and_duplicate_expiries_are_ignored` (a duplicate expiry, cancelled view and retransmit timers firing late, an unknown ID), `timer_ids_are_never_reused`, `own_timeout_is_retransmitted_every_view_timer_until_the_view_ends`. Monotonic views: covered, `pacemaker/timers::views_move_forward_only_on_previous_view_evidence` (older and current-view evidence never moves the view; a later TC jumps to evidence + 1), `restart_enters_the_view_after_the_recovered_high_qc`. Checked u64 exhaustion: covered, `pacemaker/timers::view_counter_exhaustion_stops_entry_without_wrapping` (QC at u64::MAX enters nothing; TC at u64::MAX − 1 enters the last view, then nothing), `types::primitives::tests::counters_do_not_wrap`, `pacemaker::timer::tests::backoff_exponent_counts_views_since_the_last_certificate`. ×1.5 growth reaching the cap: covered, `pacemaker::timer::tests::grows_by_one_and_a_half_until_the_cap` (1,000 to 30,000 ms, every step), `recurrence_is_applied_to_the_previous_value` (rounding compounds), `pacemaker/timers::timer_grows_by_half_per_failed_view_and_resets_after_a_qc`. Reset after an observed QC: covered, the same pacemaker test (entering by QC_11 arms 1,000 ms) and `an_older_qc_shortens_the_next_view_timer_not_the_current_one`. Huge k does not loop or overflow: covered, `pacemaker::timer::tests::huge_k_saturates_at_the_cap` (k = u64::MAX with the default, the widest (cap u64::MAX) and a flat timing; under 120 steps, since the recurrence stops at the cap), `pacemaker/timers::huge_backoff_saturates_at_the_cap`, `ladder_ends_at_the_wait_and_contains_every_shorter_wait` (proptest). Invalid evidence cannot advance the view: covered, `pacemaker/timers::evidence_from_another_chain_cannot_advance_the_view` (QC, TC and timeout verified under another chain change nothing); forged or sub-quorum evidence cannot reach the pacemaker, which takes only verified certificates (QC area), and is ignored at the reducer (`consensus/reducer::a_valid_new_view_ends_the_leader_wait_and_invalid_ones_are_ignored`). |
| Safety | Same-slot conflicting votes; invalid lock override; cross-fork ancestry; pending write race; failure before/after persistence and signing; duplicate acknowledgments; recovery with exact intent. | Same-slot conflicting votes: covered, `safety/vote_rule::one_vote_per_view_even_before_the_first_is_durable` (not even the same block twice), and the generated `safety/crash_model::crashes_and_reordering_never_produce_conflicting_signatures` (256 runs of up to 60 operations; no two conflicting signatures ever, every journal vote above all earlier votes and timeouts, acknowledged state never backwards). Invalid lock override: covered, `safety/vote_rule::lock_refuses_the_no_lock_counterexample` (the TLC `nolock.cfg` trace, with the equal-rank near miss), `lock_rises_with_higher_justify_and_never_falls`, `votes_follow_the_chain_and_lock_on_each_justify`, `a_certificate_conflicting_with_the_lock_yields_halt_evidence`. Cross-fork ancestry: was partial (refusals only), **now covered**: `safety/vote_rule::a_higher_certificate_on_another_fork_is_voted_and_moves_the_lock` (locked on the main chain's `QC_3`, a block justified by `QC_5` of a fork off B2 is voted with no ancestry check and the lock moves there; the main chain's `QC_4` is then refused), and the crash model's pool now includes a fork-justified block per view (asserted to be voted in some run). Pending write race: covered, `one_vote_per_view_even_before_the_first_is_durable`, `safety/intents::reservation_blocks_conflicts_but_lets_other_intents_stack`, `in_flight_intents_are_bounded`, the crash model. Failure before or after persistence and signing: covered, `safety/recovery::every_boundary_of_a_vote_survives_a_crash_without_conflict` and `every_boundary_of_a_proposal_survives_a_crash_without_equivocation` (all seven boundaries), `a_crash_between_stacked_intents_keeps_every_durable_update`, `safety/intents::a_journal_failure_stops_all_signing_until_restart`, the crash model (both journal faults). Duplicate acknowledgments: covered, `safety/intents::a_signature_is_released_only_after_the_matching_acknowledgment` (premature signature, unknown intent, a second persist acknowledgment, a duplicate signature completion), `an_out_of_order_acknowledgment_stops_signing`, `a_journal_sequence_that_does_not_increase_stops_signing`, `signatures_that_do_not_match_the_durable_statement_are_rejected`. Recovery with exact intent: covered, `every_boundary_of_a_vote_survives_a_crash_without_conflict` (resumed statement and signature equal the original), `recovery_rejects_journals_that_lost_or_rewrote_acknowledged_records`, `records_round_trip_through_their_encoding`, `empty_journal_recovers_the_genesis_state`. Model checks: run by hand until this review; now the negative controls are routine and the full set runs at each milestone gate (paragraph below the Safety and progress criteria). |
| Commit | Selected protocol's positive and negative traces; conflicting branches; certified child in a nonconsecutive view does not commit; skipped ancestor; duplicate finality; prefix-only extension. | No gaps found. Positive and negative traces of C1: covered, `consensus/traces::commits_follow_consecutive_certificates_and_include_ancestors_in_height_order` (B1 through `QC_1`, `QC_2`; B2 and B4 in one batch through `QC_4`, `QC_5`; `QC_2`, `QC_4` commit nothing), `the_tlc_no_lock_counterexample_is_refused_by_the_lock` and its near miss `the_tlc_trace_near_miss_an_unlocked_validator_votes_for_the_fork`. Conflicting branches: covered, `consensus/traces::a_commit_that_would_replace_finalized_history_halts_the_node` (with the certified-fork near miss), `only_certificates_for_different_blocks_in_one_view_halt`. Certified child in a nonconsecutive view does not commit: covered, `consensus/traces::a_certified_child_two_views_later_does_not_commit`, `consensus/reducer::a_certified_child_in_a_nonconsecutive_view_does_not_commit_its_parent`. Skipped ancestor: covered, the height-order trace above (view 3 skipped; B2 and B4 commit together, in height order, then apply in order), `consensus/traces::a_commit_waits_for_missing_ancestors_and_fires_when_they_arrive` (a response short of a stored block commits nothing). Duplicate finality: covered, `consensus/reducer::duplicate_inputs_neither_vote_nor_apply_twice` (a second acknowledgment applies nothing; the certificate again commits nothing), `finality_acknowledged_out_of_order_waits_for_the_earlier_batch`, `duplicated_and_reordered_delivery_never_double_votes_or_double_applies`, and since this review the restart case that reaches C1's "already final" guard, `consensus/reducer::a_node_restarted_at_its_finalized_tip_does_not_finalize_it_again`. Prefix-only extension: covered, H1 above, `consensus/tree::blocks_that_cannot_extend_the_committed_tip_are_refused`, the durable store (`storage/tests/store::the_store_keeps_the_block_store_contract_across_reopening`, `NotExtendingFinalized`), and prefix compatibility asserted at every event in cluster runs (`consensus/reducer` harness) and simulator runs (`Violation::Fork`). Two E2.5 mutants re-run in this review: C1 without the consecutive-view guard fails three tests (`a_certified_child_in_a_nonconsecutive_view_does_not_commit_its_parent`, `a_certified_child_two_views_later_does_not_commit`, `commits_follow_consecutive_certificates_and_include_ancestors_in_height_order`); C1 without the "already final" guard failed only the cluster sweep `a_crash_at_every_signing_boundary_stays_safe_and_recovers` (a harness check that finality records are not empty), so the restart trace above was added and fails too. TLC `equal` (the 4-validator commit model at 6 views): a re-run in this review was killed before finishing (out of memory beside test builds on a 2-core, 7 GB container); run alone at the M5 exit gate it passes with the recorded 68,630,251 distinct states (see [M5 exit gate](#m5-exit-gate)). |
| Mempool | ID duplicates; per-sender gaps; eligibility; deterministic local policy under same inputs; exact byte/count limits; eviction/replacement; committed removal. | ID duplicates: covered, `mempool/tests/mempool::admission_checks_encoding_signature_nonce_window_and_duplicates` (a duplicate is known, not an error; another transaction for a taken nonce is refused). Per-sender gaps: covered, `reaping_is_round_robin_contiguous_and_follows_the_chain` (a gap waits; filling it makes both reapable), `invariants_hold_under_any_sequence` (reaps carry contiguous nonces per sender). A known finding at review time, since fixed (D-144): reaping skipped a sender's run in flight and took the nonces after it, so when the proposal holding that run was lost, the next block carried a gap and those transactions executed with a gapped receipt (E5.6 finding 3). Now each payload continues the chain of the block it extends: `a_run_in_a_lost_proposal_is_reaped_again_not_skipped`, and the invariants proptest checks every reap against its chain, with lost blocks (the old rule fails both). Eligibility: covered, the reaping test (a child of a block does not repeat it; a block that does not build on a lost one carries its transactions again at once), `a_proposal_puts_held_transactions_in_flight` (in flight, also before gossip delivers them), the invariants proptest (each reap starts exactly after its chain). Deterministic local policy under the same inputs: was covered only by construction (no clock or randomness, D-89; ordered maps), **now tested**: `the_same_operations_give_the_same_pool` (proptest; two pools, same operations, same answers, reaps and contents at every step). Exact byte and count limits: covered for the count, per-sender count, nonce window (63 ahead accepted, 64 refused) and reap limits (`reaping_respects_its_limits_and_rotates_between_reaps`); the pool's byte limit was only an upper bound in the proptest, **now exact**: `the_byte_limit_holds_at_its_exact_boundary`. Eviction and replacement: covered, `a_full_pool_evicts_only_transactions_waiting_behind_a_gap` (D-110: ready and in-flight transactions never evicted; a waiting newcomer evicts nothing), the invariants proptest (admission never evicts a ready transaction); no replacement: the first transaction for a nonce is kept. A known finding at review time, since fixed (D-143): waiting transactions never expired, so after an overload the pools stayed full and every admission scanned them all (E5.6 finding 1). Now they expire after `waiting_views` (`a_transaction_waiting_behind_a_gap_expires`; the invariants proptest after every reap), and the eviction victim comes from an index the proptest checks against the D-110 rule. Committed removal: covered, the reaping test (`committed` drops nonces below the new committed one), and end to end `node/tests/mempool::submitted_transactions_commit_once_on_every_node` (pools drain). |
| Execution | Same ordered history yields same roots/receipts; rejected tx semantics; duplicate apply; wrong block at existing height; crash recovery cursor; stalled executor. | No gaps found. Same ordered history yields the same roots and receipts: covered, `execution/executor::execution_is_deterministic_under_replay` (proptest; also the incremental root equals the recomputed one), `orderbook/tests/model::engine_and_naive_model_agree` (proptest against a naive model), every simulator run (`mocks::clients_drive_every_receipt_kind_and_roots_agree`, `sim/tests/exchange`), `node/tests/exchange::orders_match_once_and_every_node_holds_the_same_book`, and the state certificates every node signs (E5.4). Rejected transaction semantics: covered, `execution/executor::each_rule_yields_its_receipt_in_payload_order` (applied, stale and duplicate, gapped, bad signature, malformed entry, malformed body that still advances the nonce), `orderbook/tests/executor::admission_follows_d61_and_applied_receipts_carry_every_action`, the engine's reason codes (`orderbook/tests/engine`, golden `ob_result_reasons`). Duplicate apply and wrong block at an existing height: covered, `execution/executor::the_cursor_replays_idempotently_and_refuses_conflicts_and_gaps` (the last block replays to the same result; older or gapped heights are `OutOfOrder`; another block at the applied height is a fatal `Conflict`), `orderbook/tests/executor::the_faucet_mints_and_the_cursor_is_idempotent`. Crash recovery cursor: covered, `execution/executor::a_restored_snapshot_continues_with_the_same_roots_and_bad_ones_are_refused` and `orderbook/tests/executor::restoring_a_snapshot_continues_exactly_like_replay` (a restored executor continues exactly like one that replayed; a wrong root, block, height, flipped, truncated or padded snapshot is refused), `node/tests/sync::a_killed_node_restarts_at_its_tip_and_lock`, `node/tests/checkpoint::a_restart_resumes_from_the_newest_valid_checkpoint`, and the devnet's SIGKILL restart. Stalled executor: covered as specified ("finality is irrevocable even if execution stalls", interfaces.md): the reducer never waits for execution (`ExecutionApplied` only records the last result), and every single-node trace in `consensus/traces` and `consensus/reducer` finalizes without any execution acknowledgment. In the node, execution runs in the event loop after finality is durable, so a slow executor slows that node like any slow validator, and a crash before execution replays from the store on restart (above). |
| Sync/storage | Untrusted response injection; truncation; orphan flood; finalize atomicity; pruning preserves lock/proof dependencies; fetch bounds; recovery resumes correct tip. | No gaps found. Untrusted response injection: covered, `node/tests/sync::sync_answers_from_peers_not_asked_are_dropped`, `node::fetch::tests::retries_rotate_and_only_the_asked_peer_answers_in_time` (only the asked peer, only in time), `consensus/tree::fetched_blocks_are_accepted_only_when_wanted`, `certificate_proof_tampering_cannot_smuggle_a_fetch`, `an_orphan_justify_for_another_block_cannot_point_a_fetch_elsewhere`, `consensus/range_sync::a_range_without_a_valid_proof_commits_nothing_and_stops`. Truncation: covered, a short response commits nothing and the commit fires when the rest arrives (`consensus/traces::a_commit_waits_for_missing_ancestors_and_fires_when_they_arrive`); torn journal and store tails are cut and corrupt history refused (`storage::journal::tests::torn_tails_are_cut_and_corrupt_history_is_refused`, `storage/tests/journal::appends_survive_reopening_and_torn_tails_are_cut`); truncated snapshots are refused (`orderbook/tests/executor::restoring_a_snapshot_continues_exactly_like_replay`). Orphan flood: covered, `consensus/tree::the_orphan_pool_is_bounded_in_blocks_and_bytes`, `one_unrequested_block_per_round`, and the generated tree schedules (`consensus/generated`). Finalize atomicity: covered, `storage/tests/store::power_cuts_keep_acknowledged_finality`, `storage/tests/crash::kills_at_every_crash_point_lose_no_vote_and_allow_no_conflict`, and the mock's contract `testkit/mocks::store_finalizes_atomically_and_prunes_forks`. Pruning preserves lock and proof dependencies: covered, the lock lives in the safety journal, which pruning never touches; the store refuses to prune above the finalized tip and keeps commit proofs (`storage/tests/store::the_store_keeps_the_block_store_contract_across_reopening`, `PruneAboveFinalized`); the tree keeps the committed chain, its descendants and blocks it was told to keep (`consensus/tree::pruning_keeps_the_committed_chain_its_descendants_and_kept_blocks`). Fetch bounds: covered, `consensus/tree::fetches_are_bounded_queued_and_retried`, `consensus/range_sync::a_failed_range_fetch_is_retried_with_a_new_fetch`, `sync_answers_fit_under_the_byte_cap`, and the node fetch test above. Recovery resumes the correct tip: covered, `node/tests/sync::a_killed_node_restarts_at_its_tip_and_lock`, the storage kill test above, `node/tests/checkpoint::a_restart_resumes_from_the_newest_valid_checkpoint`. The anchored shortcut (D-80: a fetched chain is checked against a certified anchor without checking its inner certificates' signatures) was reviewed and is sound: each block header encodes its justify, so the block ID commits to it, and the anchor's certificate must certify the chain's last block. Two recorded mutants re-run in this review, and both fail tests: without the anchor check, `types::block::tests::an_anchored_chain_must_link_and_end_at_its_anchor`; vouching for parents without checking their shape and quorum, `an_anchored_chain_validates_like_one_block_at_a_time` and the storage tests. |
| Evidence | Valid conflicting statements accepted; identical statements and different slots not treated as equivocation; forged signatures rejected. | Certificate evidence (H1, the only evidence the MVP keeps): no gaps found. Valid conflicting statements accepted: covered, `safety/vote_rule::a_certificate_conflicting_with_the_lock_yields_halt_evidence`, `consensus/traces::only_certificates_for_different_blocks_in_one_view_halt`, `a_commit_that_would_replace_finalized_history_halts_the_node`, and kept across restart, `safety/recovery::halt_and_its_evidence_survive_restart`. Identical statements and different slots are not equivocation: covered, `safety/vote_rule::evidence_requires_a_real_conflict` (same block; different views; the same commit), `consensus/tree::identical_certificates_do_not_conflict_and_different_blocks_do`. Forged signatures rejected: covered, evidence is built only from verified certificates, which only `CertVerifier` makes (`testkit/certs::tampered_certificates_are_rejected`, `sim/byzantine::forged_votes_never_count`), and a journal whose evidence was tampered with is refused on recovery (`safety/recovery::recovery_rejects_journals_that_lost_or_rewrote_acknowledged_records`). Not applicable until slashing (decided in this review): evidence that one validator signed two conflicting votes or proposals. Nodes do not collect it; the simulator detects double signing only as an oracle over what nodes signed (`sim/byzantine::twins_equivocate_and_honest_nodes_stay_safe_and_live`), which is not evidence a third party can check. It is a required case of the slashing work ([planning](planning.md#later)). |
| Config/resources | Zero/invalid timeout settings, bad limits, unsupported versions, local path differences do not change consensus; bounded future-view and orphan buffers. | Zero and invalid timeout settings: covered, `types::params::tests::timing_boundaries`, `config::genesis::tests::rejects_each_class_of_invalid_genesis`, `pacemaker/timers::invalid_timing_is_rejected_by_the_config`. Bad limits: covered, `types::params::tests::limits_reject_zero_excess_and_inconsistency` and the genesis test. Unsupported versions: covered, the genesis test (`UnsupportedVersion`). Local path differences do not change consensus: covered, the chain ID and every consensus parameter come from the genesis file alone; `node/tests/sync::four_nodes_commit_one_chain_and_execute_it` runs four nodes, each with its own data directory and ports, to one chain; `node::config::tests::a_full_file_parses_and_resolves_paths`. Bounded future-view and orphan buffers: covered, `pacemaker/timeouts::a_sender_flooding_future_views_holds_one_buffer_slot`, `consensus/tree::the_orphan_pool_is_bounded_in_blocks_and_bytes`, `one_unrequested_block_per_round`. Votes for future views were bounded by construction (only views within `VOTE_WINDOW` of the current one are kept) but untested, **now tested**: `consensus/reducer::votes_beyond_the_window_are_not_kept` (a flood of four votes per view up to view 2,000 keeps nothing; within the window four per view are kept, and duplicates add nothing). |

Every transition that updates a lock or commits a block needs a protocol-derived
positive case and a near-miss negative case. A test duplicating the code's own
predicate is insufficient: use independently specified multi-view traces.

## M1 coverage

Each row of the [domain model](domain-model.md) that M1 implements, with the
tests that check it. Test names are `crate::module::test`; `types` is
`sagittarius-types`, and `testkit/certs`, `testkit/mocks`, and `testkit/vectors`
are the integration tests in `crates/testkit/tests/`, which use real BLAKE3 and
Ed25519. Unit tests in `types` use a fake hasher and signature scheme so that
`types` keeps no dependencies (D-27).

Golden vectors (`testkit/vectors::rust_matches_independent_python_vectors`) cover
every encoding below: `tools/vectors/gen.py` reimplements the spec in Python, and
the Rust test must reproduce every entry, in order, byte for byte (67 entries in
`crates/testkit/tests/vectors/v0.txt` as of 2026-11-10).

| Domain-model row | Tests |
| --- | --- |
| ProtocolContext | `types::context::encodes_as_chain_id_then_version`; `config::genesis::every_field_changes_the_chain_id_and_genesis_block`; `testkit/certs::signatures_do_not_cross_chains`; `types::cert::rejects_malformed_certificates` (other chain) |
| ValidatorId | `types::validator::rejects_invalid_entries` (ID mismatch); `crypto::hash::golden_vectors`; `config::genesis::rejects_each_class_of_invalid_genesis` (forged ID, weak key) |
| Validator | `types::validator::rejects_invalid_entries`; network addresses are `LocalSettings`, never consensus data; status and jailing are later (epoch reconfiguration) |
| VotingPower | `types::validator::builds_weighted_set`, `power_counts_each_validator_once`; `types::quorum` table tests |
| ValidatorSet | `types::validator::rejects_invalid_entries` (empty, zero power, duplicate, order, 128 limit), `heavy_validator_cannot_be_outvoted_by_count`, `power_points_map_to_stake_intervals`; `crypto/tests/validator_set` |
| Epoch | `types::cert::rejects_malformed_certificates` and `types::block::rejects_each_validity_rule` (wrong epoch); transitions since E6.4: `testkit/handoff` (the start certificate, suffix blocks, bridged proofs), `safety/epochs`, `storage/epochs`, `sim/epochs`, `node/epochs` |
| Round / View, Height | `types::primitives::counters_do_not_wrap`; `types::block::rejects_each_validity_rule` (height). Reducer use is M2 |
| Leader election | `crypto::leader` tests (determinism, single validator, frequency, set-hash dependence, reduction); vector `leader_indices_v1_v32` |
| Transaction | `types::transaction::signed_transaction_verifies_and_binds_every_field`, `entry_decoding_round_trips_and_bounds_size`; vectors `tx`, `tx_id`, `tx_account_id`. Nonce rules are execution (E3.4) |
| Batch / Payload | `types::payload::encodes_count_then_length_prefixed_entries`, `validation_enforces_each_limit_at_the_boundary`, `decoding_rejects_oversized_input_before_copying`; `types::block::rejects_each_validity_rule` (payload hash, oversized entry) |
| Mempool state | M4 (E4.4) |
| BlockHeader | `types::block::accepts_child_of_genesis_and_grandchild`, `rejects_each_validity_rule`, `justify_must_certify_the_parent_in_its_round`. Fetching unknown parents is M2 (E2.3) |
| Block | `types::block::genesis_header_layout`, `block_codec_round_trips_under_limits`; vectors `block1_id`, `block2_id` |
| Proposal | `types::message::happy_path_proposal_needs_no_entry_tc`, `proposal_after_timeout_needs_the_previous_view_tc`, `proposal_must_come_from_the_leader_with_its_signature`; `testkit/certs::proposals_validate_end_to_end` |
| Vote | `types::cert::votes_and_timeouts_verify_membership_and_signature`; `types::statement::vote_and_proposal_with_same_fields_do_not_share_signatures`. One vote per view is M2 (E2.2) |
| QC | `types::cert::exact_quorum_passes_and_one_unit_below_fails`, `weighted_power_decides_not_signer_count`, `rejects_malformed_certificates`, `codec_round_trips_and_rejects_unknown_tags`, `qc_verifies_exactly_when_signers_hold_quorum`; `testkit/certs::one_heavy_validator_against_many_light_ones`, `tampered_certificates_are_rejected`, `real_qc_verifies_exactly_at_quorum` |
| Timeout | `types::cert::votes_and_timeouts_verify_membership_and_signature` (a vote signature is not a timeout signature) |
| TC | `types::cert::timeout_certificate_signs_only_the_view`; `testkit/certs::equal_weights_need_three_of_four` |
| NewView | `types::message::new_view_certificate_must_be_below_the_view` |
| Genesis certificate | `types::cert::genesis_certificate_is_pinned_to_the_genesis_block`; `types::block::justify_must_certify_the_parent_in_its_round` |
| ConsensusState, SafetyState, PacemakerState, CommitDecision | M2 |
| BlockStore / Ledger | Contract and mock: `testkit/mocks::store_finalizes_atomically_and_prunes_forks`, `store_rejects_orphans_and_qcs_for_unknown_blocks`. Durable store is M4 |
| ExecutionResult | Contract and mock: `testkit/mocks::executor_applies_in_order_and_replays_idempotently`. Toy executor is E3.4 |
| Safety journal | Contract and mock: `testkit/mocks::journal_keeps_exactly_the_durable_records_across_restart`. Intents: [M2 coverage](#safety-rules-and-journal-e22) |
| EquivocationEvidence | `HaltEvidence` in M2 (H1); see [M2 coverage](#safety-rules-and-journal-e22) |
| ConsensusMsg | `types::message::envelope_round_trips_every_variant_and_rejects_unknown_tags`, `decoding_arbitrary_bytes_never_panics`, `sync_limits_are_enforced_while_decoding`; vectors `msg_*`. Sender authentication is M4 |
| Protocol config | `config::genesis::default_config_validates_and_round_trips`, `builder_order_does_not_change_the_chain`, `every_field_changes_the_chain_id_and_genesis_block`, `rejects_each_class_of_invalid_genesis`, `decoding_rejects_oversized_validator_lists`; `types::params::limits_reject_zero_excess_and_inconsistency`, `timing_boundaries` |
| Local config | `config::local::log_levels_parse_case_insensitively`; `LocalSettings` is not an input to any hash |

Signing domains are distinct (`types::domain::context_strings_are_distinct`,
`crypto::hash::same_bytes_hash_differently_per_domain`,
`crypto::ed25519::signature_does_not_transfer_across_domains`). The core crates
are checked free of I/O dependencies by `scripts/check_core_deps.py`, whose
`--self-test` fails on a deliberate violation.

## M2 coverage

Tests for M2, ending with the [exit gate](#m2-exit-gate). Names are `crate::module::test` for
unit tests and `crate/file::test` for integration tests in `crates/<crate>/tests/`.
`pacemaker` is `sagittarius-pacemaker`; its integration tests use real keys
from the test kit and a virtual clock that carries out the timer actions.

### Pacemaker (E2.1)

| Matrix cell | Tests |
| --- | --- |
| Rounds/timers: ×1.5 growth reaching the cap | `pacemaker::timer::tests::grows_by_one_and_a_half_until_the_cap`, `recurrence_is_applied_to_the_previous_value`, `ladder_ends_at_the_wait_and_contains_every_shorter_wait` (proptest); `pacemaker/timers::timer_grows_by_half_per_failed_view_and_resets_after_a_qc` |
| Rounds/timers: reset after an observed QC | `pacemaker/timers::timer_grows_by_half_per_failed_view_and_resets_after_a_qc`, `an_older_qc_shortens_the_next_view_timer_not_the_current_one` |
| Rounds/timers: huge `k` does not loop or overflow | `pacemaker::timer::tests::huge_k_saturates_at_the_cap`, `backoff_exponent_counts_views_since_the_last_certificate`; `pacemaker/timers::huge_backoff_saturates_at_the_cap` |
| Rounds/timers: stale and duplicate timers; old generation after cancellation | `pacemaker/timers::stale_and_duplicate_expiries_are_ignored`, `timer_ids_are_never_reused`; `pacemaker/determinism` (stale expiries have no effect) |
| Rounds/timers: monotonic views | `pacemaker/timers::views_move_forward_only_on_previous_view_evidence`; `pacemaker/determinism` |
| Rounds/timers: checked u64 exhaustion | `pacemaker/timers::view_counter_exhaustion_stops_entry_without_wrapping`, `qc_at_the_last_view_never_yields_a_proposal_without_entry_evidence`; `pacemaker::pacemaker::tests::exhausted_timer_ids_stop_the_pacemaker_instead_of_wrapping` |
| Rounds/timers: invalid evidence cannot advance the view | Inputs are `Verified*` types only; `pacemaker/timers::evidence_from_another_chain_cannot_advance_the_view`; `pacemaker/timeouts::weak_quorum_and_quorum_are_measured_in_power_not_count`, `timeouts_below_the_current_view_are_ignored` |
| View change: leader entering by TC waits `max(2Δ, timer/3)` | `pacemaker/view_change::leader_entering_by_tc_waits_max_of_two_delta_and_a_third_of_the_timer`, `long_backoff_lengthens_the_wait_to_a_third_of_the_timer` |
| View change: deadline moves earlier when `NewView` raises `high_qc` | `pacemaker/view_change::new_view_raising_high_qc_moves_the_deadline_earlier` |
| View change: early proposal on a previous-view QC | `pacemaker/view_change::leader_entering_by_qc_proposes_at_once_without_entry_tc`, `previous_view_qc_ends_the_wait_at_once_and_drops_the_entry_tc` |
| View change: genesis rejects `base < 4Δ` | `config::genesis::rejects_each_class_of_invalid_genesis`; `pacemaker/timers::invalid_timing_is_rejected_by_the_config` |
| View change: `NewView` with invalid or future QC | `types::message::new_view_certificate_must_be_below_the_view` (M1) |
| View change: QC withheld and revealed after the wait | `pacemaker/view_change::certificate_revealed_after_the_proposal_does_not_repropose` (raises `high_qc`, no second proposal). The "not the lock" half is a safety-rule test, E2.2 |
| View change: proposal without valid entry evidence rejected | `types::message::proposal_after_timeout_needs_the_previous_view_tc` (M1); the pacemaker attaches `TC_{v-1}` exactly when needed (`pacemaker/determinism`) |
| O1, O2, T2 | `pacemaker/timeouts::own_timeout_on_view_timer_expiry`, `join_at_weak_quorum_and_form_tc_at_quorum`, `view_timer_after_joining_does_not_sign_again`, `timeouts_for_a_future_view_can_form_its_tc`, `joined_future_view_retransmits_once_entered`; `pacemaker/timers::own_timeout_is_retransmitted_every_view_timer_until_the_view_ends`; `types::cert::assembled_timeout_certificate_matches_the_signed_one` |
| E1 effects | `pacemaker/view_change::non_leader_sends_new_view_only_after_a_tc`, `leader_does_not_send_new_view_to_itself`, `view_entry_actions_come_in_protocol_order`, `stake_weighted_schedule_is_supplied_by_the_runtime`; `pacemaker/timers::restart_enters_the_view_after_the_recovered_high_qc` |
| Config/resources: bounded future-view buffers | `pacemaker/timeouts::a_sender_flooding_future_views_holds_one_buffer_slot`, `current_view_timeouts_survive_a_senders_future_timeout` |
| Halting (pacemaker part) | `pacemaker/timeouts::halt_cancels_timers_and_ignores_every_later_input` |
| Determinism | `pacemaker/determinism::generated_inputs_are_deterministic_and_keep_the_invariants`: 512 generated sequences of certificates, timeouts, live and stale expiries, and halts, run twice with identical actions. Checked after every input: views rise by evidence + 1, no timer outlives its view or is reused, at most one proposal and one signed timeout per view, proposals only by the leader with the right entry TC, `NewView` only to another leader, nothing after a stop. A coverage count fails the test if no case reaches a proposal with and without an entry TC, an assembled TC, a retransmission, and a stop |

### Safety rules and journal (E2.2)

`safety` is `sagittarius-safety`. Its integration tests run one validator's
signing path with real keys, a `MemoryJournal` holding encoded records, and a
ledger of every signature ever produced, across crashes.

| Matrix cell | Tests |
| --- | --- |
| Safety: same-slot conflicting votes | `safety/vote_rule::one_vote_per_view_even_before_the_first_is_durable`; `safety/crash_model` |
| Safety: invalid lock override | `safety/vote_rule::lock_refuses_the_no_lock_counterexample` (the TLC `nolock.cfg` trace, with the equal-rank near miss), `lock_rises_with_higher_justify_and_never_falls`, `votes_follow_the_chain_and_lock_on_each_justify` |
| Safety: cross-fork ancestry | `safety/vote_rule::lock_refuses_the_no_lock_counterexample` (genesis-justified fork); `safety/crash_model` (blocks of three justify ranks per view) |
| Safety: pending write race | `safety/vote_rule::one_vote_per_view_even_before_the_first_is_durable`; `safety/intents::reservation_blocks_conflicts_but_lets_other_intents_stack`, `in_flight_intents_are_bounded`; `safety/crash_model` |
| Safety: failure before/after persistence and signing | `safety/recovery::every_boundary_of_a_vote_survives_a_crash_without_conflict`, `every_boundary_of_a_proposal_survives_a_crash_without_equivocation`, `a_crash_between_stacked_intents_keeps_every_durable_update`; `safety/intents::a_journal_failure_stops_all_signing_until_restart`; `safety/crash_model` |
| Safety: duplicate acknowledgments | `safety/intents::a_signature_is_released_only_after_the_matching_acknowledgment`, `an_out_of_order_acknowledgment_stops_signing`, `a_journal_sequence_that_does_not_increase_stops_signing`, `signatures_that_do_not_match_the_durable_statement_are_rejected`; stale completions in `safety/crash_model` |
| Safety: recovery with exact intent | `safety/recovery::every_boundary_of_a_vote_survives_a_crash_without_conflict` (resumed bytes and signature equal the original), `recovery_rejects_journals_that_lost_or_rewrote_acknowledged_records`, `records_round_trip_through_their_encoding`, `empty_journal_recovers_the_genesis_state` |
| Halting | `safety/recovery::halt_and_its_evidence_survive_restart`, `a_halt_that_never_became_durable_is_not_recovered`; `safety/intents::halt_withholds_signatures_already_in_flight`; `safety/vote_rule::a_certificate_conflicting_with_the_lock_yields_halt_evidence`. Sync answering while halted is E2.4 |
| Evidence | `safety/vote_rule::evidence_requires_a_real_conflict` (same block, different views, same commit); `safety/recovery::recovery_rejects_journals_that_lost_or_rewrote_acknowledged_records` (tampered certificates). Forged-signature rejection is `CertVerifier` (M1) |
| View change: withheld QC raises `high_qc` but not the lock | The lock moves only in `authorize_vote` (`safety/vote_rule::votes_follow_the_chain_and_lock_on_each_justify`); no API raises it from an observed certificate |
| Timeouts (O1) | `safety/vote_rule::timeout_raises_last_voted_view_and_blocks_a_vote_in_that_view` |
| Proposals (P2) | `safety/vote_rule::one_proposal_per_round_and_only_by_its_proposer` |
| Generated crash model | `safety/crash_model::crashes_and_reordering_never_produce_conflicting_signatures`: 256 runs of up to 60 operations (authorizations over competing blocks, journal writes with both faults, signing, delivery, stale completions, halts, crashes). Checked: no conflicting votes or proposals in the all-time ledger, every signature preceded by a durable record of its exact statement, acknowledged state never decreases across crashes, journal order keeps one vote per view and none after a timeout. A coverage count fails the test if no run reaches a crash with resume, a release, and refusals for an existing vote, the lock, a failure, and a halt |

### Block tree (E2.3)

`consensus` is `sagittarius-consensus`; its tests use real keys and signed
proposals from the test kit.

| Matrix cell | Tests |
| --- | --- |
| Blocks/proposals: wrong parent, height, QC, leader, signature, payload hash | `consensus/tree::invalid_proposals_change_nothing` (wrong leader, payload not matching its hash, re-signed header); per-rule block checks are M1 (`types::block::rejects_each_validity_rule`); `types::message::proposal_signature_checks_without_the_parent` |
| Blocks/proposals: missing ancestors | `consensus/tree::a_missing_parent_is_fetched_and_the_orphan_connects`, `a_response_in_any_order_connects` |
| Sync/storage: untrusted response injection | `consensus/tree::fetched_blocks_are_accepted_only_when_wanted` |
| Sync/storage: orphan flood; fetch bounds | `consensus/tree::the_orphan_pool_is_bounded_in_blocks_and_bytes`, `one_unrequested_block_per_round`, `fetches_are_bounded_queued_and_retried`, `an_orphan_must_carry_a_justify_that_certifies_its_parent`, `an_orphan_justify_for_another_block_cannot_point_a_fetch_elsewhere`, `certificate_proof_tampering_cannot_smuggle_a_fetch` |
| Sync/storage: pruning preserves lock/proof dependencies | `consensus/tree::pruning_keeps_the_committed_chain_its_descendants_and_kept_blocks` |
| Commit: conflicting branches; prefix-only extension | `consensus/tree::blocks_that_cannot_extend_the_committed_tip_are_refused` (also `commit_path` and `mark_committed`); the C1 rule itself is E2.4 |
| Halting: identical duplicate QCs do not halt; conflicting QCs give evidence | `consensus/tree::identical_certificates_do_not_conflict_and_different_blocks_do` |
| T1: `high_qc` only advances to a strictly higher view | `consensus/tree::high_qc_rises_only_to_a_strictly_higher_view`, `proposals_on_known_parents_are_validated_stored_and_reported` |
| Config/resources: bounded orphan buffers | `consensus/tree::the_orphan_pool_is_bounded_in_blocks_and_bytes`; `consensus/generated` |
| Generated sequences | `consensus/generated::generated_inputs_are_deterministic_and_keep_the_tree_sound`: 32 fixed-seed runs of up to 32 inputs (chain growth, proposals of chain blocks, forks, and same-round rivals, fetched responses, QCs, failed fetches, commits, prunes) under tight limits, each run twice with identical trees and events. Checked after every call: every stored block's parent is stored or the root, above the root; nothing is both stored and orphaned; pool, bytes, and fetches stay within limits; the root is an ancestor of the committed tip; `high_qc` never falls; parents are reported before children and every inserted block extends the committed tip; reported proposals are stored; fetches target missing blocks with fresh IDs. Coverage counts fail the test unless insertions, connected orphan chains, fetches, conflicts, rejections, prunes, and committed-tip refusals all occur |

Negative controls: each of these breakages in `tree.rs` fails at least one
test: accepting unrequested fetched blocks, skipping the committed-tip check,
not binding an orphan's justify to its parent, ignoring conflicting QCs,
unbounded fetches, no per-round cap, no orphan cap, pruning that keeps forks,
and replacing `high_qc` at an equal view. The generated suite alone catches the
missing committed-tip check and unbounded fetches.

### Consensus reducer (E2.4)

`consensus/reducer` drives the reducer two ways: a deterministic in-memory
cluster (`tests/harness`) with virtual time, a network that can duplicate and
reorder, encoded safety journals, real Ed25519 signers, finality storage, and
crash/restart, in which every runtime step (journal write, acknowledgment,
signing, signature delivery, outbox) takes its own millisecond; and a single
node with a synchronous runtime for directed traces. The harness asserts on
every applied block that it extends the node's ledger by exactly one.

| M2 exit gate / matrix cell | Tests |
| --- | --- |
| Healthy fixtures commit | `a_healthy_network_commits_one_chain_without_view_changes` (equal and unequal weights: 10 blocks, no timeouts, commit lag at most 3 views, one block per view) |
| Progress with a faulty validator | `a_silent_validator_costs_view_changes_but_not_progress` |
| Identical traces give identical effects | `identical_inputs_give_identical_effects` (stake-weighted, a silent validator, duplication and jitter; every node's effects and signatures compared) |
| Duplicate/reordered events cannot double-vote or double-apply | `duplicated_and_reordered_delivery_never_double_votes_or_double_applies` (three seeds), `duplicate_inputs_neither_vote_nor_apply_twice`, `finality_acknowledged_out_of_order_waits_for_the_earlier_batch` |
| Missing ancestry blocks acceptance | `missing_ancestry_blocks_the_vote_until_fetched` (no vote until the fetched ancestors connect; C1 then commits) |
| Modeled crashes at every signing boundary preserve safety | `a_crash_at_every_signing_boundary_stays_safe_and_recovers`: node 1 crashes at each millisecond of one vote's signing path, and the test asserts the sweep hit all five stages (before persist, persisted not acknowledged, acknowledged not signed, signed not delivered, released not sent); after restart every node reaches height 12 with one committed prefix and no validator ever signed two votes in a view or two proposals in a round, across incarnations. Safety-rule level: `safety/recovery`, `safety/crash_model` |
| Commit: certified child in a nonconsecutive view does not commit | `a_certified_child_in_a_nonconsecutive_view_does_not_commit_its_parent` |
| Halting | `conflicting_certificates_halt_the_node_but_sync_is_still_answered` (halt record persisted, no votes or timeouts afterwards, sync still served) |
| Sync serving | `sync_requests_are_answered_from_the_tree` (ancestors newest first with the last block's certificate; committed range ascending) |
| Q1 | `assembled_quorum_certificate_matches_the_signed_one` in `types::cert`; quorum formation is exercised by every cluster run |

Negative controls: each of these breakages in `reducer.rs` fails at least one
test: C1 without the consecutive-view guard, C1 re-finalizing committed blocks,
accepting finality acknowledgments out of order, no halt on conflicting QCs,
proposals that never carry the entry TC, and `high_qc` never reaching the
pacemaker.

### Protocol traces (E2.5)

`consensus/traces` drives single reducers (`tests/solo`) through multi-view
traces whose expected outcomes come from `docs/protocol.md`. Fixture
certificates are signed only by validators other than the node under test.

| Transition | Positive trace | Near-miss negative |
| --- | --- | --- |
| V2 lock (TLC `nolock.cfg`) | `the_tlc_no_lock_counterexample_is_refused_by_the_lock`: TLC 1.7.4 reproduces the 8-step counterexample (4 equal validators, z1 Byzantine). Three honest reducers replay it in an order their entry rules allow; `QC_1`, `QC_2`, and `TC_2` are assembled from the votes and timeouts they actually signed plus z1. B1 commits; h2 and h3, in view 3 with `last_voted_view` 2 and B3 stored, refuse B3 (justify 0 below lock 1); `QC_3` then cannot form (power 2 of 3), and no honest node finalizes B3 | `the_tlc_trace_near_miss_an_unlocked_validator_votes_for_the_fork`: a validator that voted B1 but only observed `QC_2` votes B3, while its locked twin refuses it |
| V2 lock update | `the_lock_follows_each_voted_justify_across_a_view_change`: locks 0, 1, 2, then 3 after a failed view and entry by TC | Same test: justify one view below the lock refused; equal to the lock accepted, lock unchanged |
| Lock vs. `high_qc` (derivation 2) | `an_observed_certificate_raises_high_qc_but_not_the_lock`: an observer with `high_qc` 2 and lock 0 votes a proposal justified by `QC_1` | Same test: a validator locked on `QC_2` refuses it |
| C1 commit | `commits_follow_consecutive_certificates_and_include_ancestors_in_height_order`: B1 commits through B2's certificate; after a failed view, `QC_5` with B5's justify `QC_4` commits B2 and B4 in one batch, in height order, then applies them in order | `a_certified_child_two_views_later_does_not_commit` (`QC_4`, `QC_6`); E2.4's `a_certified_child_in_a_nonconsecutive_view_does_not_commit_its_parent` |
| C1 waiting on ancestors | `a_commit_waits_for_missing_ancestors_and_fires_when_they_arrive`: a node that sees only `QC_5` fetches the chain and then commits | Same test: a response missing B1 commits nothing and keeps B1 wanted |
| H1 conflicting commit | `a_commit_that_would_replace_finalized_history_halts_the_node`: forks X and Y stored before B1 commits; `QC_4(Y)` would commit X: halt, with evidence naming B1 and X | Same test: `QC_3(X)` alone certifies the fork but commits nothing, so no halt |
| H1 conflicting QCs | `only_certificates_for_different_blocks_in_one_view_halt` | Same test: the same block certified twice by different signer sets does not halt |

Negative controls: each breakage fails the trace that targets it. No lock rule
in `safety` and a lock that never updates both fail the TLC replay and the
three lock traces; C1 without the consecutive-view guard fails both C1
negatives; C1 committing only the tip fails the height-order and waiting
traces; no halt on a conflicting commit and halting on duplicate QCs with other
signers each fail their H1 trace.

### M2 exit gate

| Exit criterion (implementation plan) | Evidence |
| --- | --- |
| Identical traces give identical effects | `consensus/reducer::identical_inputs_give_identical_effects`; `pacemaker/determinism`; `consensus/generated` |
| Healthy fixtures commit | `consensus/reducer::a_healthy_network_commits_one_chain_without_view_changes` |
| Duplicate/reordered events cannot double-vote or double-apply | `consensus/reducer::duplicated_and_reordered_delivery_never_double_votes_or_double_applies`, `duplicate_inputs_neither_vote_nor_apply_twice`, `finality_acknowledged_out_of_order_waits_for_the_earlier_batch`; `safety/crash_model` |
| Missing ancestry blocks acceptance | `consensus/reducer::missing_ancestry_blocks_the_vote_until_fetched`; `consensus/traces::a_commit_waits_for_missing_ancestors_and_fires_when_they_arrive`; `consensus/tree` |
| Modeled crashes at every signing boundary preserve safety | `consensus/reducer::a_crash_at_every_signing_boundary_stays_safe_and_recovers`; `safety/recovery::every_boundary_of_a_vote_survives_a_crash_without_conflict`, `every_boundary_of_a_proposal_survives_a_crash_without_equivocation`; `safety/crash_model` |
| Protocol traces (E2.5) | `consensus/traces`, including the TLC `nolock.cfg` replay |

## M3 coverage

### Simulator core (E3.1)

`sagittarius-sim` implements the scheduler, randomness, and trace parts of the
simulator contract below. Network faults, Byzantine actors, and the executor
arrive with E3.2 to E3.4.

| Property | Tests |
| --- | --- |
| Events run in `(virtual_time, insertion_sequence)` order; nothing is scheduled in the past | `scheduler::orders_by_time_then_insertion`, `never_schedules_into_the_past_and_stops_at_the_horizon`; `core::messages_arrive_in_time_order_and_cancelled_timers_never_fire` |
| Randomness is the reference `xoshiro256**`/`SplitMix64` stream (D-56) | `rng::matches_the_reference_implementation` (vectors from the C reference), `bounded_draws_stay_in_range_and_cover_it`, `forks_are_independent_and_reproducible` |
| Same seed, same trace; a difference is located to its first event (D-51) | `trace::equal_inputs_give_equal_chains_and_any_change_is_located`, `length_prefixes_keep_fields_apart`; `core::the_same_seed_replays_the_same_trace_and_another_seed_diverges`; `consensus::a_changed_schedule_is_located_to_its_first_event` |
| A crash drops volatile state and pending timers; messages to a down node are lost | `core::a_crash_drops_volatile_state_and_pending_local_events`; `consensus::a_node_crashed_and_restarted_rejoins_without_violations` |
| Event budget and lossy or duplicating networks | `core::the_event_budget_stops_a_run`, `networks_that_lose_or_duplicate_are_honored` |
| The real reducer commits on a healthy weighted cluster with no fork or double-sign | `consensus::a_healthy_cluster_commits_and_replays_exactly` |
| Fixtures replay to their expectation and pinned trace head | `fixture::round_trips_and_rejects_malformed_text`; `consensus::regression_fixtures_replay` (`regressions/*.fixture`) |

CI also builds the core with `--no-default-features`, which proves it compiles
without the consensus crates (D-48).

### Network, journal, and store mocks (E3.2)

| Property | Tests |
| --- | --- |
| Phases parse, print, and validate; unlisted nodes form one partition group; GST is the end of the last phase (D-59) | `network::phases_round_trip_through_text`, `partitions_group_the_unlisted_nodes_together`, `gst_is_the_end_of_the_last_phase`, `routes_follow_the_active_phase` |
| Partitions block traffic; loss, duplication, and reordering happen before GST; after GST each message arrives once within δ (D-50) | `core::a_partition_blocks_traffic_until_it_heals_and_then_delta_holds` |
| A flood fills only the flooder's lane; an honest overflow after GST is a violation (D-58) | `core::a_flood_fills_only_the_flooders_lane`; `mocks::an_overflow_after_gst_is_a_violation` |
| Full transaction queues reject and count per client; FIFO reaping within limits | `queue::rejects_when_full_and_reaps_in_order_within_limits`; `mocks::a_full_queue_rejects_submissions_and_counts_them_per_client` |
| External events reach only running nodes | `core::external_events_reach_only_running_nodes` |
| Clients produce valid, stale, gapped, and invalid transactions in the configured shares; committed entries decode and include both signature outcomes (D-53); with a real mempool, each submitted transaction commits once | `mocks::client_kinds_follow_the_configured_shares`, `mocks::clients_drive_every_receipt_kind_and_roots_agree` (every receipt kind, applied and bad signature among them; every committed entry decodes); `node/tests/mempool::submitted_transactions_commit_once_on_every_node` (M4) |
| A split with no quorum commits nothing; progress resumes after GST; an isolated minority catches up | `mocks::a_split_without_quorum_stalls_and_progress_resumes_after_gst`, `an_isolated_minority_catches_up_after_the_partition_heals` |
| Journal faults before and after the write stop signing until restart, with no double-signing (D-57) | `mocks::journal_faults_stop_signing_until_restart_and_never_double_sign` |
| A crash at each of 60 consecutive milliseconds around commits keeps store and ledger consistent; finalized blocks the ledger missed are replayed (D-57) | `mocks::crashes_at_every_finality_boundary_keep_store_and_ledger_consistent` |
| Fault timelines with clients replay exactly; fixtures report GST and refuse δ above Δ | `mocks::fault_timelines_replay_exactly`, `network_fixtures_report_gst_and_reject_a_delta_above_the_genesis_bound`; `consensus::regression_fixtures_replay` (`split-heals-with-clients.fixture`) |

Negative controls: removing the lane bound fails the flood test; ignoring
partitions fails the routing test; skipping the store replay fails the crash
sweep; acknowledging finality without writing the store fails the
crash-and-restart test.

### Toy executor (E3.4)

| Property | Tests |
| --- | --- |
| Each rule yields its receipt, in payload order: applied, stale (including duplicates), gapped, bad signature, malformed entry, and a signed in-sequence transaction with a malformed body (nonce advances); keys are per sender (D-52, D-61) | `execution/executor::each_rule_yields_its_receipt_in_payload_order` |
| The cursor replays the last block idempotently, refuses gaps and old blocks, and treats a different block at the applied height as fatal | `execution/executor::the_cursor_replays_idempotently_and_refuses_conflicts_and_gaps` |
| The root commits to height, block ID, and the multiset of entries and nonces (LtHash16, D-99), per the documented layout | `execution/executor::the_root_commits_to_height_block_and_the_multiset_of_entries_and_nonces`; golden vectors `exec_*` in `testkit/vectors` (independent Python generator) |
| Execution is deterministic under replay | `execution/executor::execution_is_deterministic_under_replay` (proptest) |
| Bodies and receipts have one encoding; bounds and garbage are rejected without panics | `body::encoding_is_fixed`, `bounds_and_malformed_input_are_rejected`, `decode_inverts_encode`, `arbitrary_bytes_never_panic`; `receipt::receipts_round_trip_and_unknown_tags_fail` |
| In the simulator, every receipt kind occurs, roots agree at every common height, and the reducer learns each result | `mocks::clients_drive_every_receipt_kind_and_roots_agree` |
| Clients rewind after their queued transactions are lost (D-62) | `mocks::clients_resync_after_their_queued_transactions_are_lost`, `client_kinds_follow_the_configured_shares` |

Negative controls: corrupting one node's root fails the receipt test with
`RootMismatch`; disabling the client rewind leaves a client stuck.

### Byzantine actors (E3.3)

All runs use one Byzantine validator of four. Every test asserts the honest
invariants: no fork, no root mismatch, no honest double-sign, no halt, no
forged attribution (D-63), and continued commits.

| Deviation | Tests |
| --- | --- |
| Twins equivocate while partitions move them between honest nodes; the conflicting signatures are caught as evidence | `byzantine::twins_equivocate_and_honest_nodes_stay_safe_and_live` |
| Silence; withheld votes with proposals sent to one peer; withheld new views, timeouts, and sync | `byzantine::a_silent_validator_cannot_stop_progress`, `withheld_votes_and_split_proposals_cost_time_not_safety` |
| Late QC reveal (the leader-wait attack) and delayed votes and timeouts | `byzantine::a_late_qc_reveal_is_absorbed` |
| Replayed old messages | `byzantine::replayed_messages_change_nothing` |
| Bit-flipped messages, decodable and not | `byzantine::corrupted_messages_are_rejected` |
| Votes relabeled with honest validators' IDs | `byzantine::forged_votes_never_count` |
| All of these at once, with Twins, clients, and a lossy start | `byzantine::everything_at_once_with_clients_and_a_lossy_start`; `twins-and-forgery.fixture` |
| Programs parse and print; fixtures declare Twins and programs; honest nodes refuse programs | `byzantine::programs_round_trip_through_text`, `twins_share_a_key_and_mark_it_byzantine`; `byzantine_fixtures_declare_twins_and_programs`, `an_honest_node_cannot_be_given_a_program` |

Negative controls: accepting every signature in the certificate verifier
fails the forgery test with `ForgedAttribution`. Allowing a second vote per
view *and* a second proposal per round in the tree fails the Twins test with
honest `DoubleSign`s. Disabling the vote rule alone passes, because the tree
keeps only one proposal per round, so a second proposal never reaches the vote.

### Committed-range sync (D-60, D-65 to D-68)

| Property | Tests |
| --- | --- |
| Stores keep a commit proof per batch tip, refuse proofs that do not prove the batch, and prune them with the chain (D-65) | `testkit/mocks::store_finalizes_atomically_and_prunes_forks`, `commit_proofs_check_every_link` |
| A proposal more than half a window ahead starts range sync; ranges commit through C1 until the node is back within half a window (D-67) | `consensus/range_sync::a_far_proposal_starts_range_sync_and_ranges_commit_until_caught_up` |
| A range without a valid proof (no QC, a gap, a QC for another block) commits nothing and pauses range sync until a higher proposal; a shorter but fully certified chain still commits | `consensus/range_sync::a_range_without_a_valid_proof_commits_nothing_and_stops` |
| A failed range fetch is retried with a new fetch (another peer); committed-range requests go to storage (D-66, D-68) | `consensus/range_sync::a_failed_range_fetch_is_retried_with_a_new_fetch`, `committed_range_requests_go_to_storage` |
| A node more than two windows behind catches up and replays execution with matching roots | `sim/sync::a_node_hundreds_of_blocks_behind_catches_up_through_ranges` |
| The same while a validator withholds every sync answer and the network loses a fifth of messages | `sim/sync::ranges_survive_peers_that_withhold_sync_and_a_lossy_network` |

Negative controls: without the range-sync trigger the lagging node never
catches up; without the 4Δ fetch timeout, a request to the withholding peer
stalls it.

### Timeouts carry `high_qc` (D-69)

| Property | Tests |
| --- | --- |
| A timeout with a valid higher QC moves a lagging node into the next view; no QC or a forged QC moves nothing | `consensus/reducer::a_timeout_carrying_a_higher_qc_pulls_a_lagging_node_forward` |
| The encoding matches the independent Python vectors (`msg_timeout`) | `testkit/vectors` |
| Honest nodes split across views by a lost or selectively shown QC reunite | `sim/byzantine::everything_at_once_with_clients_and_a_lossy_start`; catalog `lock-split`, `twins-livelessness` |

Negative control: with D-69 disabled, `everything_at_once…` deadlocks in
views 13, 20, and 21 after GST, and `lock-split` never commits again (with or
without the leader wait). With D-69 on and the leader wait disabled, the
catalog still passes: attaching `high_qc` to timeouts also delivers it to the
next leader, so in these schedules D-69 subsumes the wait.

### Scenario matrix and assertions (E3.5)

`scenarios::Monitor` checks, after every event, over honest nodes: one block
per height across all ledgers, equal roots at equal heights, one signed vote
per view and proposal per round, no forged attribution, ledger, store, and
committed tip never regressing, no halt, runtime checks, and after GST no
honest leader's proposal refused for the lock. A run stops at the first
violation, which is reported with its time and event number.

`scenarios::catalog` holds the matrix. Every entry runs with clients sending
every kind of transaction and must reach its height and meet the D-50 bound
`(1 + K) · (cap + 2Δ)` after GST, where GST also waits for every restarting
node. `K` is the number of views for a 10⁻⁹ chance of no three consecutive
honest leaders, from the stake that is honest and up.

| Scenario | Configuration | Faults |
| --- | --- | --- |
| healthy, healthy-seven | 4 and 7 equal | none |
| unequal-stake | 1, 2, 3, 4 | the power-3 validator silent |
| faulty-leader | 4 equal | one silent |
| seven-two-faulty | 7 equal | one silent, one twinned and forging |
| delayed-qc | 4 equal | QC-carrying messages held 300 ms (15Δ) |
| isolated-minority, no-quorum-split, partition-healing | 4 equal | partitions until GST |
| repeated-view-changes | 4 equal | 40% loss until GST |
| lagging-recovery | 1, 10, 10, 10 | the low-stake node down for 7.7 s, then over 128 blocks behind |
| crash-boundaries | 4 equal | each node crashes once, for 1 to 400 ms |
| competing-forks | 4 equal + twin | Twins moved between partitions |
| duplicate-traffic | 4 equal | 50% duplication, one node replaying |
| payload-withholding, lock-split | 4 equal | proposals shown to one node only |
| twins-livelessness | 4 equal + twin | each twin shows proposals to a different node |
| resource-flood | 4 equal | one node sends everything 200 times; lanes of 64 |
| beyond-the-bound (experiment) | 4 equal + 2 twins | two Byzantine of four: it forks |

| Property | Tests |
| --- | --- |
| Every scenario passes, within the liveness bound | `sim/catalog::the_scenario_matrix_passes_and_renders_the_report` |
| Beyond the bound the run forks; the first violation is exact (one millisecond earlier finds none); the minimizer keeps the fork with one partition and two twins | `sim/catalog::beyond_the_bound_forks_and_minimizes`; `regressions/beyond-the-bound-minimized.fixture` |
| A run that cannot progress reports the missed bound | `sim/catalog::a_missed_liveness_bound_is_reported` |
| `K` matches exact counting; the bound scales with the cap | `liveness::k_matches_the_closed_cases_and_grows_as_honesty_falls`, `the_bound_scales_with_the_timer_cap` |
| The minimizer reduces to the fault that matters and is idempotent | `minimize::shrinks_to_the_fault_that_matters`, `halving_keeps_ranges_non_empty` |

### Demo and report (E3.6)

| Property | Tests |
| --- | --- |
| The catalog passes and renders the report; rendering is a pure function of the outcomes | `sim/catalog::the_scenario_matrix_passes_and_renders_the_report` |
| `list`, usage errors (exit 2), unknown scenarios (exit 1) | `sim/cli::list_names_every_scenario`, `bad_usage_exits_with_two` |
| A run saved with its trace replays; a tampered trace fails; a stale report is refused | `sim/cli::a_run_saved_with_its_trace_replays_and_a_stale_report_is_refused` |
| The checked-in report matches the code (debug and release builds give the same report) | CI: `cargo run -p sagittarius-sim --release -- all --check docs/m3-acceptance.md` |

### M3 exit gate

| Exit criterion (implementation plan) | Evidence |
| --- | --- |
| Invariant and property scenarios in this document pass | [M3 acceptance report](m3-acceptance.md): 18 of 18 asserted scenarios; `sim/catalog`; 25-seed sweeps of each |
| Honest commits share one prefix | Checked after every event of every run (`scenarios::Monitor`, D-71) |
| Honest execution roots match at equal committed heights | Checked after every event; `mocks::clients_drive_every_receipt_kind_and_roots_agree` |
| Progress resumes after a modeled GST under explicit delay and scheduling assumptions | The report's *after GST* column, within the D-70 bound; D-50 network model |
| Four equal with one faulty, seven with two faulty, unequal weights within the bound | `faulty-leader`, `seven-two-faulty`, `unequal-stake`, and the rest of the catalog |
| Repeatable demo and saved fault traces | `cargo run -p sagittarius-sim --release -- all`; `crates/sim/regressions/` |

Outside the claimed model, two Byzantine validators of four fork honest
nodes (`beyond-the-bound`); the minimized counterexample is a saved fixture.

## M4 coverage

### Transport (E4.1)

| Property | Tests |
| --- | --- |
| Every message kind round-trips through frames fed one byte at a time; real messages fit their caps | `network/frame::every_kind_round_trips_byte_by_byte_within_its_cap` |
| Empty frames, unknown tags, oversized lengths (from the first five bytes), and undecodable bodies are errors | `network/frame::caps_unknown_tags_and_garbage_are_errors` |
| An identity verifies only for its Noise key and chain; any usable key proves its own ID (D-170) | `network/identity::identities_verify_only_for_their_key_and_chain` |
| Prologue, identity statement, and identity bytes match the independent generator | `testkit/vectors` (`net_prologue`, `net_identity_statement`, `net_identity`) |
| A mesh delivers every message in order with the authenticated sender | `network/transport::a_mesh_delivers_every_message_in_order_from_authenticated_senders` |
| A multi-megabyte proposal crosses many Noise messages | `a_multi_megabyte_proposal_crosses_many_noise_messages` |
| Impostor keys and another chain are refused (exact count); a key outside the set is admitted (D-170) | `impostors_other_chains_and_wrong_dialers_are_refused` |
| A node without an address for a peer is reached by its dial; a follower is admitted but not in the broadcast audience (D-170) | `a_peer_without_an_address_is_reached_by_its_dial` |
| When both dial, one session survives: the lower ID's | `both_dialing_keep_the_lower_ids_session`, `simultaneous_dials_settle_on_one_session`, `network::transport::tests::the_lower_ids_dial_wins_and_newer_dials_replace` |
| The peer table is bounded; an idle dial-in makes room | `the_peer_table_is_bounded` |
| Oversized and garbage frames close the session, which then reconnects | `oversized_and_garbage_frames_close_the_session` |
| Outbound queues outlive sessions and peer restarts; overflow is counted | `queues_outlive_sessions_and_overflow_is_counted` |
| A full inbound lane pauses only its peer | `a_full_lane_pauses_only_its_peer` |
| Sync answers fit under the byte cap (D-76) | `consensus/range_sync::sync_answers_fit_under_the_byte_cap` |

Negative controls: skipping `Identity::verify` fails the impostor test
(refused count 4); reading a peer regardless of its lane fails the lane test.
Keeping the writer half alive after a protocol error left the socket half open,
so the peer never saw the close; the garbage-frame test caught it. The
transport tests run on loopback and were stable across 20 repeated runs.

### Durable storage (E4.2)

| Property | Tests |
| --- | --- |
| CRC-32C matches the standard check values | `storage/crc::standard_check_values` |
| Frame layout; every prefix or zero fill of the last frame is a torn tail; a flip in any earlier frame refuses to open | `storage/journal::frame_layout`, `torn_tails_are_cut_and_corrupt_history_is_refused` |
| Frame and manifest bytes match the independent generator | `testkit/vectors` (`store_journal_frame`, `store_manifest`) |
| Appends survive reopening; a torn tail on a real file is cut | `storage/tests/journal::appends_survive_reopening_and_torn_tails_are_cut` |
| Compaction keeps the last record and its sequence | `compaction_keeps_the_last_record_and_its_sequence` |
| Under 400 seeded power cuts, with compaction, the journal reopens with every acknowledged record and at most the one in flight | `power_cuts_never_lose_an_acknowledged_record` |
| A failed sync or write is final; no retry acknowledges | `a_failed_sync_or_write_stops_the_journal` |
| Bit flips never yield other records; undecodable records refuse to open | `flipped_bits_never_yield_other_records`, `records_that_do_not_decode_refuse_to_open` |
| Anchored validation equals block-by-block validation, must link and end at its anchor, and vouches for signatures below it | `types/block::an_anchored_chain_validates_like_one_block_at_a_time`, `an_anchored_chain_must_link_and_end_at_its_anchor`, `the_anchor_vouches_for_the_certificates_below_it` |
| The `BlockStore` contract of the mock holds across four reopenings | `storage/tests/store::the_store_keeps_the_block_store_contract_across_reopening` |
| A data directory is locked and bound to its chain and format | `a_directory_is_locked_and_bound_to_its_chain` |
| Seeded power cuts keep acknowledged finality; every finalized block reads back exactly | `power_cuts_keep_acknowledged_finality` |
| Bit flips in the database are refused, stop the engine, or are harmless; never other blocks | `flipped_bits_never_yield_other_blocks` |
| A failed sync stops the store | `a_failed_sync_stops_the_store` |
| Killing the process at each of 64 crash points (directory, journal append and compaction, store insert and finality) loses no acknowledged vote or finality, and the restart refuses a conflicting vote in every view it voted in | `storage/tests/crash::kills_at_every_crash_point_lose_no_vote_and_allow_no_conflict` |

Negative controls, each caught: an append without sync (power-cut test); a bad
frame before the end treated as torn, and the forward scan for a good frame
skipped (bit-flip test); the anchor check removed, and quorum unchecked when
vouching (anchored tests); finality committed without durability (store
power-cut test); an open that drops the last acknowledged record, and a tip
not recovered on open (kill test). A flipped bit inside a `redb` page can make
the engine panic, which stops the node; no flip produced different data. The
storage tests were stable across 5 repeated runs.

### Sync and recovery (E4.3)

| Property | Tests |
| --- | --- |
| A range ends at a batch tip followed by its child and QC; `max` counts the child; nothing provable gives an empty answer | `consensus/sync::a_range_ends_at_a_batch_tip_followed_by_its_child` |
| A range too large for the byte cap ends at an earlier tip (D-76) | `consensus/sync::a_range_shrinks_to_an_earlier_tip_under_the_byte_cap` |
| The simulator serves through the shared function with an unchanged M3 report | CI: `all --check docs/m3-acceptance.md` |
| Retries rotate peers; only the asked peer's answer counts, once, before the deadline | `node/fetch::retries_rotate_and_only_the_asked_peer_answers_in_time` |
| Four nodes over loopback, each with its own data directory, commit and finalize one chain | `node/tests/sync::four_nodes_commit_one_chain_and_execute_it` |
| A validator started four sync windows late catches up from genesis by verified committed ranges, executes to the same root, then follows consensus | `a_node_started_late_syncs_from_genesis_by_ranges` |
| A killed validator restarts at no lower a tip, last vote, and lock than it reported, replays its executor, and rejoins | `a_killed_node_restarts_at_its_tip_and_lock` |
| A data directory runs one node; a key outside the set runs as a follower (D-153) | `a_data_directory_runs_one_node` |
| Sync answers from a validator nobody asked are dropped and counted; the others commit | `sync_answers_from_peers_not_asked_are_dropped` |

Negative controls, each caught: answers accepted from any peer (rogue test);
the reducer rooted at genesis instead of the store's tip (restart test);
executor replay skipped (the start-up consistency check refuses the store);
nothing served from storage (the late node never catches up). The node tests
take about 15 s and passed 3 repeated runs.

### Mempool and submission (E4.4)

| Property | Tests |
| --- | --- |
| Admission checks encoding, signature, stale and too-far nonces, taken nonces, per-sender bounds; duplicates are known, not errors | `mempool/tests/mempool::admission_checks_encoding_signature_nonce_window_and_duplicates` |
| Reaping is round-robin and contiguous; gaps wait; a payload continues the chain of the block it extends, so a lost block's transactions are proposed again at once (D-144, which replaced holding them in flight for 8 views) | `reaping_is_round_robin_contiguous_and_follows_the_chain`, `a_run_in_a_lost_proposal_is_reaped_again_not_skipped`; the request names the parent: `consensus/reducer::a_valid_new_view_ends_the_leader_wait_and_invalid_ones_are_ignored` |
| Reaping respects count and byte limits and rotates the starting sender | `reaping_respects_its_limits_and_rotates_between_reaps` |
| A full pool evicts only waiting transactions (the highest nonce of the sender with the most waiting), never ready or in-flight ones; a waiting newcomer evicts nothing (D-110, which replaced the E4.4 rule) | `a_full_pool_evicts_only_transactions_waiting_behind_a_gap` |
| Transactions in a proposal are in flight (reported, never evicted), also when gossip delivers them later | `a_proposal_puts_held_transactions_in_flight` |
| A transaction still waiting behind a gap `waiting_views` after admission expires; ready and in-flight ones do not (D-143) | `a_transaction_waiting_behind_a_gap_expires` |
| Under any operation sequence, with lost blocks: bounds hold; each reap carries, per sender, contiguous nonces starting exactly after its chain; a single eviction takes the D-110 victim; nothing waits past `waiting_views` after a reap | `invariants_hold_under_any_sequence` (proptest) |
| The `Transactions` message round-trips, is capped like a payload, and matches the generator | `types/message::envelope_round_trips_every_variant_and_rejects_unknown_tags`, `network/frame` tests, `testkit/vectors` (`msg_transactions`) |
| 40 transactions submitted over HTTP to one of four nodes are gossiped, committed, and executed exactly once on every node with `applied` receipts; pools drain; one chain | `node/tests/mempool::submitted_transactions_commit_once_on_every_node` |
| The endpoint reports bad hex, bad signatures, too-far and stale nonces, duplicates, unknown IDs, and status; it listens on localhost by default | `the_endpoint_reports_rejections_duplicates_and_unknowns` |

Negative controls, each caught: reaped transactions not held in flight
(mempool tests; replaced by D-144, whose controls are: the old in-flight
rule, ignoring the ancestry, the wrong end of the eviction index, no expiry,
and a full-pool check without the evictable room, each failing one to four
mempool tests); gossip disabled (no node admits from gossip); signature
failures misreported. Without the memory of proposals seen before gossip
arrives, the end-to-end test committed 2 to 12 duplicate transactions per run
(executed as stale), which led to that rule. The end-to-end test passed 15
repeated runs.

### Node binary and operations (E4.5)

| Property | Tests |
| --- | --- |
| Generated keys load; key files are never overwritten | `node/keys::generated_keys_load_and_are_never_overwritten` |
| Key files readable by others, test seeds, and malformed files are refused | `node/keys::loose_permissions_test_seeds_and_junk_are_refused` |
| `node.toml` parses with paths resolved against its directory; unknown fields and bad values are refused | `node/config::a_full_file_parses_and_resolves_paths`, `defaults_and_errors` |
| `keygen`, `genesis`, and `tx` compose; the same validators give the same chain ID and file | `node/tests/cli::keygen_genesis_and_tx_compose` |
| Bad usage exits with 2, runtime errors with 1 | `node/tests/cli::bad_usage_exits_with_two` |
| A single-value flag given twice is bad usage on every command and writes nothing; flags marked `...` still repeat (D-188) | `node/tests/cli::a_repeated_single_value_flag_is_refused` |
| `/metrics` is valid Prometheus text | `node/api::metrics_are_prometheus_text` |
| Four validator processes finalize; 30 transactions commit with `applied` receipts on every node; a validator killed with SIGKILL restarts, replays its store, catches up, and reports every transaction; all four agree on finalized blocks; survivors exit 0 on SIGTERM; the restarted node logged two starts | CI: `scripts/devnet.py` (about 3 s after the build) |

Negative controls, each caught: the commit index not rebuilt on replay (the
restarted node never reports earlier transactions); key permissions unchecked
(key tests). `redb` is pinned to 4.1 because later releases need Rust 1.90 and
CI builds with 1.89 (D-08).

### Performance baseline (E4.6)

| Property | Tests |
| --- | --- |
| Latency samples pair starts with ends, and count only views left by timing out | `node/samples::samples_pair_starts_with_ends_and_count_only_timed_out_views` |
| The load generator's batches are admitted and committed on every node; nodes record inclusion and finality samples; a drain clears them | `node/tests/mempool::the_load_generator_feeds_batches_and_nodes_record_samples` |
| The baseline harness runs end to end | CI: `scripts/bench.py --smoke` |
| Targets (D-96) judged against exact percentiles | [`m4-baseline.md`](m4-baseline.md), from `scripts/bench.py` |

Findings recorded with the first baseline (2-core container, release build),
and what fixed them:

- Throughput saturates near 4,000 tx/s. Offered 8,000 tx/s, the open-loop
  generator's later nonces run past the 64-nonce window and are rejected, which
  leaves gaps that stall those accounts. This is the mempool's back-pressure
  working (D-86), not loss, and not a target.
- One crashed validator of four cut finality by a factor of 50 to 500 and
  timed-out views reached 17 s at p99. Routing votes to two leaders (D-98)
  helped little: every view the down validator led still cost a full timeout.
  Leader reputation (D-102 to D-104) fixed it: the rerun keeps 92% of the
  healthy rate, and the three timed-out views last about 1 s each.
- The toy state root hashed the whole state every block, and restart replayed
  all history: 7,389 blocks took 25 s. The incremental root (D-99) and executor
  checkpoints (D-100) bring a restart at height 19,000 to 3.8 s and the catch-up
  of a 1,054-block gap to 6.9 s; inclusion p99 at 4,000 tx/s fell from 1.4 s to
  0.5 s.

### Baseline fixes (E4.7, E4.8)

| Property | Tests |
| --- | --- |
| A silent validator is replaced as leader once the activity window passes; only its own views before that time out | `consensus/tests/reducer::a_silent_validator_is_replaced_once_the_window_passes` |
| A TC view whose D-13 leader is down is proposed by the backup; no two views in a row time out | `consensus/tests/reducer::a_backup_proposes_when_the_d13_leader_of_a_tc_view_is_down` (fails with the backup disabled) |
| The sample among a subset equals D-13 over everyone and respects the mask; Rust matches the Python generator | `crypto/leader::leader_among_everyone_is_the_d13_leader_and_respects_the_mask`; vectors `leader_among_*` |
| Activity window and at-risk validators | `consensus/reputation::activity_window_and_risk` |
| One validator down keeps at least half the healthy rate (D-101) | sim `crashed-validator` and the catalog test (82%; 18% with reputation disabled) |
| A slow low-stake honest validator keeps its D-13 views; also against a Byzantine QC builder | sim `slow-validator`, `dropped-votes` (`slow-validator` fails without the at-risk wait) |
| The incremental root equals the root recomputed from the contents; the root commits to height, block and the multiset | `execution/tests/executor` (proptest and an independent BLAKE3 recomputation); vectors `exec_state_root*` |
| A snapshot restores to the same state and roots; tampered, truncated, misplaced snapshots are refused | `execution/tests/executor::a_restored_snapshot_continues_with_the_same_roots_and_bad_ones_are_refused` |
| Snapshots are stored at finalized heights only, newest two kept, across reopening | `storage/tests/store::snapshots_are_kept_newest_first_at_finalized_heights` |
| A restart resumes from the newest valid checkpoint and matches replay from genesis; a corrupt snapshot falls back to the older one | `node/tests/checkpoint::a_restart_resumes_from_the_newest_valid_checkpoint` |

### Throughput and overload (E4.9)

| Property | Tests |
| --- | --- |
| The verifier memory answers exactly as the plain verifier (ZIP-215 since E5.6), remembers only successes, is shared by clones, and forgets the oldest first | `crypto/cache::same_answers_as_the_plain_verifier_and_only_successes_are_remembered`, `crypto/cache::the_oldest_entries_are_forgotten_first` |
| Each node checks each transaction's signature once | node metrics `sagittarius_signature_checks_total` and `..._cache_hits_total` (about 1 check and 2.75 hits per transaction under load) |
| A full pool evicts only waiting transactions; a waiting newcomer evicts nothing; in-flight ones stay | `mempool/tests/mempool::a_full_pool_evicts_only_transactions_waiting_behind_a_gap` |
| Admission never evicts a ready transaction, under any sequence | `mempool/tests/mempool::invariants_hold_under_any_sequence` (proptest) |
| Throughput target per core, and recovery after an overload step | [`m4-baseline.md`](m4-baseline.md), from `scripts/bench.py` |

Findings (2-core container): one Ed25519 check costs about 50 µs, so at 8,000 tx/s
with four validators the unavoidable single check per node is about 1.6 cores. After
the changes the 4,000 tx/s step passes at about 1.7 cores; an 8,000 tx/s step commits
at 2,000 to 5,000 tx/s depending on the run, and the step at half the sustained rate
that follows it passes. Restart takes 3.4 to 5.4 s at about 12,000 to 15,000 blocks
with several hundred thousand state entries, which leaves the catch-up target (6.9 to
9.7 s) with little margin: restoring a snapshot rehashes every entry (D-100).

## M5 coverage

### Matching engine (E5.2)

| Property | Tests |
| --- | --- |
| Each rule of `orderbook.md` on hand-checked numbers: settlement and fees for both taker sides, price-time priority, phases (post-only before takers, cancels first), self-trade, match limit, caps, rejections that change nothing, mint and transfer, snapshot round trip and refusal of non-canonical bytes, one encoding per body | `orderbook/tests/engine` |
| Engine and a naive model agree on every result and the canonical state for random blocks; invariants (conservation, exact locks, open counts, depth, uncrossed book) and the accumulator hold after every block; snapshots restore exactly | `orderbook/tests/model::engine_and_naive_model_agree` (proptest, 256 cases; every result kind occurs) |
| Encodings, state elements, accumulator and a block worked by hand match the independent Python generator | `orderbook/tests/vectors`, `tools/vectors/gen.py --check` |
| At least 100,000 actions per second on one core against a 10,000-order book (D-122) | `cargo test -p sagittarius-orderbook --release --test throughput -- --ignored --nocapture` |

Negative controls: rounding fees down, running takers before post-only orders,
ranking bids lowest first, and ignoring the match limit each make the model test
fail. Measured on the 2-core container: about 360,000 actions per second with
about 26,000 fills in 200,000 actions, the accumulator commit included.

### Executor integration (E5.3)

| Property | Tests |
| --- | --- |
| A version 1 genesis carries the application; the chain ID covers it; an exchange needs version 1 and a valid exchange | `config` unit tests `an_exchange_genesis_is_version_1_and_round_trips`, `an_exchange_needs_version_1_and_a_valid_exchange` |
| D-61 admission, applied receipts with every action, the cursor, conflicts, and snapshot restore continuing exactly like replay | `orderbook/tests/executor` |
| The genesis, chain ID and receipt bytes match the independent generator | `orderbook/tests/vectors` (`ob_genesis_config_v1`, `ob_chain_id_v1`, `ob_receipt_applied`) |
| Orders over HTTP match once; every node reports the same JSON receipt; a restart restores a checkpoint; every store replays to the same root and book | `node/tests/exchange` |
| `genesis --app exchange` funds keys and load accounts; `tx` writes order bodies only on an exchange | `node/tests/cli::an_exchange_genesis_and_order_transactions` |
| The load generator trades: takers pay fees, the book stays bounded | `node/tests/mempool::the_load_generator_trades_on_the_exchange` |
| Equal state at every node and the engine invariants after every block, under crashes, lagging recovery and a Byzantine leader | `sim/tests/exchange`, catalog scenarios `exchange-*` in [`m3-acceptance.md`](m3-acceptance.md) |
| The devnet and the baseline run the exchange | `scripts/devnet.py`, [`m4-baseline.md`](m4-baseline.md) |

Baseline on the exchange (2-core container): the 4,000 tx/s step passes with
inclusion p99 228 ms and finality p99 67 ms; the 8,000 tx/s step overloads and
the 2,000 tx/s step after it passes; with one validator down, timed-out views
p99 1.25 s; a restart took 5.8 s and catch-up 8.44 s for 1,045 blocks, a thin
margin because a node rebuilds the genesis book and rehashes the snapshot.

### State certificates and checkpoint sync (E5.4)

| Property | Tests |
| --- | --- |
| Votes assemble into a certificate that verifies; tampered roots, other claims, uncertified heights, and consensus-vote signatures are refused | `types` unit tests `state_cert::tests` |
| A quorum forms once; a second vote from one validator does not count; an own root that differs from a certificate, before or after it forms, is divergence; far-ahead votes are not kept | `consensus/tests/certify` |
| Statement, digest, vote, certificate and the three new messages match the independent generator | `testkit/tests/vectors` |
| Every frame kind, including the new ones, round-trips within its cap | `network` frame tests |
| Certificates are stored; a certified checkpoint replaces the finalized history, reopens, and the chain continues on it; stale ranges are refused | `storage/tests/store::a_certified_checkpoint_becomes_the_new_finalized_base` |
| An offer is refused for a snapshot that does not restore, a forged claim, a missing certified block, a missing child QC, or too little history | `node` unit test `checkpoint_sync::tests` |
| Every node stores the same certificate, which is the root every store replays to; `GET /certificate/{height}` | `node/tests/certify::every_node_stores_the_same_certificates_of_its_own_roots` |
| A validator 170 blocks behind restarts from a peer's certified checkpoint, replays under 64 blocks, keeps certifying, and ends with the same book | `node/tests/certify::a_validator_far_behind_restarts_from_a_certified_checkpoint` |
| Under crashes, lagging recovery and a Byzantine leader, nodes' certificates agree with each other and with each node's own roots | `sim/tests/exchange`, catalog `exchange-*` |
| The devnet's four nodes hold one certificate at a common height | `scripts/devnet.py` |

With certificates on, the baseline still meets every target on the 2-core
container: 3,956 tx/s, inclusion p99 222 ms, finality p99 69 ms, timed-out views
p99 1.25 s with one validator down, and catch-up of 1,024 blocks in 7.85 s (that
gap is below the 1,000-block checkpoint sync threshold's next checkpoint, so it
was range sync).

### Reads (E5.5)

| Property | Tests |
| --- | --- |
| An account's resting orders (paged) and balances match the naive model after every random block; the owner index is part of `Exchange::audit` | `orderbook/tests/model::engine_and_naive_model_agree` |
| Fills are recorded by market and account with chain-position cursors, self-trade cancels skipped, history bounded, a stale cursor flagged | `orderbook` unit tests `trades::tests` |
| Markets, book depth, an account's balances, nonce, orders (with paging) and fills, an order by ID, and trades polled by cursor, from a node that took no part; every node returns the same fills; a restart rebuilds them; bad parameters are 400; unknown markets and filled orders 404 | `node/tests/reads::reads_show_the_book_accounts_and_trades` |
| A key-value chain answers 404 to order-book reads | `node/tests/reads::a_key_value_chain_has_no_order_book` |

Recording fills costs a second decode of each transaction and receipt after a
block executes; the baseline still meets every target (3,958 tx/s, inclusion
p99 239 ms, finality p99 80 ms, catch-up of 1,117 blocks in 7.99 s), and the
engine alone runs about 430,000 actions per second with the owner index.

### Signatures (E5.6)

| Property | Tests |
| --- | --- |
| Small-order and non-canonical `R` encodings with `s = k·a` are valid under ZIP-215 (all refused by the old strict rule); a non-canonical `s` is refused | `crypto/tests/zip215::small_order_and_non_canonical_r_are_valid_under_zip215`, `a_non_canonical_s_is_refused` |
| Small-order keys are refused although ZIP-215 alone would accept their signatures | `crypto/tests/zip215::small_order_keys_are_refused_although_zip215_would_accept_them` |
| Batches answer exactly as single checks, across chunk boundaries, for valid, forged, cross-domain, ZIP-215-only, small-order-key and off-curve cases; the reference library agrees with every single answer; the cache remembers batch successes and counts fallbacks | `crypto/tests/zip215::batches_answer_exactly_as_single_checks` |
| An all-valid batch passes its equation in every chunk; one bad signature among them is found alone | `crypto/tests/zip215::an_all_valid_batch_passes_its_equation_and_one_bad_signature_is_found` |
| Rust single and batch verdicts match an independent Python ZIP-215 verifier on 72 cases (24 with non-canonical key encodings; since the E5.6 audit, keys with a small-order component: a signature under `P + T` valid, `P`'s own signature refused under it) | `crypto/tests/zip215::rust_matches_the_independent_python_verdicts` over `crypto/tests/vectors/zip215.txt` (`tools/vectors/gen.py --check`) |
| A certificate's signatures are checked as one batch; a bad one is named by the lowest signer index, as single checks name it | `crypto/tests/validator_set::certificates_check_their_signatures_as_a_batch` |
| Batched payload entries answer as decode-then-verify, entry by entry | `types/transaction::batched_entries_answer_as_decode_then_verify` |
| Two bad signatures whose errors cancel under equal coefficients (`s + 1`, `s - 1`) are both refused, in one chunk and across two (E5.6 audit) | `crypto/tests/zip215::errors_that_cancel_under_equal_coefficients_are_still_caught` |
| Signatures tuned to the coefficients a chunk had before they were chosen (the weighted sum unchanged under them) are refused: the coefficients cover every key, digest and signature (D-140, E5.6 audit) | `crypto::batch::tests::signatures_tuned_to_earlier_coefficients_do_not_pass` |
| In a chunk with no other bad signature, so no fallback hides it, a non-canonical `s` is refused although `s + L` satisfies the equation (E5.6 audit) | `crypto/tests/zip215::a_non_canonical_s_is_refused_in_an_otherwise_valid_batch` |
| `/tx` reports the copy of a transaction that took effect, else the first correctly signed one; a later stale copy does not replace `applied`, and a copy with a bad signature is never indexed (D-148) | `node::runtime::tests::the_index_keeps_the_copy_that_took_effect_and_ignores_bad_signatures` |
| A proposal's transactions cost no signature checks unless the tree accepts the block; gossip with a transaction that does not verify is dropped whole and mutes its peer, whose valid gossip is then dropped unchecked (D-146) | `node/tests/gossip::junk_proposals_cost_no_signature_checks_and_faulty_gossip_mutes_its_peer` (20 junk proposals of 2,000 entries: 40,000 checks before, none now), `node::preverify::tests::a_muted_peer_is_ignored_for_a_minute_and_others_are_not` |

Audit (2026-11-10). The batch equation is the cofactored sum of the single equations,
so every valid batch passes; an invalid one passes only if `Σ z_i [8]E_i = 0` for the
nonzero prime-order errors `[8]E_i`, which for coefficients fixed by every signature
in the chunk takes about 2^128 tries; one coefficient per key only regroups the sum.
Ten deliberate defects, each now caught: equal coefficients, coefficients not bound to
the signatures, a non-canonical `s` accepted by the batch (these three survived
before the audit's tests), no cofactor, a per-key coefficient overwritten, `k` over a
re-encoded `R`, a failed chunk trusted, failures remembered by the cache, a cache
entry without the signature, no small-order key check. Worst case cost: one bad
signature in every chunk costs about 1.5 times single checks (D-147).

Findings (2-core container): a batch costs about 23 µs per signature against 53 µs for
a single check (`crypto/tests/zip215::batch_speed`, ignored, run by hand). The 8,000
tx/s step now passes (7,827 to 8,014 tx/s over two runs). The step after the new
16,000 tx/s overload step failed its inclusion target (p99 2.8 to 3.5 s): after the
overload every pool held 10,000 transactions waiting behind nonce gaps that never
fill, nothing expired them, and every admission scanned them to choose a victim
(about 120 µs per admission against 57 µs). With D-143 it passes (p99 213 ms, one
run; [`m4-baseline.md`](m4-baseline.md)); the overload step itself committed 1,044
tx/s, which D-109 does not judge. The other two findings: D-144 (reaping follows the
chain) and D-145 (`/tx` after a checkpoint restore; the devnet checks a restarted
node only above its checkpoint, a failure reproduced by holding the run at heights
960 and 1,010).

### M5 exit gate

Reviewed 2026-11-10 against the exit gate of the [implementation plan](implementation-plan.md#m5--order-book-core-specification-and-integration),
test by test, with the recorded negative controls re-run.

| Exit criterion (implementation plan) | Evidence |
| --- | --- |
| Replay equivalence: replaying finalized history reconstructs the same book and balances | The state root commits to every nonce, balance, supply and resting order (`orderbook::element`), and the root every live node signed is the root a fresh replay of a store reaches: `node/tests/certify::every_node_stores_the_same_certificates_of_its_own_roots`. A restored snapshot continues exactly like replay, and bad snapshots are refused: `orderbook/tests/executor::restoring_a_snapshot_continues_exactly_like_replay`. Every store replays to the same root and book after a restart from a checkpoint: `node/tests/exchange::orders_match_once_and_every_node_holds_the_same_book`; after a certified checkpoint sync: `node/tests/certify::a_validator_far_behind_restarts_from_a_certified_checkpoint`. Every node crashes and replays its journal and store, with roots equal to the others' at every event: catalog `exchange-crashes`. |
| Balance and asset conservation under the explicit fee rules | `Exchange::audit` (every asset's balances and locks add up to its supply; locks equal what resting orders hold) after every block of `orderbook/tests/model::engine_and_naive_model_agree`, whose naive model computes fees itself (`ceil(amount × bps / 10,000)` in `u128`, credited to the fee account) and tracks supply from genesis and mints; `orderbook/tests/engine::transfers_and_the_faucet_conserve_supply`, `a_taker_fills_at_the_resting_price_pays_fees_and_rests_the_rest`, `an_ask_taker_pays_the_fee_in_quote_and_the_maker_in_base`; the audit on every replayed book (`sim/tests/exchange`, `node/tests/exchange`) and inside every snapshot restore and checkpoint offer (`Exchange::from_bytes`). |
| Deterministic matching | The model test (results and canonical state byte-equal to a naive model over 256 random block sequences); price-time priority, phases, self-trade and the match limit in `orderbook/tests/engine`; a block worked by the independent Python generator (`orderbook/tests/vectors`). No hash maps, floats, clocks or randomness in `sagittarius-orderbook` or `sagittarius-execution` (checked by the core-dependency rule and by review). |
| Rejection behavior | Every reason, with the state byte-equal afterwards: `orderbook/tests/engine::rejected_actions_change_nothing`, `caps_limit_resting_orders_but_not_ioc` (`TooManyOrders`, `BookFull`), golden `ob_result_reasons`; D-61 receipts: `orderbook/tests/executor::admission_follows_d61_and_applied_receipts_carry_every_action`. |
| Agreement across nodes | `sim/tests/exchange` and the four `exchange-*` scenarios (healthy, crashes, lagging, Byzantine leader: equal roots at every event, certificates agree); `node/tests/exchange`, `node/tests/certify`, `node/tests/reads::reads_show_the_book_accounts_and_trades` (every node returns the same fills); the devnet's four processes hold one state certificate (`scripts/devnet.py`). |
| Consensus tests pass without depending on matching internals | `sagittarius-consensus` depends only on types, safety and pacemaker, and its tests carry opaque payloads; the simulator's catalog runs both applications, and the M3 report is up to date (`sagittarius-sim all --check`). |
| Full TLC set at every milestone gate (rule of 2026-11-10) | All seven configurations as expected on the 2-core container, each run alone: `equal` 68,630,251 distinct states in 1 h 50 min, `weighted` 26,956,095 in 30 min 58 s, `heavy` 10,965,672 in 15 min 37 s, all pass; `nolock`, `broken`, `witness_commit` and `witness_fork` report their violations. |

Negative controls re-run at the gate, each caught by the tests named: fees rounded
down (the model test and two engine tests); takers before post-only orders (the
model, the engine and the golden vectors); bids ranked lowest first (the model
test); the match limit ignored (the model and engine tests); and four new ones:
the maker fee never reaching the fee account, a mint that leaves the supply
unchanged, a snapshot restore that drops nonces, and a filled maker order left
out of the incremental root (each caught by between two and ten tests), plus a
bid taker not refunded the price improvement (six tests). The engine runs about
401,000 actions per second on one core against a 10,000-order book (D-122:
100,000), and the [baseline](m4-baseline.md) meets every target.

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
| Devnet | `scripts/devnet.py`: from version 2 (since E8.7 the exchange's default is version 3, D-207) a fifth process follows; `set-change propose`, `sign` by all four and `submit` move it in and v3 out while the client trades; every node reports the new set, the fifth proposes, v3 follows, and 10 more transactions commit on all five. Version 1 runs the earlier checks unchanged. |
| Version 2 by default (D-174; superseded by D-207 in E8.7) | `node/tests/cli::an_exchange_genesis_and_order_transactions` (versions 2 and 1 on request). The [baseline](m4-baseline.md), rerun at 1,000-block epochs, met every target; since E8.7 the defaults are D-207's (see "Exit gate (E8.7)"). |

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

### Hardening (2026-11-23)

The findings left open at the M6 gate, closed before the web track (W1).

| Finding | Fix and tests |
| --- | --- |
| No node-level test of a node whose own state root differs from a certificate (D-127) | `node/tests/followers::a_node_whose_root_differs_from_a_certificate_stops`: a relay replaces every certificate in the committed ranges a follower pulls with one the genesis validators sign over another root; the follower executes the same blocks, stops with "differs from its certificate", and its last status says `halted`, while the validators carry on. No test hook in the runtime. |
| A node that stopped on an error kept publishing the status from before (found by the test above: `halted` was set but never seen) | The runtime publishes its status once more when it stops on an error. |
| The benchmark passed "timed-out views p99, one validator down" with no sample: leader reputation (D-102) steered every view away from the killed validator | D-190: `/status` names `next_leader`, the next view's on-track proposer; `scripts/bench.py` freezes the victim while the others name it, three times, so those views must time out, and a row with no sample reads "not measured" and fails. `node/tests/leader::the_status_names_the_next_views_on_track_proposer` (with one validator down, the named proposer is the proposer of every finalized block entered on track); `scripts/bench.py --smoke` in CI runs one probe; the [baseline](m4-baseline.md) was rerun. |
| A node more than 1,024 epochs behind waited out each peer's oversized checkpoint offer, which it could not decode (D-171) | Peers skip a checkpoint beyond the link cap and offer an older one within reach, or none at once; the asker syncs by range. `node::checkpoint_sync::tests::a_checkpoint_beyond_the_link_cap_is_not_offered` (one link within a cap of one, none beyond a cap of zero, an asker in the checkpoint's epoch needs none, and the node's cap is D-171's). |

Mutants, each caught: the divergence ignored, the final status not published, the next
view's proposer computed for the current view, from any block of the tree, or from the
previous view's block, or not recomputed when the view changes, the link cap off by one
either way, and the node's own cap replaced by zero. The baseline was rerun twice: the
first run, with `next_leader` recomputed on every turn of the node's loop, failed the
8,000 tx/s step (3,022 tx/s committed); with it computed once per view the step passes
(7,825 tx/s) and every target is met. Two runs on a shared two-core host cannot tell that
cost from noise; the per-view computation stays either way. Three of six probes caught
the window before the frozen validator would have proposed.

## W1 coverage

### TypeScript SDK (W1.2)

| Requirement | Evidence |
| --- | --- |
| The SDK signs, identifies and encodes exactly what the node does (D-192) | `web/sdk/test/vectors.test.ts`: the 28 client entries of `v0.txt`, `v2.txt` and `orderbook.txt` rebuilt from `gen.py`'s inputs and decoded back (chain IDs, contexts, the signed transaction, its ID, account and version 2 payload entry, receipts of every kind, assets, the market, a body with every action, results with every reason, the scenario block's results and receipt); a signature refused under another context, nonce, body or bit; trailing bytes, unknown tags and lists over their bound refused. |
| No vector goes unnoticed | The same file lists the other 97 entries with the reason a client does not need them; an entry in neither list, or a listed one that no longer exists, fails it. |
| Run on every pull request | `.github/workflows/web.yml` (D-191), a required check. |

Mutants of the SDK, each caught: the three domain strings, little-endian u16 and u64, a
`Bytes` without its length, trailing bytes and oversized lists accepted, a transaction
preimage without its context, a version 2 entry without its tag, the side and time-in-force
orders, a transfer tagged as a mint, two reasons swapped, the fees and the order ID's fields
reordered, more than 16 actions encoded, a stale receipt read as gapped, and any signature
accepted.

### The app's proxy and the SDK's client (W1.3)

| Requirement | Evidence |
| --- | --- |
| The browser reaches only the allowlist, and nothing can point the proxy elsewhere (D-180) | `web/app/lib/node-proxy.test.ts`: every allowed read and the submission forwarded with their checked query (since E8.4 also the proof routes, epoch links and `?commitment=`, D-205); 13 other paths (the node's `/txs`, `/set-change`, `/validators`, `/samples`, `/metrics`, malformed IDs and numbers, an encoded `../`) and 6 bad queries refused before the node; another method 405; no request header forwarded. |
| Its limits hold | The same file: per client and in total, reads and submissions counted apart, `Retry-After`, bodies over the limit whole or streamed, non-JSON bodies, an answer over the limit, a slow node, no node. |
| The client reads exactly (D-193) | `web/sdk/test/client.test.ts`: integers beyond 2^53 exact, malformed JSON refused, contexts from the version 0, 1 and 2 genesis vectors, every call against answers shaped as the node writes them, receipts from their bytes, errors and wrong shapes refused. |
| It works against a node | `web/app/scripts/devnet-smoke.ts` on a devnet (2026-11-23), in process and through `next start`: status, markets, book and account read; an ask signed, submitted, committed, found resting and cancelled; `/metrics` refused. |

Mutants of the proxy and client, each caught: a path outside the table admitted, a
repeated or unchecked query parameter, the first route regardless of method, the total
or per-client bucket dropped, no wait computed, the body or answer cap off, request
headers forwarded, a timeout reported as unreachable, an unanchored account pattern,
unbounded numbers, integers parsed through doubles, trailing JSON accepted, a receipt
not read from its bytes, a 400 treated as absent, u32 fields unbounded, and a fixed
genesis version. A declared-length check before reading the body survived as
equivalent to the streamed cap and was removed.

### Market screens (W1.4)

| Requirement | Evidence |
| --- | --- |
| Polling per D-182, and the tape follows the cursor | `web/app/lib/market-data.test.ts`: 500 ms, no refetch in a hidden tab; pages merged newest first without repeats, bounded, following `next`, keeping a gap the node reports. |
| Candles, top of book and depth from the node's data | The same file: open, high, low, close and volume per interval, self-trade cancels and untimed fills left out; spread and cumulative depth; how far certified trails (D-131). |
| Prices and sizes shown exactly (D-194) | `web/sdk/test/units.test.ts`: the vector market's prices (65,000.00 USDC per BTC) and sizes (0.0002 BTC), amounts up to 2^64 - 1, half-up rounding past a tick's precision, an unknown asset refused. |
| The screens work against a node | Screenshots of `/` and `/markets/0`, light, dark and 390 px wide, and of an unknown market, against a devnet with `web/app/scripts/devnet-activity.ts` trading (2026-11-23), with no console errors; the chart and the tape show the same local times. |

### Keys, faucet and order entry (W1.5)

| Requirement | Evidence |
| --- | --- |
| An exported key opens with its passphrase and nothing else (D-181) | `web/sdk/test/keyfile.test.ts`: round trip; 600,000 iterations by default; a wrong passphrase, a relabelled public key, an edited ciphertext, too few iterations and another format refused; a file built by hand that opens but holds another key than it names refused; passphrases under 8 characters refused. |
| The faucet mints within its limits and its key stays on the server | `web/app/lib/faucet.test.ts`, against a stand-in node: the amounts in whole units, the faucet's signature and nonce, three concurrent requests served with one nonce read and consecutive nonces, a refusal retried once after re-reading the nonce, a failed mint freeing the account, the limits per account, per address and in total with `Retry-After`, malformed accounts refused. `web/app/scripts/check-bundle.ts` in CI: no faucet marker under `.next/static`, both present in the server build; a client component made to import the faucet builds, and this check fails it. |
| Transactions are pipelined, and only those that did not run are resent (D-195) | `web/sdk/test/sequencer.test.ts`: nothing before the nonce is known; consecutive nonces; `gapped`, `stale` and refusals wait until nothing is in flight, then are re-signed first and in order, with their old nonce and transaction cleared; at most three attempts; `bad-signature` and `malformed` final. |
| Prices and sizes are typed exactly | `web/sdk/test/units.test.ts`: commas allowed, a value off the tick or lot refused with its step, anything else refused as not a number. `web/app/lib/reasons.test.ts`: results and reasons in words. |
| It works in a browser against a node | A Playwright run against a four-validator devnet with `devnet-activity.ts` trading, through `next start` (2026-11-23): create a key, fund it (1 BTC shown), export (600,000 iterations), forget, import with a wrong then the right passphrase (the same account), a resting bid shown in the open orders, three orders pipelined, a post-only order refused with its reason, an IOC buy filled, a cancel; no console errors. |

Mutants of the sequencer, the key file, parsing and the faucet, each caught (29): the
resync condition or its guard loosened, the attempt limit off by one, sending while
resyncing, resends out of order, attempts not counted, a failure not pausing new nonces,
`bad-signature` or `malformed` resent, a re-queued entry keeping its old nonce; the public
key not bound, the iteration floor or passphrase length dropped, the named key not checked,
fewer default iterations; commas, off-tick prices, off-lot sizes and unanchored numbers
accepted; the faucet's nonce not counted, no retry, a stale nonce retried, each limit
dropped or off by one, a failed mint keeping the account's slot, short accounts accepted,
mints not serialized, too many decimals accepted.

### Web end to end, accessibility and components (W1.6)

| Requirement | Evidence |
| --- | --- |
| On the devnet a user creates a key, gets funds, places and cancels orders, and sees fills and balances agree with every node (W1's done-when) | `web/e2e/tests/trade.spec.ts`: two browsers, two keys funded by the faucet; a resting ask taken by an IOC buy; both see the fill on the tape and the maker's order leave its list; every node holds the same fill (maker, taker, size, fees 40 base units and 12,800 quote units) and the same balances, to the unit, which the account pages show; the maker cancels an ask from the browser and no node keeps it. |
| A validator restarting mid-session: the app's own node (D-196) | `web/e2e/tests/restart.spec.ts`: killed with SIGKILL right after an order is sent; the screens say the node is not answering and pass axe while it is down; it is started again, the screens recover, the order ends placed (or settled as below) on every node, the next order goes through, the nonce is 2. Then two of four validators are paused while the node restarts, so it forgets an order: lost after 20 s, an empty transaction fills its nonce, and on resuming either it took the nonce (the order did not run) or the order ran; both outcomes occurred in repeated runs and both are checked on every node; the account trades on. |
| A lost transaction's nonce is filled (D-195, amended) | `web/sdk/test/sequencer.test.ts`: a filler takes the nonce and the order did not run; a stale filler means the order ran; a lost filler is replaced, three times at most; a refused filler is sent again with its nonce, or settled if the node's nonce passed it; a filler keeps its nonce through a resync and others skip it. 9 mutants of the filling, each caught. |
| Every screen passes WCAG 2.0 and 2.1 A and AA (axe) | `web/e2e/tests/a11y.spec.ts`: markets, a market, the account and an unknown market, light and dark, without and with a key, and the order form with sell chosen and an entry refused; `trade.spec.ts` with a book, a tape, a chart and orders, light and dark; `restart.spec.ts` with the node down. The first runs failed four colour pairs (destructive text on its tint, 4.0 and 4.48; the primary button's hover, 3.55; emerald-600 and red-600 prices, 3.67 and 4.13), now 4.7 or more. |
| The keyboard alone is enough | `a11y.spec.ts`: Tab, Enter, typing and the arrow keys create a key, fund it, open the market and place a post-only order. |
| The components behave (D-196) | `web/app/components/trade/order-form.test.tsx`, `my-orders.test.tsx`, `web/app/components/wallet/account-panel.test.tsx`: totals and the taker fee rounded up, exact units sent with side and time in force, every refusal in a sentence with nothing sent, no signing without the chain context; this market's orders, cancel by ID, each sent entry's outcome including fillers; balances in whole units, faucet and import refusals as alerts, forgetting only after a yes. 16 mutants, each caught. |
| The W1.3 smoke test keeps passing | `web/e2e/tests/smoke.spec.ts`: `devnet-smoke.ts` in process and through the app; it signs with the faucet's key, so the trade test after it exercises the faucet's retry on a real node. |
| It runs on every pull request | `.github/workflows/web.yml`, job *web end-to-end and accessibility (W1.6, D-196)*, a required check (`.github/rulesets/main-checks.json`); `scripts/check_adr.py` fails if it is not required or its `RUST_TOOLCHAIN` differs from `rust-toolchain.toml`. |

The whole suite passed three times in a row before the final changes and three times after
them, and the restart test nine times after the fix, the forced loss ending both ways (the
order ran four times, did not run five) (2026-11-24). Faults put into the built app, each caught by the suite: the
node error not shown (restart), a console error on the market page (trade), the faucet
minting 1,000 USDC instead of 100,000 (trade, to the unit), the old destructive colour and
the old up colour (axe); the tape not polled is refused earlier, by the build's type check
of `market-data.test.ts`. The missing redraw was found by the forced loss when the order
ran (two runs in six), not by a planted fault.

### Landing page and brand (W2)

| Requirement | Evidence |
| --- | --- |
| The landing says what Fathom is and shows the devnet live (D-200) | `web/e2e/tests/landing.spec.ts`: title, sections and the devnet note; the finalized height rising, certified at or below it, both within 100 heights of the node's own status; the epoch and the last price; links into the app and to the code; the anchors. `web/app/components/landing/live-strip.test.tsx`: the figures, how far certification trails, no trades yet, the node down with no stale figures; `cursor.test.ts`: the newest trade first, cursors compared as numbers. `trade.spec.ts`: the ticker shows the trade the two browsers made. |
| It works from the keyboard | `landing.spec.ts`: the skip link is the first stop, is shown when focused, and leads into the content; Tab and Enter reach the app. |
| It says so when the node is down | `restart.spec.ts`: with the app's node killed, the landing in a second tab says the devnet is not answering and passes axe. |
| It can move to its own site | `web/app/eslint.config.mjs`: files in `app/(landing)` and `components/landing` may import the SDK, the UI kit and their own folder only; three deliberate imports out of it (the app's queries, the wallet, a relative path) each fail lint. |
| The brand theme meets WCAG 2.1 AA in both themes (D-201) | `a11y.spec.ts`: every screen, landing and markets included, light and dark, with and without a key, each checked to be in the theme scanned; `trade.spec.ts` with real data in both. Deep Ocean & Ice text pairs measure 7.7:1 or more, ice blue under deep ocean text 11.1:1, destructive red on its hover tint 4.8:1; the light theme's labels 6.6:1. |
| A first visit opens dark | `landing.spec.ts`: no stored choice, the page is dark. |

Faults put into the built app, each caught: the landing's call to action leading back to
`/`, the default theme following the system, the live strip polling once, the app's Markets
link going to the landing, and the light theme's labels at `#7D97A1` (axe). In the strip and
its ordering: how far certification trails, figures shown while the node is down, the last
price taken from the oldest trade, buy and sell swapped, oldest first, and cursors compared
as text, each caught by the component tests. The whole suite (12 tests) passed twice after
the last change (2026-11-24).

## M8 coverage

### Commitment version 2 specification (E8.1)

| Requirement | Evidence |
| --- | --- |
| The tree, its keys, leaves, nodes and root are specified and reproducible (D-202) | `crates/orderbook/tests/vectors/commitment_v2.txt`, written by `tools/vectors/gen.py` from `docs/orderbook.md` and checked by `gen.py --check` in CI: the empty root; each element kind's key, path and leaf; the root of a one-element state (its leaf) and of an eleven-element state with two paths sharing 13 bits; the root one block later. |
| Proofs show presence and absence, and nothing else | The same file: a member proof of 3 siblings and one of 14, absence at an empty subtree and at another element's leaf; three proofs the reference refuses (a flipped sibling bit, a changed value, an element off the asked path). The generator refuses to write a proof that does not verify, a tampered one that does, or a root that depends on the order of the elements. |
| The reference is sound beyond the fixed cases | A randomized run of the reference over 60 states of up to 40 elements (2026-11-24): every member proven with its value; flipped and truncated proofs refused; absent keys proven absent, never present; a member never proven absent: 4,619 checks. |
| What a validator signs | `cv2_statement`, its digest and an Ed25519 signature: a protocol version 3 context, commitment byte 2 and the bare tree root (D-202, D-203). |

Deliberate faults in the reference verifier: no root comparison, the sides of a node
swapped, another element taken as present, a leaf hashed without its path, and no bound on
the siblings are each caught by the generator (the bound once the generator checked it).
Dropping the check that an ending element lies on the asked path changes no outcome, since
such an element already fails to reach the root; it stays as an explicit early refusal.
The Rust tree (E8.2) recomputes every entry (below), so the specification now has two
independent readings that agree.

### The tree in execution (E8.2)

| Requirement | Evidence |
| --- | --- |
| The Rust tree is D-202's tree | `orderbook/tests/commitment_v2::rust_matches_the_independent_reference`: all 35 entries of `commitment_v2.txt` recomputed with `StateTree`, `element::key` and the Rust codec, the three bad proofs refused (two `WrongRoot`, one `OffPath`), and the version 2 statement signed. `orderbook/tests/commitment_v2::every_proof_vector_decodes_and_reencodes`. |
| Incremental updates equal the definition | `execution::tree::tests::updates_match_the_definition_and_prove`: random states and blocks of inserts, updates and removals; after each block the root equals D-202's definition from scratch and a fresh build, every one of 256 keys proves what it holds, a changed key's new proof fails against the old root, and proofs round-trip their encoding. `execution::tree::tests::tampered_proofs_fail`, `execution::tree::tests::decoding_refuses_oversized_proofs`, `execution::tree::tests::empty_and_single`. |
| A version survives later blocks | `execution::tree::tests::a_version_survives_later_updates`, `execution::tree::tests::a_change_that_changes_nothing_keeps_the_nodes`; in the model test, the tree kept before each block keeps its root. |
| The engine's tree is the state's | `orderbook/tests/model::engine_and_naive_model_agree`: after every random block the tree equals one built from scratch, its size is the naive model's element count, every element of the model's state proves present with its value, and an account the model never saw proves absent; the restored engine has the same tree. `engine.rs`'s checks after each scenario. |
| Restore rebuilds it | `orderbook/tests/executor::a_restored_executor_rebuilds_the_tree_to_the_same_root_at_every_height`: six random chains of 30 blocks (orders, IOC takers, cancels of the sender's orders, transfers, mints; over 20 fills, 10 cancels and 20 funds moves in all); from each height's snapshot, and from genesis, the restored executor's root equals the uninterrupted run's at every later height. |
| A node killed mid-load recovers the same root | `node/tests/exchange::a_validator_killed_mid_load_rebuilds_the_same_tree`: a validator's task aborted while orders flow (only what storage acknowledged survives), restarted from a checkpoint, executing live blocks after; all four report one `tree_root`, and every store replays, from genesis and from its checkpoint, to that root and to a tree built from scratch. `scripts/devnet.py`: after a SIGKILL and restart, the four processes report one `tree_root`. |
| What it costs | Release builds on the 2-core container, 2026-11-24. `execution/tests/tree_cost.rs`: per changed element, in blocks of 1,000 changes, 2.6 µs at 10,000 elements, 7.4 µs at 100,000 and 14 µs at 1,000,000, against 1.0 to 1.3 µs for the accumulator; a full build 11 ms, 144 ms and 1.6 s; about 300 bytes of resident memory per element; median proofs of 14, 18 and 21 siblings. `orderbook/tests/throughput.rs` (D-122): 169,000 to 181,000 actions a second on a 10,000-order book, against 316,000 to 353,000 before (target 100,000). `scripts/bench.py`, three runs on one host on one day: with the tree, every target met (`docs/m4-baseline.md`: 3,911 tx/s sustained, the 4,000 tx/s step passing, the 8,000 step failing, catch-up of 1,091 blocks in 5.9 s); with the tree again, the same steps and a catch-up of 37 s, over its 10 s target; without the tree (the E8.1 commit), the same steps, and v3 never caught up within 300 s. At 4,000 tx/s, p99 inclusion and finality were 278 and 100 ms without the tree, and 730 and 343, then 498 and 210 ms, with it. The 7,825 tx/s of 2026-11-23 was not reached by either build on this day's host. |

Mutants, each caught: a lone leaf not moved up after a removal, a branch's changes sent
to the wrong side, a replaced leaf kept, removals ignored, a proof taking the sibling on
its own side, the verifier skipping the root comparison or calling another element
present, decoding without the sibling bound, a change that changes nothing rebuilding
the nodes (all by the tree's unit tests); the old element put in the tree at commit, and a
restore leaving the tree empty (the model test); `/status` keeping its start-up root (the
node test).

Found on the way: `node/tests/exchange::a_version_2_exchange_reports_block_times` read
node 3's trades after waiting for the commit on node 2, and failed once in a workspace run
with the new node test beside it; it now waits for node 3 to report the commit first.

Not stored, so not crash-tested at storage level: the tree has no crash point of its own.
A process killed in the middle of an update loses it with the rest of memory, which is
what the restore and node tests above cover; the storage crash test
(`storage/tests/crash::kills_at_every_crash_point_lose_no_vote_and_allow_no_conflict`) still
covers the store the restore reads.

### Version 3 certificates (E8.3)

| Requirement | Evidence |
| --- | --- |
| One slot per height and commitment | `consensus/tests/certify::version_3_certifies_each_commitment_separately`: a validator's votes for both commitments are not a conflict, two tree votes from one validator are; each commitment forms its own certificate; an own tree root that differs is divergence while commitment 1 agrees; a version 2 chain refuses a commitment 2 vote, and no chain a third commitment (`UnknownCommitment`). |
| A node whose own tree root differs stops | `node/tests/version3::a_follower_whose_tree_root_differs_from_a_certificate_stops`: a relay replaces every commitment 2 certificate in a follower's committed ranges by a valid one over another root and passes commitment 1's; the follower stops with `halted` and "under commitment 2 differs", and the validators carry on. In the simulator, below. |
| Validators sign, nodes assemble, store and serve both | `node/tests/version3::version_3_certifies_and_serves_both_roots`: four validators certify both roots past height 40; `/certificate/30?commitment=2` on every node verifies, names commitment 1's block and is one claim everywhere; `?commitment=3` is refused; a restarted node keeps both and reports `tree_certified` from its store; the certified tree root is the root a store replays to. |
| Checkpoint sync checks both roots | `node::checkpoint_sync::tests::a_version_3_checkpoint_carries_the_tree_certificate`: refused without the tree certificate, with one for another height, block or commitment, with a root the restored tree lacks, or with bad signatures, and on version 2 with one; the offer round-trips its encoding. `node/tests/version3::a_validator_far_behind_syncs_a_checkpoint_with_both_certificates`: a validator 160 heights behind syncs a checkpoint carrying both certificates, serves both at that height, then certifies its own trees without stopping; its store replays to the others' tree root. |
| Storage | `storage/tests/store::certificates_of_both_commitments_are_kept_newest_and_at_snapshots`, `storage/tests/store::a_certified_checkpoint_becomes_the_new_finalized_base` (the tree certificate replaced with the base), `storage/tests/epochs::epoch_proofs_are_kept_and_a_conflicting_one_is_refused` (a tree certificate at a boundary is not the epoch's proof). |
| The simulator: a root mismatch and a lying validator | `sim/tests/exchange::version_3_certifies_the_tree_root_beside_the_lthash_root` (every node certifies both, each its own root, one block per height); `sim/tests/exchange::a_node_with_a_wrong_tree_root_diverges_under_commitment_2_only` (the only violations are that node's `StateDiverged` under commitment 2; the others certify without it); `sim/tests/exchange::a_validator_that_signs_a_wrong_tree_root_is_outvoted` (`lie-tree`: wrong roots re-signed with its own key never certify, and no honest node diverges); `sim/tests/exchange::the_checker_finds_conflicting_certificates_under_either_commitment`. |
| Genesis and encodings | `config::genesis::tests::rejects_each_class_of_invalid_genesis` (version 3 needs the exchange; version 4 is refused); `testkit/tests/vectors_v3::rust_matches_independent_python_v3_vectors` and `testkit/tests/vectors_v3::every_v3_golden_encoding_is_the_only_encoding_of_its_value`: the version 3 genesis, commitment 2 votes below and at a boundary, the commitment 2 certificate and a snapshot response carrying it, from `build_v3` in `tools/vectors/gen.py`, each the only encoding of its value. |
| Real processes | `scripts/devnet.py` in CI (version 3 is the default since E8.7, D-207): after a SIGKILL and restart and a set change, all four hold one commitment 2 claim at a common height, for commitment 1's block, and both certificates at the boundary name the same next set. |

Mutants, each caught: no commitment check on votes and certificates; version 3
certifying commitment 1 only; one certifier slot per height whatever the commitment
(`consensus/tests/certify`); the node signing the `LtHash16` root as the tree root, a tree
certificate stored as commitment 1's, the API ignoring `?commitment`, a stored tree
certificate not adopted at start, committed ranges carrying no tree certificates, offers
leaving the tree certificate out (`node/tests/version3`); the restored tree, or the tree
certificate's height and block, not compared (the checkpoint check's unit test); an
installed base keeping no tree certificate (`storage/tests/store`); offers decoding a tree
certificate on version 2 (`testkit/tests/vectors_v3`); the simulator's checker ignoring
tree certificates (`sim/tests/exchange`). Two survived the first run, ranges without tree
certificates and the checker, and the follower and checker tests above were written for
them.

Found on the way: E8.2's `node/tests/exchange::a_validator_killed_mid_load_rebuilds_the_same_tree`
killed its validator before the node's first checkpoint once in a workspace run, and
asserted a restore from one; it now waits for the first checkpoint before the kill.

### Proof API (E8.4)

| Requirement | Evidence |
| --- | --- |
| An account's nonce and balances, proven at the newest certified height | `node/tests/proofs::proofs_of_an_account_and_its_orders_verify_from_genesis`: on a version 3 cluster, the answer's commitment 2 certificate verifies under the genesis set and names the answer's height, block and root; the nonce and both balances prove against it, a changed sibling does not, and each proven element and value is what the store replays to at that height; a stranger's nonce and both balances are proven absent. |
| An order by ID, or its absence | The same test: alice's three resting orders, each proven with its owner, side and remaining size as replayed; an order that never was proven absent; an unknown market 404, a malformed order ID or account 400. |
| Proofs answer from a certified version | `node::proofs::tests::versions_keep_the_newest_certified_tree_and_the_pending_above_it` (the newest certified tree only, never going back, a certificate that forms before the height executes leaving the previous version answering (D-206), the pending versions bounded at 100); the end-to-end test restarts one node alone, with no quorum to certify anything new, and it answers from the tree it rebuilt while replaying. |
| Epoch links for clients (D-171, D-198) | `node/tests/proofs::a_client_learns_the_next_set_by_its_link_and_checks_a_later_proof`: across the boundary at 1,000, `/epochs?from=0` holds epoch 0's link; its boundary certificate verifies under the genesis set and names the hash of the next set it carries; a proof certified in epoch 1 verifies under that set and not under genesis's. `node::proofs::tests::epoch_links_come_in_pages` (pages of 16, `next`, a missing link 404, 404 without epochs, no proofs before version 3); `node/tests/proofs::version_2_serves_epoch_links_but_no_proofs`. |
| The app's proxy allows them, checked (D-180) | `web/app/lib/node-proxy.test.ts`: the three routes and `?commitment=2` forwarded; malformed accounts, order IDs, epochs and commitments refused before the node. |
| Keys | `orderbook::element::tests::keys_are_the_elements_identity_prefixes`: the key builders are exactly the prefixes D-202 takes from an element. |

Mutants, each caught: versions never kept, kept versions not noted as certified when a
certificate forms or at start, versions not kept while replaying at start (the
end-to-end tests); older versions kept, versions below the certified height kept, no cap on
pending ones, the kept tree not compared with its certificate, an order looked up in the
first market whatever the market asked, links past the page, no next page, a missing link
skipped (the unit tests); only held balances listed, `locked` read at the wrong offset (the
end-to-end test); the proxy dropping `?commitment` (its test). Two survived the first run
(the tree-against-certificate check and the market), which the second market in
`node::proofs::tests::proofs_check_the_kept_tree_and_take_the_market_asked` now catches.

### Node fixes found by the light client (D-206)

| Requirement | Evidence |
| --- | --- |
| Every node holding a boundary block comes to hold its epoch's link, a joiner too | `node/tests/followers::a_set_change_swaps_a_validator_and_a_follower_at_the_boundary`: after the change of membership every node, the joiner included, serves epoch 0's link at `/epochs` and the boundary certificate at `/certificate/1000`; the joiner, stopped and its boundary certificates and link forgotten (the storage `faults` hook), fetches them again on restart (`link_fetches` > 0). |
| A boundary's certificate is served after retention drops it | `storage/tests/epochs::a_boundary_certificate_outlives_retention_as_its_epoch_proof`: past the newest 1,000 certificates, the boundary's is still handed out as its epoch's proof; a height that is not a boundary is not. |
| A link no peer serves costs little | `node::runtime::tests::missing_links_are_asked_for_less_and_less_often`: asked again after 8Δ, doubling to 256Δ. |
| Proofs never flap to 503 between two certificates | `node::proofs::tests::the_served_version_stays_until_the_newly_certified_tree_is_held`: a certificate formed before the node executed its height leaves the previous version answering until the new one is held; a stall of certificates evicts pending versions, never the served one. |

Both were found by E8.5's light client checking every node of a version 3 devnet across a
change of membership: the link missing on the joiner in 2 runs of 5, and one 503 between an
account's proof and an order's. After the fixes, 5 runs of 5 pass on all five nodes.

Mutants, each caught: no link fetch (the joiner never serves epoch 0's link; the swap test),
the boundary's certificate served only from the retained certificates (the storage test),
the served version dropped when a certificate forms before its height executes, and evicted
by the pending bound (the unit test), no look at start (the swap test, whose restart has too
few validators running to cross another boundary), looking for held links instead of
missing ones (the swap test), no backoff (the pacing's unit test). One survives: no look
when an epoch begins. The swap test cannot force the joiner's followed range to come before
the boundary's certificate forms; the devnet's light-client check meets that race in about 2
runs of 5.

### Light client (E8.5)

| Requirement | Evidence |
| --- | --- |
| The light client's encodings, hashes and signatures are the node's | `web/sdk/test/vectors.test.ts`, "the light client's encodings (M8, E8.5)": every ZIP-215 verdict of the crypto vectors (D-137); the version 0 state certificate verified, and refused with a changed signature or short of a quorum; version 2's boundary certificate and epoch 0's link taken by `LightClient.acceptLink`; version 3's exchange genesis parsed, its tree statements and certificate verified, and commitment 2 refused under a version 2 context; every commitment 2 vector (keys, paths, leaves, roots, the deep prefix, proofs of each kind and of absence, invalid proofs refused, decode bounds, the statement and its signature). |
| The genesis set, from the chain context (D-198) | `web/app/lib/chain-route.test.ts`: `/api/chain` serves the genesis configuration's bytes beside the chain ID they hash to; the light client opens from them, and refuses them under another chain ID. |
| Links followed across set changes, forgeries refused, the cache resumed (D-198) | `web/sdk/test/light.test.ts`, on a chain built in the test with its own keys and two set changes: followed a page at a time; a link below quorum, signed by the next set, carrying a set it does not name, at another boundary or off a boundary, under commitment 2, naming another epoch, carrying an ID that is not its key's, with a signer beyond the set, or out of order refused; a node whose links end before its epoch refused; the cache resumes from the newest epoch, and one that is not this chain's or does not decode is ignored. |
| Proof answers verified, lies refused (D-197, D-205) | The same file: an account's nonce and balances and an order, present and absent, verified; a value shown higher or lower, a changed element, a hidden balance, a balance left out, another key, another root, a certificate over another root, a flipped sibling, a superseded set's certificate, a commitment 1 certificate, an epoch not synced, and an order shown changed or hidden all refused. |
| On real nodes, across a change of membership | `scripts/devnet.py --light-client` (CI's devnet job; version 3 is the default since E8.7): on all five nodes, from the genesis file alone, the client follows the link into epoch 1 with its changed set and verifies the client's proven nonce (40) and its 40 resting orders by ID; a changed nonce is refused. This check found D-206's two node defects. |

Mutants, 24 in the SDK, each caught but one: a link under any commitment, at any height,
naming any next set, out of order; the chain ID unchecked; a cache not checked against
genesis; a node's short links accepted; a superseded set's certificate, another root or any
commitment accepted for an answer; an entry's key or shown element unchecked; the nonce, the
balance count or a balance shown unchecked; an order shown or another order accepted; no
quorum; signatures unchecked; a certificate's epoch unchecked; a validator ID not its key's;
an element off the proof's path; a small-order key accepted. Five survived the first run
(a link's commitment, an answer's commitment, the certificate's epoch, the ID, the signer
beyond the set), and the tests above now cover them. The signer beyond the set still
survives: the encoding carries one signature per signer bit, so such a certificate is
already refused as more signatures than signers in the set; the check is kept as defense in
depth.

### Screens (E8.6)

| Requirement | Evidence |
| --- | --- |
| Each verifiable value carries its mark: unverified, verified at a height, or refused (D-199) | `web/app/components/verify/verify.test.tsx` (each mark, its words and tooltip); `components/wallet/account-panel.test.tsx` (balances and the nonce unverified, verified at the proven height, refused); `components/trade/my-orders.test.tsx` (each order's mark). |
| A lie is what the node showed for exactly the proven height, and only that (D-199) | `web/app/lib/verification.test.ts`: a nonce, an available or locked amount, or a stray asset shown at that height is a lie; the same values, or another height, are not; a listed order the root does not hold, or holds with another side, price, size or owner is a lie, an unlisted one or another market's is not; a value equal to the proof is verified whichever answer is newer; answers kept first-wins, the newest 128. |
| A caught lie pauses signing until the trader confirms (D-199) | The same file (the pause's rules: the same value again does not pause again, another does); `components/verify/verify.test.tsx` (the banner's two steps); `components/trade/order-form.test.tsx` (nothing sent while paused, and why); the account panel and the orders (the faucet and cancels disabled). |
| The book, the tape and receipts say they are the node's word (D-197) | The labels on the order book, the trades and "Sent from this browser" (`components/verify/verify.test.tsx`, `components/trade/my-orders.test.tsx`). |
| End to end: unverified, then verified; a lying node refused (D-197, D-199) | `web/e2e/tests/verify.spec.ts` on the version 3 devnet: a funded USDC balance is first unverified and turns verified; the liar in front of the app's node (`web/e2e/liar.ts`) then inflates it in the node's live answers; the balance is refused, the banner says the node lied, the screen passes axe, the faucet and the order form are disabled until the trader confirms, and the form sends after. Four full runs of the suite passed, 13 of 13. |

Mutants: 20 in the rules and screens, each caught (the lie compared at any height, the
nonce, the locked amount or a stray asset unchecked, an order's height, absence, owner or
size unchecked, an unlisted order counted, refused marks ignored, every value verified,
the last answer kept or none pruned, a confirmation ignored or not covering its value, the
form, the faucet or cancels enabled while paused, the banner without its second step); the
locked amount survived the first run and a test now covers it. Three in the verifier,
against the end-to-end test: answers not kept by height and lies not reported are caught;
the aim at certified heights survives, since the test catches the lie without it too (in
16 s once); it raises how often a lie is caught, which one run cannot measure. The wallet's
own refusal to sign while paused sits behind the disabled controls and is not tested
separately.

### Exit gate (E8.7)

| Requirement | Evidence |
| --- | --- |
| New exchange chains are version 3; key-value chains version 2 (D-207; superseded by D-216 in W4.7, version 4) | `config::genesis::tests::the_builder_defaults_to_version_4_for_the_exchange_and_2_otherwise` (since W4.7); `node/tests/cli::an_exchange_genesis_and_order_transactions` (version 3 and 10,000-block epochs unless asked; versions 2 and 1 on request); `scripts/devnet.py` uses the node's default, and CI runs it with `--light-client` and with `--protocol-version 2`. |
| A node lying about a balance, an order or a link is caught and shown | `web/e2e/tests/verify.spec.ts`: the liar in front of the app's node inflates a balance (refused, signing paused until confirmed), then the size of a resting order once it is verified (refused, and signing pauses again: another value); in a fresh browser it serves epoch links with a signature byte changed, and every value shown is refused under the link. Rules: `web/app/lib/verification.test.ts` (refusing everything covers values not yet shown). |
| Honest values turn verified within ten heights | The node: `node/tests/proofs::a_change_is_proven_at_the_first_certified_height_after_its_block` (a change committed at height c is first proven at the first certified height at or above c, at most c + 9; every earlier proof holds the old value; five repeated runs). The browser: `verify.spec.ts` shows a funded balance verified within 5 s of first showing it (the e2e devnet makes about 100 blocks a second, so ten heights is a tenth of a second there; at a realistic block rate the browser's next look after a certificate follows within a certificate interval). |
| The simulator's scenarios pass with commitment 2 certified | `docs/m3-acceptance.md` (38 of 38): `tree-epoch-handoff`, `tree-set-change`, `tree-epoch-crashes` and `tree-byzantine-leader` run the exchange at version 3; every run now also fails if a certifying node ends without commitment 2 certificates, or with the two commitments naming different blocks at one height (`sim/tests/exchange::the_checker_requires_tree_certificates_naming_the_same_blocks`). |
| The baseline meets its targets on version 3 | [`docs/m4-baseline.md`](m4-baseline.md), re-measured on version 3: 3,959 tx/s sustained, submission-to-receipt p99 306 ms, proposal-to-finality p99 118 ms, timed-out views p99 1,255 ms, catch-up of 1,025 blocks in 3.41 s; every target met. |

Found on the way: the restart test's validator twice failed to come back in a full run
(after E8.6 added the liar and the faster verifier, which open many more connections). A
node killed and started again binds its ports anew, and `scripts/devnet.py` chose them from
the kernel's ephemeral range, where an outgoing connection may meanwhile hold the same port
as its source: the bind then fails with "Address already in use" (reproduced directly) and
the node exits. `devnet.py` now picks ports below the ephemeral range, never twice. The
failing runs' logs were gone, so this is the likely cause, not a confirmed one.

Mutants, 8 in this gate, each caught: the exchange's default back to version 2 (the
builder's and the CLI's tests), the simulator allowing a run without commitment 2
certificates or with the two commitments naming different blocks (its checker test),
proofs served a certificate late (`node/tests/proofs`, once it also required the proof to be
served while its certificate is the node's newest: the first form, which checked heights
only, let it survive), refusing everything ignored for account values, orders or assets not
yet shown (the rules' tests), and a refused link ignored by the verifier (the end-to-end
link test).

## W3 coverage

### Partial fills (W3)

| Requirement | Evidence |
| --- | --- |
| An order's original size is its remaining size plus its fills, maker and taker (D-208) | `web/app/lib/orders.test.ts`: fills keyed by the maker's order and by the taker's cursor, in another market another order, sorted by cursor; progress and status. |
| The sizes shown are lower bounds when the fills held may be cut | `web/app/components/trade/my-orders.test.tsx`: "≥" when the node says the list was cut and when the page holds the 1,000 fills an account keeps (D-133). |
| A partial fill is visible: progress, fills and fees, "Cancel rest" | `my-orders.test.tsx` (the progress bar, the fills table with the fee in the asset received, the history row); `web/e2e/tests/trade.spec.ts` on the devnet: a maker rests 3 lots, a taker market-buys 2, the maker sees 2 of 3 filled with its fill and maker fee, the taker's order is in history as filled, and the maker cancels the rest, which is listed as closed. |
| A market order never fills past the trader's bound | `orders.test.ts`: the worst price rounds toward the best price (down for a buy, up for a sell, at least 1); the bound is 0.01% to 50% with two decimals. `web/app/components/trade/order-form.test.tsx`: a market buy is sent as an IOC at the worst price, a bound out of range is refused, an empty side disables it. |
| Sizing from the balance in whole lots | `orders.test.ts` (base lots for a sell, quote at the price for a buy, none without a price); `order-form.test.tsx` (50% of quote, 25% of base). |
| Closed orders say how they closed | `orders.test.ts`: filled, partly filled then cancelled, cancelled, IOC rest cancelled, not filled, and orders known only by their fills; resting ones are not closed; another market's are not listed. |

Mutants, 11, each caught: progress ignoring fills, taker fills keyed by the maker's order,
the maker charged the taker's fee, the sell bound rounded past the bound, a buy sized as a
sell, an IOC's end ignored, resting orders listed as closed, a market order sent as
good-till-cancel, no "Cancel rest", and either cut-history signal ignored. The last two
survived the first run, when no test showed a cut history; the "≥" test was added for them.

## W4 coverage

### Specification (W4.2)

| Requirement | Evidence |
| --- | --- |
| The reference's own primitives match published values | `tools/vectors/gen.py --check` (in CI): its Keccak-256 reproduces FIPS 202's empty-message digest, its secp256k1 EIP-155's example address, and its EIP-712 encoder and RFC 6979 signer EIP-712's Mail example (domain separator, struct hash, digest and the published signature) before any vector is written. |
| Every vector gets the verdict its name claims | The same script decodes and checks each wallet action and agent signature in `crates/orderbook/tests/vectors/wallets.txt` (44 entries): valid entries pass; a high `s`, another chain, another address, a name with a newline and a raw-text signature claimed as the envelope are refused. Four mutants of those checks, each caught. |

### Crypto (W4.3)

| Requirement | Evidence |
| --- | --- |
| Ethereum wallet actions recover their wallet's address (D-212, D-213) | `crypto/tests/wallets::ethereum_approvals_and_revocations_recover_the_wallets_address` (the vectors' approval and revocation); `crypto/tests/wallets::ethereum_forgeries_do_not_recover_the_named_address` (high `s`, another chain, another address). |
| Only one encoding of a signature is accepted, and only `v` 27 or 28 | `crypto/tests/wallets::eip712s_published_example_recovers_its_signer_and_refuses_its_twins`: EIP-712's published signature recovers its signer; its high-`s` twin, `v` in {0, 1, 26, 29, 35, 255}, and a zero or out-of-range `r` or `s` are refused; the other parity recovers another key. |
| Keccak is Ethereum's, not SHA3-256 | `crypto::wallet::tests::keccak_is_ethereums_not_sha3`; `crypto/tests/wallets::keccak_rebuilds_the_typed_data_domain_separator`. |
| Solana signatures verify over exactly the bytes the format names | `crypto/tests/wallets::solana_signatures_verify_over_the_envelope_or_the_raw_text_as_named` (the off-chain envelope rebuilt byte for byte; each signature only under its own format); `crypto/tests/wallets::small_order_wallet_keys_are_refused`. |
| No I/O or randomness reaches the core crates | `scripts/check_core_deps.py` (`k256` without `std`, so no `getrandom`); `cargo deny check` (advisories, licences, sources; five new duplicate versions warned, D-213). |

### Execution (W4.4)

| Requirement | Evidence |
| --- | --- |
| Rust agrees with the independent reference on every wallet vector (D-212) | `orderbook/tests/wallets::rust_matches_the_wallet_vectors` (account IDs, EIP-712 digests, Solana texts and envelope, encodings, IDs, signatures, forgeries refused); `orderbook/tests/wallets::rust_matches_the_agent_vectors` (the agent transaction's preimage, ID and encoding; the agent record's element, tree key, path and leaf; the receipts). |
| Admission in block order: approvals, agents, refusals (D-209, D-212) | `orderbook/tests/wallets::the_vectors_run_through_admission_in_block_order`: an approval then its agent's bid in one block; another approval's transaction `OtherApproval`; each forgery `BadSignature` or `Malformed`; the same approval in the other Solana format `StaleNonce`; the record is the vector's element, in the tree; a transfer `NotPermitted` with the agent's nonce advanced; after revocation `UnknownAgent` and the element gone. |
| Agents trade only, for their account, for 30 days by block time | `orderbook/tests/wallets::agents_expire_by_block_time_and_trade_only_for_their_account`: the order is the wallet account's and another agent of it cancels it; a mint `NotPermitted`; valid at `t + 30 days − 1 ms`, `Expired` at `t + 30 days`, nothing advanced. |
| Re-approval starts fresh; replays stay dead | `orderbook/tests/wallets::re_approval_starts_fresh_and_old_transactions_stay_dead`: a transaction under a revoked approval is `OtherApproval` after re-approval; a used wallet action is `StaleNonce`; revoking an unknown agent `UnknownAgent`; a gapped agent nonce `GappedNonce`; a live, used agent re-approved gets a fresh record (nonce 0, a new expiry) and its next transaction under the old approval is `OtherApproval`. |
| At most 8 live agents; expired ones make room | `orderbook/tests/wallets::an_account_holds_at_most_8_live_agents_and_expired_ones_make_room` (a ninth `TooManyAgents`, re-approving one already there allowed; after expiry a new one prunes them; both commitments recompute; the audit passes). |
| Keys that cannot verify, and wallet entries before version 4, do not decode | `orderbook/tests/wallets::keys_that_cannot_verify_do_not_decode` (a small-order agent key, a truncated entry: `Malformed`, nothing advances); `orderbook/tests/wallets::before_version_4_wallet_entries_are_malformed`; `config::genesis::tests::rejects_each_class_of_invalid_genesis` (version 4 needs the exchange; the version after the newest is unsupported). |
| Version 4 snapshots carry the agents | `orderbook/tests/wallets::snapshots_carry_the_agents_and_restore_the_same_root`: format `0x05`, restored root and agents equal, the version 3 format and a tampered agent refused. Found by this test: the snapshot reader capped byte strings at 0 bytes, so a snapshot with agent names did not restore; it now allows the 32-byte names. |

Mutants, 16, each caught: expired agents never pruned, a ninth agent allowed, an agent acting
at its expiry instant, agents allowed to transfer, the approval unchecked or unsigned, the
agent's nonce never advancing, weak agent keys accepted, the EIP-712 domain without its
version, the notice shortened, the snapshot without its agents, wallet accounts in the key
account domain, any Ethereum signer accepted, wallet actions on version 3, a revocation not
committed, and a re-approval keeping the old nonce. That last one survived the first run, when
every re-approval in the tests followed a revocation or an unused agent; the re-approval test
now re-approves a live, used agent.


### Node (W4.5)

| Requirement | Evidence |
| --- | --- |
| A wallet's agent trades through any node; reads and refusals agree everywhere (D-214) | `node/tests/wallets::a_wallet_approves_an_agent_that_trades_through_any_node`, four validators on a version 4 chain: an agent transaction before its approval refused ("unknown agent"); the approval through `POST /entry` at node 0, committed with outcome `approved`, the agent listed by every node; the agent's bid through node 1 fills a maker's ask, the fill in `/account/{id}/trades` as the wallet account's; another approval, a forged signature (refused off the loop) and a transfer refused; `/proof/agent` proves the record under a certificate verified against the genesis set; an agent transaction behind a gap, submitted at node 0, held by the other three (only gossip can bring it); revoked at node 3, then refused by every node, proven absent, and every node's mempool emptied of the agent's held transaction. Found by this test: a revocation commits in the wallet's lane, not the agent's, so the agent's held transactions stayed until the waiting expiry; a committed approval or revocation now ends the agent's lane. |
| Wallet entry gossip is checked off the loop; a forgery mutes its peer (D-146) | `node/tests/wallets::wallet_entry_gossip_is_checked_off_the_loop_and_a_forgery_mutes_its_peer`: a rogue validator's valid `Entries` message is admitted by every node and commits; one with a forged wallet action is dropped whole and mutes the peer, whose next valid message is dropped unchecked. Found by this test: the transport had no frame cap for tag `0x0C` and refused the message as an unknown tag; it now caps it as `Transactions` (`network::frame::tests::entries_gossip_is_a_version_4_message`). |
| Agents expired by the latest block time, or approved again, are refused before their signature | `node::entries::tests::an_agent_is_refused_from_its_expiry_by_the_latest_block_time` (valid 1 ms before expiry, refused at it; the lane dropped as `u64::MAX`; another approval refused and not signed; an unknown agent's lane dropped). |
| Version 4 runs as a real devnet | `scripts/devnet.py --protocol-version 4`, in CI: four processes, a set change, a validator killed and restored from its checkpoint, both commitments certified at the epoch boundary, five nodes agreeing past it. |
| One mempool for every kind, by the same rules | `mempool/tests/entries::entries_are_admitted_in_their_own_lanes_by_the_same_rules` (three lanes for one account; duplicates, stale, too far ahead, taken and the application's refusals cost no signature check); `mempool/tests/entries::reaping_keeps_kind_bytes_counts_ancestry_and_commit_drops_dead_lanes`; `mempool/tests/entries::entries_share_the_pools_bounds`; the existing `mempool/tests/mempool` suite unchanged. Found by these tests: counting a lane's ready run stepped past `u64::MAX` and panicked for a lane at the end of its nonces; it now stops there. |

Mutants, 16, each caught: the signature checked before the cheap refusals, reaped entries
losing their kind byte, the ancestry's entries not counted (the mempool's suites); the
approval, expiry or scope not checked at admission, wallet signatures not checked off the
loop, client entries never gossiped, agent fills not recorded, no frame cap for `Entries`,
agents missing from `/account`, the agent's name read at the wrong offset, expired agents'
lanes kept, bad submissions reaching the runtime, agent lanes not advanced after a commit,
and an approval or revocation not ending the agent's lane (the node's tests). Two survived
the first run, client gossip and the lanes after a commit, because a fast four-node chain
includes a client's entry before gossip matters; the end-to-end test now submits an agent
transaction behind a gap, which only gossip can spread and only a dead lane can clear, and
that check found the lane bug above.

### SDK (W4.6)

| Requirement | Evidence |
| --- | --- |
| The SDK computes every wallet and agent vector as Rust and Python do (D-212) | `web/sdk/test/vectors.test.ts` reads `crates/orderbook/tests/vectors/wallets.txt` (the file `orderbook/tests/wallets::rust_matches_the_wallet_vectors` and `orderbook/tests/wallets::rust_matches_the_agent_vectors` check): wallet account IDs, the EIP-712 type string, domain separator and digest (and EIP-712's own `Mail` example), the Solana text and both envelopes, wallet action and agent transaction bytes, IDs and preimages, signatures recovered and verified, agent records, receipts `0x06` and `0x07`; every entry in the file is covered, and an unknown receipt tag or outcome throws. Found by this test: the off-chain envelope's `0xff` was encoded as text (two bytes); it is now the raw byte. |
| Wallet signatures are refused as the node refuses them | the vectors' forgeries in `web/sdk/test/vectors.test.ts` (a high `s`, another chain or address, raw text as the envelope, a forged name); `web/sdk/test/wallet.test.ts`: `v` outside 27 and 28 (including recovery bits 2 and 3 over small `r`, where `x = r + n` could recover a key), small-order and non-canonical Solana keys, names outside the safe set, agents sending anything but places and cancels. |
| The light client verifies an account's agents (D-205, D-214) | `web/sdk/test/light.test.ts` (an agent's record, and its absence, under a certified root); `web/sdk/test/client.test.ts` (`/account` agents, `/proof/agent`, `POST /entry`, the wallet receipt). |
| The SDK works against real version 4 nodes | `web/sdk/scripts/wallet-check.ts`, run by `scripts/devnet.py --protocol-version 4 --light-client` in CI: the faucet funds an Ethereum and a Solana wallet account; each approves an agent through `POST /entry` (EIP-712, then the off-chain envelope); the agents' bids rest as the wallet accounts' orders; the light client verifies the agents, the accounts and the orders on all five nodes from the genesis file; after a Solana revocation (raw text) the agent is proven absent everywhere and its next transaction refused by every node. |

Mutants, 13, each caught: the notice left out of the EIP-712 digest, high `s` accepted, any
`v` accepted, any Ethereum signer accepted, the off-chain envelope without its signer count,
wallet accounts in the key domain, the approval not signed by the agent, an agent's name not
compared by the light client, receipt `0x06`'s codes shifted, newlines allowed in names,
small-order keys usable, a proof's expiry read from another field, and agent elements with
no tree key. One survived the first run, any `v` accepted: decoding already refuses such
bytes, and for a random `r` recovery bits 2 and 3 fail; a test over small `r`, where they
can succeed, now catches it.

### App (W4.7)

| Requirement | Evidence |
| --- | --- |
| A trader connects either wallet, approves an agent once and trades with no further prompt; revoking stops it (D-209, D-215) | `web/e2e/tests/wallets.spec.ts`, against the e2e devnet, once with an EIP-1193 wallet announced by EIP-6963 and once with a Wallet Standard wallet, each backed by a test key and counting what it would have asked: connect and approve are the only prompts; every node lists the agent, and the light client marks it verified; after funding, orders go out with no prompt, after a reload too, and every node holds them as the wallet account's, the agent's nonce at 2; reconnecting and revoking (the Solana wallet in the Ledger format) are the next two prompts; every node drops the agent, and the app stops trading until it is approved again. The Ethereum test wallet hashes `eth_signTypedData_v4`'s JSON with its own EIP-712 encoder. The pages pass axe. |
| The wallets' signatures are checked in the browser before anything is sent (D-215) | `web/app/lib/wallets/ethereum.test.ts` (EIP-6963 discovery, one wallet per `rdns`, unsafe icons dropped; the SDK's typed data sent; `v` 0 or 1 normalized; another key's or no signature refused; a refusal read as declined; mixed-case addresses); `web/app/lib/wallets/solana.test.ts` (only Solana wallets that connect and sign messages listed; raw text by default and the envelope for a Ledger, both verifying; a changed message or another key refused). |
| `eth_signTypedData_v4`'s JSON is the node's digest | `web/sdk/test/wallet.test.ts`: a generic EIP-712 encoder (`web/sdk/test/eip712-generic.ts`), which first reproduces EIP-712's Mail example, gets `eip712Digest` from the JSON for an approval and a revocation at nonce 2^64 − 1; integers travel as decimal strings. |
| Agent keys can't leave the browser (D-215) | `web/app/lib/agent-key.test.ts`: the key is non-extractable (exporting it throws), kept per wallet account, signs as `verifyAgentTransaction` accepts through `signAgentTransactionWith`; a stored extractable key, a short public key or a non-key is not loaded. `web/sdk/test/wallet.test.ts`: a WebCrypto key signs as the bytes do, and a signer whose key is not the one it names is caught. |
| The agent's state and the provider's refusals | `web/app/lib/agent-key.test.ts`: none, not approved, expired at its expiry, expiring within a day, ready; a ninth live agent refused but not a renewal or an expired one; paused, blocked, and an agent asked to transfer. `web/sdk/test/sequencer.test.ts`: a refused agent transaction is final, and its nonce is read again unless it was used. |
| The account page: connect, approve, agents, revoke | `web/app/components/wallet/connect-panel.test.tsx`: the wallets found, connecting one; none found; a remembered wallet reconnected to sign; approving with a name, the Ledger option for Solana only; a refusal shown; approved, expiring and expired keys; eight live agents; no Ed25519; each agent's mark and this browser's named; revoking; nothing signed while paused. `web/app/components/trade/order-form.test.tsx`: a wallet without an approved agent points to the account page. |
| Agents are proven, and a lie about one is caught (D-199, D-214) | `web/app/lib/verification.test.ts`: an agent's mark, verified while the listed agent is the proven one, unverified when any field changed, refused with its field or everything; a listed agent the root does not hold, or holds otherwise, at exactly that height is a lie. |
| The proxy passes wallet entries and agent proofs, nothing more (D-180) | `web/app/lib/node-proxy.test.ts` (`POST /entry` forwarded with its body; `/proof/agent/{account}/{agent}` forwarded, its malformed forms refused; two submission routes). |
| No wallet library beyond the standards reaches the page (D-215) | `web/app/scripts/check-bundle.ts` after the build: the client carries `eth_signTypedData_v4` and the Wallet Standard's event, and none of viem's, ox's or `@solana/kit`'s markers. |
| Light client syncs asked for at once are serialized | `web/sdk/test/light.test.ts` "syncs asked for at once follow the links one at a time": three syncs at once over one-link pages all reach epoch 3, fetching each page once. Found by the full end-to-end run: the account, its orders and (now) its agents are proven at once, each syncing when its answer names a newer epoch; two pages fetched for the same epoch were both taken, and the second was refused as "a page from epoch 27, asked 28", which paused signing. Before W4.7 orders alone could race this way. |
| Replayed agent transactions are refused on every node | `web/sdk/scripts/wallet-check.ts` (in `scripts/devnet.py --light-client`): each agent transaction, sent again to each of the five nodes after it committed, is refused as stale. |
| Version 4 is the exchange's default (D-216) | `config::genesis::tests::the_builder_defaults_to_version_4_for_the_exchange_and_2_otherwise` (versions 2 and 3 on request); `node/tests/cli::an_exchange_genesis_and_order_transactions` (version 4 and 10,000-block epochs; 3, 2 and 1 on request); CI's devnet job runs the default with `--light-client`, then `--protocol-version 3 --light-client` and `--protocol-version 2`; the end-to-end suite runs the default. |

W4's exit gate: a trader connects an Ethereum or a Solana wallet, approves an agent once and
trades with no further prompt (`web/e2e/tests/wallets.spec.ts`); a revoked agent's
transaction is refused on every node (`node/tests/wallets::a_wallet_approves_an_agent_that_trades_through_any_node`,
`web/sdk/scripts/wallet-check.ts`), as is a replayed one (`wallet-check.ts`) and an
out-of-scope one (the node's rules, `node/tests/wallets`, and execution,
`orderbook/tests/wallets`); an expired one is refused from its expiry by the latest block's
time (`node::entries::tests::an_agent_is_refused_from_its_expiry_by_the_latest_block_time`;
the rule is every node's, not run on a live devnet, which would take 30 days); the vectors
agree in Rust, Python and TypeScript (`orderbook/tests/wallets::rust_matches_the_wallet_vectors`,
`tools/vectors/gen.py --check`, `web/sdk/test/vectors.test.ts`); the end-to-end suite runs
both wallets.

Mutants, 25, each caught. In the unit suites, 22: the Ethereum or Solana signature not
checked, the address spelled otherwise, the Ledger format ignored, wallets of other chains
listed, any icon shown, agent keys extractable, extractable keys loaded, renewal a
millisecond late, an expired agent ready at its expiry, a renewal counted as a ninth agent,
an agent sending transfers, an agent's name not compared, no `/entry` route, the agent proof
route unanchored, the 8-agent limit off by one, signing while paused, a refused agent's
nonce not read again, syncs not serialized, the nonce as a JSON number, no `EIP712Domain`
in the JSON, and an agent signer not checked. End to end, 3: agents never proven, the agent
key not kept, the connection not remembered.

One of three full end-to-end runs after the sync fix failed: the Solana wallet's agent
stayed unverified for 30 s while the app's node showed height 40,999, one block before an
epoch boundary, and did not advance. Its logs were not kept. Two later full runs, with logs,
passed, as did a probe that restarted a validator and approved agents just before three
boundaries (each crossed in about 0.4 s). Recorded as open, unexplained.


## M9 coverage

### Evidence caught and slashed (E9.3)

| Requirement | Evidence |
| --- | --- |
| Rust agrees with the independent reference on every accountability vector (D-220) | `orderbook/tests/accountability::rust_matches_the_accountability_vectors`: the version 5 genesis, its chain ID and bond section; the four kinds of evidence decoded, re-encoded, checked and verified against epoch 3's set, and rebuilt from their two statements in either order; every refusal where the spec puts it; receipts `0x09` and set-change outcome 6; every state element's key and two leaves. |
| Evidence is caught at the correlated rate, raised by later evidence, and burnt (D-219) | `orderbook/tests/accountability::evidence_is_caught_slashed_at_the_correlated_rate_and_burnt` on a version 5 chain: one offender at the floor, then accomplices whose evidence raises every frozen rate, the supply falling by exactly what is slashed; a second offence by a caught key `AlreadyCaught`. |
| The floor, freezing across epochs, and rates that never fall (D-219, D-220) | `orderbook/tests/accountability::a_lone_small_offender_pays_the_floor` (power 1 of 100: 5%, not 3%); `orderbook/tests/accountability::frozen_offenders_are_raised_across_epochs_and_rates_never_fall`: an offender of epoch 0, removed at the boundary with its bond above the minimum (so for being caught); one of epoch 1 caught exactly the window after the first's offence, both counted and the first, still frozen, raised to the same rate; when epoch 1 ends the second's offence dates from that end, more than the window after the first's, and its rate stays. |
| Every refusal, in order (D-220) | `orderbook/tests/accountability::every_refusal_comes_in_order`: a future epoch, another set, a non-member, a forged signature, malformed; evidence exactly the window after its epoch's end accepted, a millisecond later too old. |
| Caught keys leave the next set for good; with none left the chain halts (D-219) | `orderbook/tests/accountability::a_caught_key_leaves_the_next_set_for_good` (the boundary claim names the set without it; a set change naming it `RemovedKey`); `orderbook/tests/accountability::with_every_member_caught_the_chain_halts_at_the_boundary`; `orderbook/tests/accountability::before_version_5_evidence_is_malformed_and_genesis_refuses_bonds`. |
| A node catches a double vote, persists the evidence before acting on it, and the offender is slashed and removed on every node (D-218, D-221: the verification review's required case) | `node/tests/accountability::an_equivocating_validator_is_caught_slashed_and_removed_at_the_boundary`, five validators on a version 5 chain, one a bare transport: alone (no quorum), node 0 receives a vote in the rogue's name it never signed, then the rogue's two conflicting votes, and validator 1's conflicting votes relayed by the rogue; it catches the rogue only, once, and writes the evidence to its store; restarted, it holds it again; two more validators get it by gossip alone; `POST /entry` knows it, `GET /tx/{id}` says pending, a forgery is refused off the loop and another epoch's set by execution's checks; with a quorum it commits on every node as `slashed`, 6,000 of 10,000 at 600,000,000 ppb; the store forgets it; at height 1,010 every node's replay shows the key caught, its bond cut, 6,000 burnt and epoch 1's set without it. |
| The detector and the pool are bounded | `node::evidence::tests::the_detector_reports_a_second_different_statement_for_a_slot`; `node::evidence::tests::each_signer_keeps_only_its_share_and_old_epochs_are_pruned`; `node::evidence::tests::the_pool_holds_one_per_kind_and_subject_and_at_most_max`. |
| No honest node signs two state claims for one slot (D-221) | `node/tests/accountability::a_node_refuses_a_state_claim_that_conflicts_with_one_it_signed`: a node whose journal holds another claim for height 20 refuses to sign there and signs nothing after, while the chain certifies on; its journal holds height 10's claims and none from 30. |

Mutants, 28, each caught. In the node, 17: detected evidence never admitted, not persisted,
not reloaded, own evidence never gossiped, evidence entries not routed to the pool, evidence
never proposed, committed evidence never pruned, a forged remembered statement not
replaced, statements relayed by another member counted, gossiped evidence refused or
unchecked off the loop, a second state claim signed, claims not journaled, signing going on
after a refusal, a conflict not reported, a signer keeping one more than its share, and a
65th entry in the pool. In execution, 11: rates allowed to fall, no 5% floor, the window's
edge exclusive in the rate or in evidence's age, nothing staying frozen, the set hash, a
caught key or the signatures not checked, a caught key kept in the next set or named by a
set change, and a chain with no member left running on. Six survived the first run, all in
execution: the Rust tests had no offender at the floor, none at either window edge, none
caught across an epoch boundary, and their removed offender had lost its whole bond, so the
minimum bond removed it anyway. Three tests were added or extended for them. One rule is
not reachable yet: slashing unbonding funds after the bond, oldest first, needs Unbond
(E9.4); E9.2's vectors cover it in Python.

### Stake managed (E9.4)

| Requirement | Evidence |
| --- | --- |
| Rust agrees with the independent reference on every stake vector (D-220) | `orderbook/tests/accountability::rust_matches_the_stake_vectors`: the registration's statement, digest, ID and entry, signed again by seed 5 byte for byte, a wallet account as operator, a changed operator refused; Bond and Unbond actions and their transactions signed again; the EIP-712 types and digests and the Solana texts of both formats, every signature verified and a changed amount refused in each scheme; receipts `0x08` and wallet outcome 4, the reason `not_operator`; every code of both outcome lists. |
| Register, bond, unbond and be paid back, with every refusal in order (D-220, D-222) | `orderbook/tests/accountability::a_validator_registers_bonds_unbonds_and_is_paid_back_once_out_of_the_set`: `Registered`, `AlreadyRegistered`, a forged operator `BadSignature`, a weak key `Malformed`; Bond by another operator `NotOperator`, of 0 `ZeroAmount`, beyond the balance `InsufficientBalance`; Unbond of too much `InsufficientBond`, of 0 `ZeroAmount`, by another operator `NotOperator`; two unbonds in one block add up under its time; a key outside the set is paid back exactly U after it asked, not a block sooner; the whole bond may be unbonded; snapshots restore it all. |
| The minimum bond at a boundary, and release after the last epoch served (D-220) | `orderbook/tests/accountability::a_member_that_unbonds_below_the_minimum_leaves_and_is_paid_after_its_epoch`: a member's funds wait however long it stays; at 999 it leaves at the boundary; it is paid U after its last epoch ended, not a block sooner, and the next epoch runs without it. |
| Slashing takes the bond, then unbonding funds oldest first; frozen funds stay (D-219, D-220) | `orderbook/tests/accountability::slashing_takes_the_bond_then_unbonding_funds_oldest_first_and_they_stay_frozen`: E9.2's `rule.take` ten times over; the funds are due U after the offence's epoch ended but paid only once the freeze ends, 2W after it; a caught key cannot be bonded to (`KeyRemoved`) or registered again (`Removed`). |
| A wallet account operates a validator (D-209, D-220) | `orderbook/tests/accountability::a_wallet_account_operates_a_validator`: a Solana wallet's Bond before its registration `NotOperator`; `ZeroAmount`, `InsufficientBalance`, `Bonded`, `InsufficientBond`, `Unbonded`, each taking its nonce. |
| Before version 5 none of it decodes | `orderbook/tests/accountability::before_version_5_stake_entries_and_actions_do_not_decode`: a Bond transaction, a wallet Bond and a registration, each `Malformed`, the transaction's nonce still taken. |
| Through four nodes and the API, proofs included (D-222) | `node/tests/accountability::stake_is_registered_bonded_and_paid_back_through_any_node`: a registration through node 0, held by the others by gossip and committed once; submitted again it is refused as already registered, and forged it is refused off the loop; Bond through node 1, `GET /validator` on node 0; another operator's Unbond `not_operator`; Unbond and its earliest release time; `/proof/validator` at a certified height verifies each part's key and proof against a certificate checked under the genesis set; paid back 3 s after it asked; a member that unbonds below the minimum leaves at the boundary and is paid back 3 s after its last epoch. |
| The CLI writes version 5 (D-222) | `node/tests/cli::a_version_5_genesis_registrations_and_bonds`: the bond section with its flags, `--operator` naming one validator's operator, funded accounts holding `STAKE`; `register` and `tx --bond --unbond`; the stake flags refused without version 5, and `register` refused on a version 4 chain. |
| The pool holds both kinds | `node::evidence::tests::the_pool_holds_one_per_kind_and_subject_and_at_most_max`. |
| The SDK builds, signs, reads and verifies stake (D-222) | `web/sdk/test/stake.test.ts` against `accountability.txt` (every vector covered or listed with a reason): the version 5 genesis and its bond section, the registration signed again, both actions in transactions signed again, the wallet bonds of both schemes and their JSON, the receipts, the stake elements' keys, values and leaves; `web/sdk/test/light.test.ts` "D-222: a validator's stake…": present and absent elements, a caught key's record, and each lie refused (operator, bond, served-until, unbonding amount and times, another validator). |
| Version 5 runs as a real devnet | `scripts/devnet.py --protocol-version 5 --light-client`, in CI: the joiner registers its operator and bonds the minimum before the set change, the leaver's whole bond is paid back on every node 15 s after its last epoch, and the SDK's light client proves the joiner's stake on all five nodes, besides the existing checks and the wallet flow. |

Mutants, 38, each caught. In execution, 22: Bond by another operator, to a caught key, of
nothing, beyond the balance, or not debited; Unbond by another operator, of nothing, of
exactly the bond refused, or two in one block not added up; a member or frozen funds paid
back, paid a block late, the release time ignoring the last epoch served, released funds not
credited; a caught key or a second registration accepted, a weak key or an unsigned
registration accepted; Bond and Unbond accepted before version 5 by transaction or wallet;
unbonding not dated by the block; nothing released. In the node and the CLI, 9: registrations
not routed to the pool, refused or unchecked off the loop, not found by ID; a member shown out
of the set, the release time shown as the request; the bond proven under another key;
`--operator` ignored; funded accounts without `STAKE`. In the SDK, 7: the operator or the
unbonding amounts not compared, unbonding fields swapped, the bond notice left unsigned, an
unbond shown as a bond, no bond section read, a slash read without its amount. None survived
the first run; one harness pattern failed to compile and was rewritten.

### Exit gate (E9.5)

| Requirement | Evidence |
| --- | --- |
| Every honest simulated node catches every equivocation it receives, and nothing else; no honest validator is ever caught, under crashes, restarts, partitions and Byzantine behaviour (D-221, D-223) | `sim/tests/catalog::the_scenario_matrix_passes_and_renders_the_report`: each of the 39 scenarios runs D-221's detector on every node and checks it against a ground truth kept apart (`FalseCatch`, `Uncaught`), honest state claims included as double signs; `seven-two-faulty` catches all 4 vote and 4 proposal equivocations, `competing-forks` catches votes, `twins-livelessness` catches no split proposal and forks nothing; caught ≤ received jointly ≤ signed everywhere; the report counts them per run and kind (`docs/m3-acceptance.md`). `sim/tests/byzantine::twins_equivocate_and_honest_nodes_stay_safe_and_live`: honest nodes catch the twins. |
| The detector's rules, one by one | `sim::scenarios::accountability::tests::a_member_s_own_conflicting_pair_is_caught_and_catchable`, `sim::scenarios::accountability::tests::a_pair_relayed_by_another_is_not_the_relay_s_to_report`, `sim::scenarios::accountability::tests::a_forged_first_statement_does_not_hide_the_genuine_pair` (and is no conflict in the ground truth), `sim::scenarios::accountability::tests::a_crash_forgets_the_first_half`. |
| A third of the power caught together loses everything; the rest run on (D-219, D-224) | `orderbook/tests/accountability::a_third_of_the_power_caught_together_loses_everything`, against E9.2's new vector `rule.third`: two of six caught in one window, the first at 500,000,001 ppb (its share rounded up), then both at the cap, both bonds burnt, the other four untouched and the next set. `tools/vectors/gen.py --check` (three of nine reach the cap too). |
| Beyond the bound, forks without a same-slot conflict, and who is to blame (D-223) | TLC: `spec/tla/amnesia_fork.cfg` (`Safety` violated), `spec/tla/amnesia_accountable.cfg` (a third of the power culpable by lock violations in every fork), `spec/tla/amnesia_safe.cfg` (safe under the bound); see [protocol.md](protocol.md#amnesia-e95-d-223). |
| A validator made to equivocate is caught, slashed and removed on every node of a live network (D-223) | `scripts/devnet.py --equivocate`, in CI: v3, built with the node's `faults` feature and run with `--fault double-vote=30`, double-votes once; every honest node catches it or admits the evidence, every node slashes it 7,500 of 10,000 (75%) in epoch 0, epoch 1's set is v0 to v2 on every node with v3 following, and transactions commit on all four after the boundary. The ordinary binary refuses `--fault`. |
| `/status` reports evidence as D-221 says | `node/tests/accountability::an_equivocating_validator_is_caught_slashed_and_removed_at_the_boundary`: `evidence` `{detected, admitted, held, refused}` and `claims_refused`. |

Mutants, 14, each caught. For D-224, 2: shares rounded down in the executor or in the reference. In the simulator, 7: a forged remembered statement not
replaced, statements relayed by another member counted, a crash keeping the detector's
memory, nothing caught, the ground truth counting forged statements, proposals never
caught (the scenarios' `Uncaught`), and Byzantine nodes' catches counted as honest. In the
node, 3: `/status` hiding detected evidence, the fault firing on every vote, the second
vote never sent (the devnet fails). In the model, 2: no culprits, and honest votes ignoring
the lock.
One survived the first run: the ground truth counting a forged statement as half of a
pair; the forged-statement test now asserts the ground truth too. One harness pattern did
not compile and was rewritten.

## Simulator contract

```text
Scenario = genesis + protocol_config + seed + schedule + fault_program
Scheduler queue key = (virtual_time, insertion_sequence)
Nodes = N reducers + journals + block stores + executors

while events remain and event_budget not exhausted:
    pop next event; deliver to node or Byzantine actor
    run one transition; schedule each returned effect in stable order
    assert honest committed histories are prefix-compatible
    assert one authorized block per honest voting slot
    assert applied roots match at each common applied height
    assert finalized and applied cursors never regress
save seed, complete events, and state/effect digests
```

This is the harness skeleton for future implementation. The random schedule
generator is outside consensus. A Byzantine actor can equivocate, withhold,
advertise malformed data, replay old messages, and send different proposals to
different peers. It can sign only for compromised keys. Safety assertions compare
honest nodes; faulty actors may report arbitrary local state.

Required scenarios: healthy network; faulty leader; delayed QC; isolated minority;
split with no quorum; partition healing; repeated view changes; lagging recovery;
crash before journal acknowledgment, after acknowledgment, after signing, and
before send; crash during finality/execution persistence; competing valid-looking
forks; duplicate and out-of-order traffic; payload withholding; unequal stake;
resource floods; the two-phase HotStuff livelessness schedule from the Twins
liveness study, which the HotStuff-2 leader wait must defeat. Exceeding the Byzantine bound is a separate negative-assumption
experiment, not a failure of the claimed model.

## Safety and progress criteria

Safety is prefix compatibility at **every event**, not merely equality at the
end. No two honest nodes may finalize different block IDs at the same height.
Also check that no node signs conflicting statements across a simulated restart.

Before configured GST, delivery may be arbitrary. After GST, enforce a finite
delay bound Δ between honest nodes, eventual delivery/retransmission, responsive
honest quorum power, fair local scheduling, and sufficient timer duration. The
protocol-specific progress bound must be derived in M0 and used to set a finite
test deadline. A harness with perpetual post-GST drops does not test eventual
synchrony. No progress is required while quorum power is unavailable.

Property tests cover event interleavings, membership/weight distributions,
canonical encoding round trips, signer-set permutations, recovery equivalence,
and deterministic replay. Minimized counterexamples become fixed regression
cases. Small-state exhaustive exploration is a useful additional check for view
change/locking, but finite tests do not establish a general safety proof. The
TLA+ model in `spec/tla/` is that check for the lock and commit rules (see
[protocol](protocol.md#safety-model-check)); its counterexample for the no-lock
variant is a ready-made negative trace for the reducer.

When the model checks run (decided in the verification review, 2026-11-10): the
negative controls and witnesses (`spec/tla/run.sh nolock broken witness_commit witness_fork
epochs_nocommit epochs_notruncate witness_epoch_commit witness_suffix`, about 30 s; the four
epoch ones since E6.1) are part of every routine verification run; the full set
(`spec/tla/run.sh`, about 3 to 4 hours on two cores, most of it `equal`) runs at
every milestone exit gate, starting with M5's, and whenever `spec/tla/` changes.
Results go into the TLC table in [protocol](protocol.md#safety-model-check).

Every routine verification run also runs `scripts/check_verification.py`
(decided in the same review), and since E7.3 `scripts/check_adr.py`: the decision
records, what enforces each, and the crate graph and determinism rules of D-184 and
D-185. It fails when this document cites a test or a
vector that does not exist, or a test under a path that does not lead to the
file holding it, so a renamed or deleted test takes its citation with it;
`--self-test` confirms it catches both.

Since E7.5 ([D-187](adr/D-187-team-workflow.md)) the review gate checks every pull
request (`scripts/review_gate.py`): a change to consensus, safety, crypto, encodings or
storage formats names its evidence (a TLC configuration, the vectors, or a test cited as
this document cites them, each of which must exist) and needs two approvals of its last
commit. The routine list for contributors is in [CONTRIBUTING](../CONTRIBUTING.md#routine-verification).

## Performance evidence

After correctness gates pass, measure proposal-to-finality, submission-to-applied
receipt, transactions/bytes per second, view-change duration, catch-up duration,
queue depth, CPU, and memory. Report p50/p95/p99 and workload/topology/configuration.
Simulator speed is not network throughput. Consensus finality latency excludes
application work unless explicitly reported as end-to-end latency.
