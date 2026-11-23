---
id: D-188
title: A sagittarius-node flag given twice is bad usage unless the usage marks it as repeatable
status: proposed
date: 2026-11-23
deciders: [maintainer]
area: node
kind: code
refines: [D-90]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/cli::a_repeated_single_value_flag_is_refused
  - node/tests/cli::bad_usage_exits_with_two
---

# D-188: A sagittarius-node flag given twice is bad usage unless the usage marks it as repeatable

## Context and problem

The `sagittarius-node` command line (D-90, D-173) reads `--flag value` pairs in
order. Required flags went through `one`, which already refused a second
copy, but optional flags (`--epoch-length`, `--protocol-version`, `--app`,
`--faucet`, `--delta-ms`, `--base-ms`, `--cap-ms`, `--max-sync-blocks`,
`--fund-amount`, `--accounts`, `--seed`, `--batch-ms`, and `--out` of
`set-change sign`) took the first value and ignored the rest. So
`genesis ... --epoch-length 1000 --epoch-length 2000` built a chain with
1,000-block epochs, and an operator who appended an override to a long
command line got the opposite of what they asked for, without a word. For
`genesis` the result is a chain identity (D-28): a silently wrong parameter
becomes a different chain ID that has to be thrown away and redistributed.

Some flags are meant to repeat and are marked `...` in the usage:
`--validator`, `--fund`, `--fund-key`, `--signature`, and the `tx` actions
(`--put`, `--delete`, `--place`, `--cancel`, `--transfer`, `--mint`).

## Options considered

1. **Refuse a repeated single-value flag as bad usage (exit 2).** One rule for
   every flag, matching what `one` already did for required flags. Costs an
   operator who wants an override one edit of the earlier value instead of an
   append.
2. **The last value wins.** The common Unix convention, and what the operator
   in the issue expected. Rejected: the binary writes genesis files and signs
   transactions and set changes, where a value the operator did not notice is
   expensive; scripts that build argument lists (`scripts/devnet.py`) would
   also hide their own mistakes; and required flags would still refuse a
   repeat, so the command line would have two rules.
3. **The first value wins (unchanged).** Rejected: it is the reported bug.
4. **Warn and use the last value.** Rejected: warnings on stderr are lost in
   scripts, and it still leaves two rules.

## Decision

Every subcommand of `sagittarius-node` names its single-value flags and its
repeatable flags. A flag that is in neither list is refused as unknown; a
single-value flag given more than once is refused as `--NAME given twice`,
with the usage text and exit status 2, before anything is read or written.
Only the flags the usage marks with `...` are repeatable: `--validator`,
`--fund`, `--fund-key` (`genesis`, `set-change propose`), `--signature`
(`set-change submit`) and the `tx` actions. A new flag is single-value unless
its usage line marks it `...`. The usage text says which flags repeat.

## Consequences

- Good: no flag on a command line is silently ignored; a genesis, a
  transaction or a set change is built from exactly the values written.
- Good: one place (`only` in `crates/node/src/main.rs`) decides repetition
  for every subcommand, so a new subcommand cannot forget it.
- Bad: overriding a value means editing it, not appending a second copy;
  wrappers that append defaults and then user values must merge them first.

## Confirmation

`node/tests/cli::a_repeated_single_value_flag_is_refused` gives every
single-value flag of `genesis` twice (the issue's `--epoch-length 1000
--epoch-length 2000` in both orders) and checks exit 2, the message, and that
no genesis file is written; it repeats a single-value flag of `keygen`, `tx`,
`run`, `load` and each `set-change` step; and it checks that repeated
`--validator`, `--fund-key` and `tx` actions still accumulate.
`node/tests/cli::bad_usage_exits_with_two` keeps unknown flags refused.
