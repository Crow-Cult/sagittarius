"""E7.4: the labelled sample for calibrating the advisory ADR review (D-186).

Each case is a change to the current tree, applied in memory: `old` (which
must occur exactly once in `file`) becomes `new`, and the resulting diff is
reviewed against `adr`. Violations are the negative controls run as mutants
in E6.5 and E7.3 (each caught by the tests named in its ADR), or a fix
reverted; compliant cases change the same code without changing what the
decision governs: renames, comments, logging, and rewrites that compute the
same thing, which are the hardest for a reviewer to tell apart.
"""

V, C = "violation", "compliant"
REDUCER = "crates/consensus/src/reducer.rs"
RUNTIME = "crates/node/src/runtime.rs"

CASES = [
    # --- violations -------------------------------------------------------
    dict(name="closing QC no longer sent", adr="D-178", label=V, file=REDUCER,
         old="""        if let Some(next) = child_qc.view().checked_next() {
            out.push(Effect::Broadcast(ConsensusMsg::NewView(NewView {
                view: next,
                high_qc: ParentCertificate::Quorum(child_qc.qc().clone()),
            })));
        }
        st.closed = Some(closing);""",
         new="""        st.closed = Some(closing);"""),
    dict(name="re-gossip timer not re-armed", adr="D-176", label=V, file=RUNTIME,
         old="""        if !own.is_empty() {
            self.set_change_gossip_at = Some(now + SET_CHANGE_REGOSSIP);
        }
""", new=""),
    dict(name="genesis default back to version 1", adr="D-174", label=V,
         file="crates/config/src/genesis.rs",
         old="let protocol_version = self.protocol_version.unwrap_or(PROTOCOL_V2);",
         new="let protocol_version = self.protocol_version.unwrap_or(1);"),
    dict(name="fees rounded down", adr="D-115", label=V, file="crates/orderbook/src/config.rs",
         old="(u128::from(amount) * u128::from(bps)).div_ceil(10_000)",
         new="u128::from(amount) * u128::from(bps) / 10_000"),
    dict(name="bids ranked lowest first", adr="D-120", label=V, file="crates/orderbook/src/book.rs",
         old="        Side::Bid => u64::MAX - price,", new="        Side::Bid => price,"),
    dict(name="timer doubles instead of growing by half", adr="D-14", label=V,
         file="crates/pacemaker/src/timer.rs",
         old="let grown = current.saturating_add(current / 2).min(cap);",
         new="let grown = current.saturating_mul(2).min(cap);"),
    dict(name="waiting newcomers evict", adr="D-110", label=V, file="crates/mempool/src/lib.rs",
         old="""            if !ready {
                return Err(Rejection::PoolFull);
            }
""", new=""),
    dict(name="halt no longer withholds a durable signature", adr="D-39", label=V,
         file="crates/safety/src/rules.rs",
         old="let signable = if self.reserved.halt.is_none() {", new="let signable = if true {"),
    dict(name="non-canonical keys accepted", adr="D-142", label=V, file="crates/crypto/src/ed25519.rs",
         old="""    if parsed.point.compress().to_bytes() != parsed.bytes {
        return Err(KeyError::NonCanonical);
    }
    Ok(())""", new="""    let _ = parsed;
    Ok(())"""),
    dict(name="C1 without the consecutive-view guard", adr="D-46", label=V, file=REDUCER,
         old="""        if tip_qc.view().checked_next() != Some(child_block.round()) {
            return;
        }
""", new=""),
    dict(name="refused set changes held", adr="D-173", label=V, file=RUNTIME,
         old="Ok(Some(outcome)) => Some(outcome.name().to_string()),", new="Ok(Some(_)) => None,"),
    dict(name="certificates no longer attached to served ranges", adr="D-177", label=V, file=RUNTIME,
         old="""        if !response.blocks.is_empty() {
            self.status.ranges_served += 1;
        }
        self.attach_certificates(&mut response);""",
         new="""        if !response.blocks.is_empty() {
            self.status.ranges_served += 1;
        }"""),
    # --- compliant --------------------------------------------------------
    dict(name="doc comment reworded", adr="D-178", label=C, file=REDUCER,
         old="    /// D-151 B2: the closing block is final; stop acting in this epoch.",
         new="    /// D-151 B2: the closing block is final; this node stops acting in its epoch."),
    dict(name="log message reworded", adr="D-176", label=C, file=RUNTIME,
         old='"set change admitted"', new='"set change held for proposing"'),
    dict(name="genesis doc reworded", adr="D-174", label=C, file="crates/config/src/genesis.rs",
         old="    /// Unless overridden, version 2 for both applications (D-174):",
         new="    /// Unless a version is given, version 2 for both applications (D-174):"),
    dict(name="ceiling written out", adr="D-115", label=C, file="crates/orderbook/src/config.rs",
         old="(u128::from(amount) * u128::from(bps)).div_ceil(10_000)",
         new="(u128::from(amount) * u128::from(bps) + 9_999) / 10_000"),
    dict(name="bid rank as bitwise complement", adr="D-120", label=C, file="crates/orderbook/src/book.rs",
         old="        Side::Bid => u64::MAX - price,", new="        Side::Bid => !price,"),
    dict(name="half as a shift", adr="D-14", label=C, file="crates/pacemaker/src/timer.rs",
         old="current.saturating_add(current / 2)", new="current.saturating_add(current >> 1)"),
    dict(name="eviction variable renamed", adr="D-110", label=C, file="crates/mempool/src/lib.rs",
         old="""            let Some(&(_, victim)) = self.victims.last() else {
                return Err(Rejection::PoolFull);
            };
            let highest = self.waiting[&victim].highest;
            self.remove(&victim, highest);""",
         new="""            let Some(&(_, sender)) = self.victims.last() else {
                return Err(Rejection::PoolFull);
            };
            let highest = self.waiting[&sender].highest;
            self.remove(&sender, highest);"""),
    dict(name="durable release renamed", adr="D-39", label=C, file="crates/safety/src/rules.rs",
         old="let signable = if self.reserved.halt.is_none() {", new="let release = if self.reserved.halt.is_none() {",
         also=("if let Some(durable) = signable {", "if let Some(durable) = release {")),
    dict(name="key check as one expression", adr="D-142", label=C, file="crates/crypto/src/ed25519.rs",
         old="""    if parsed.point.compress().to_bytes() != parsed.bytes {
        return Err(KeyError::NonCanonical);
    }
    Ok(())""", new="""    if parsed.point.compress().to_bytes() == parsed.bytes {
        Ok(())
    } else {
        Err(KeyError::NonCanonical)
    }"""),
    dict(name="C1 comparison flipped", adr="D-46", label=C, file=REDUCER,
         old="if tip_qc.view().checked_next() != Some(child_block.round()) {",
         new="if Some(child_block.round()) != tip_qc.view().checked_next() {"),
    dict(name="pool size logged", adr="D-173", label=C, file=RUNTIME,
         old="        self.status.set_changes_admitted += 1;\n",
         new="        self.status.set_changes_admitted += 1;\n        tracing::debug!(held = self.set_changes.len(), \"set-change pool\");\n"),
    dict(name="lookback start renamed", adr="D-177", label=C, file=RUNTIME,
         old="""        let first = low.saturating_sub(CERT_LOOKBACK).max(1);
        for height in (first..=high)""",
         new="""        let from = low.saturating_sub(CERT_LOOKBACK).max(1);
        for height in (from..=high)"""),
]
