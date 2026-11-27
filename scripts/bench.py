#!/usr/bin/env python3
"""Measures the M4 performance baseline and writes docs/m4-baseline.md (D-94 to D-97).

Conditions (D-94): four equal validators as release-build processes on this
host over loopback, default genesis timing and limits, the node's default
protocol version (4 on the exchange, D-216: both state commitments
certified, D-203, and wallet accounts, D-212; 2 on key-value) with 1,000 blocks per epoch, so every step crosses epoch
boundaries. Workload (D-95, D-125): the `sagittarius-node load` generator,
open loop, fresh accounts per step (funded at genesis), rates stepping up
until a target fails. On the exchange
(the default) each transaction is one order: half rest near the middle, half
are IOC takers. Targets (D-96), fixed before any
measurement:

- sustained >= 1,000 tx/s with submission-to-receipt p99 <= 2 s;
- sustained >= 2,000 tx/s per host core, up to 8,000 tx/s (D-109);
- after an overload step, a step at half the sustained rate passes (D-110);
- proposal-to-finality p99 <= 1 s;
- with one validator down, timed-out views p99 <= 2 s; measured on views
  that are made to time out (D-190): the validator is frozen while the others
  name it the next view's on-track proposer, three times. No sample is "not
  measured", which fails;
- catch-up of 1,000 blocks within 10 s.

Latencies are exact samples from the nodes (`GET /samples`, D-97);
throughput and catch-up are measured here.

    scripts/bench.py                  full baseline; writes docs/m4-baseline.md
    scripts/bench.py --smoke          about a minute, no targets, no report (CI)
    scripts/bench.py --binary PATH    use an existing binary
    scripts/bench.py --app key-value  the toy key-value application instead

Standard library only; reuses scripts/devnet.py.
"""

import argparse
import datetime
import os
import platform
import signal
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import devnet  # noqa: E402

ROOT = devnet.ROOT
REPORT = ROOT / "docs" / "m4-baseline.md"
TARGETS = {
    "throughput": 1000,
    "throughput_per_core": 2000,
    "throughput_cap": 8000,
    "inclusion_p99_ms": 2000,
    "finality_p99_ms": 1000,
    "timeout_view_p99_ms": 2000,
    "catchup_blocks": 1000,
    "catchup_s": 10,
}
RATES = [500, 1000, 2000, 4000, 8000, 16000]
# D-190: views forced to time out, and the attempts allowed for them.
PROBES = 3
PROBE_ATTEMPTS = 20

WORKLOAD = {
    "exchange": "one order per transaction on the devnet BTC/USDC market (D-125): half "
    "GTC limit orders 1 to 20 ticks from the middle, half IOC takers 25 ticks past it, "
    "1 to 5 lots, about 180 bytes; accounts funded at genesis",
    "key-value": "about 150-byte put transactions",
}


def accounts(rate):
    """D-108: the generator's default account count for `rate`."""
    return max(256, -(-rate // 8))


def funding(rates, recovery_seed=2000):
    """`SEED:COUNT` for every load step's accounts and the recovery step's."""
    entries = [f"{1000 + i}:{accounts(rate)}" for i, rate in enumerate(rates)]
    entries.append(f"{recovery_seed}:{accounts(max(rates) // 2)}")
    return entries


def log(message):
    print(f"[bench] {message}", flush=True)


def percentile(values, p):
    """Nearest-rank percentile, or None for no samples."""
    if not values:
        return None
    ordered = sorted(values)
    rank = max(1, -(-len(ordered) * p // 100))
    return ordered[int(rank) - 1]


def ms(us):
    return None if us is None else us / 1000.0


def fmt(value, digits=0):
    return "–" if value is None else f"{value:,.{digits}f}"


def drain(nodes):
    for node in nodes:
        devnet.http(node.api, "POST", "/samples/drain")


def collect(nodes):
    out = {"finality": [], "inclusion": [], "timeout_views": []}
    for node in nodes:
        code, body = devnet.http(node.api, "GET", "/samples", timeout=30)
        if code == 200:
            for key in out:
                out[key] += body[key]
    return out


def stats(samples):
    return {p: ms(percentile(samples, p)) for p in (50, 95, 99)}


def total_committed(node):
    return node.status()["txs_committed"]


def required_throughput(cores):
    """D-109: 2,000 tx/s per host core, at most 8,000 tx/s."""
    return min(TARGETS["throughput_cap"], TARGETS["throughput_per_core"] * (cores or 1))


def load(binary, genesis, nodes, rate, seconds, seed):
    import json

    # D-108: the generator scales accounts with the rate (at least rate / 8),
    # sends each account to one validator in order, and resends refusals.
    apis = ",".join(node.api for node in nodes)
    out = subprocess.run(
        [str(binary), "load", "--genesis", str(genesis), "--api", apis, "--rate", str(rate),
         "--duration", str(seconds), "--seed", str(seed)],
        capture_output=True, text=True, check=True,
    )
    return json.loads(out.stdout)


def throughput(binary, genesis, nodes, rates, seconds, judge, seed_base=1000):
    steps = []
    for i, rate in enumerate(rates):
        drain(nodes)
        before = total_committed(nodes[0])
        log(f"offering {rate:,} tx/s for {seconds} s")
        result = load(binary, genesis, nodes, rate, seconds, seed=seed_base + i)
        started = time.monotonic()
        try:
            # Drained: every transaction of this step that was admitted has
            # committed. Pools may still hold transactions an earlier,
            # overloaded step left behind a nonce gap (D-110).
            wanted = result["sent"] - result["rejected"]
            devnet.wait("the step's transactions to commit", lambda: all(
                total_committed(n) - before >= wanted for n in nodes), timeout=30)
            drained = time.monotonic() - started
        except RuntimeError:
            drained = None
        committed = total_committed(nodes[0]) - before
        samples = collect(nodes)
        step = {
            "rate": rate,
            "sent": result["sent"],
            "admitted": result["admitted"],
            "rejected": result["rejected"] + result["failed_batches"],
            "resent": result.get("resent", 0),
            "committed": committed,
            "committed_rate": committed / (result["seconds"] + (drained or 30)),
            "drain_s": drained,
            "inclusion": stats(samples["inclusion"]),
            "finality": stats(samples["finality"]),
            "inclusion_n": len(samples["inclusion"]),
            "finality_n": len(samples["finality"]),
        }
        step["pass"] = (
            drained is not None
            and drained <= 5
            and step["rejected"] == 0
            and committed >= result["sent"]
            and (step["inclusion"][99] or 0) <= TARGETS["inclusion_p99_ms"]
            and (step["finality"][99] or 0) <= TARGETS["finality_p99_ms"]
        )
        steps.append(step)
        log(
            f"  committed {committed:,} at {step['committed_rate']:,.0f} tx/s; inclusion p99 "
            f"{fmt(step['inclusion'][99])} ms; finality p99 {fmt(step['finality'][99])} ms; "
            f"{'pass' if step['pass'] else 'FAIL'}"
        )
        if judge and not step["pass"]:
            break
    return steps


def probe(nodes, victim, wanted, attempts):
    """D-190: leader reputation steers views away from a validator that is
    down (D-102), so a kill alone may time out no view at all. This freezes
    `victim` (SIGSTOP) while the others name it the next view's on-track
    proposer, so that view must time out, resumes it once the others have
    moved two views on, and repeats until `wanted` freezes timed out a view
    or `attempts` run out. Returns the others' timed-out view samples and
    the number of freezes that produced one."""
    others = [n for n in nodes if n is not victim]
    me = victim.identity["validator_id"].lower()
    drain(others)
    forced = 0
    for attempt in range(1, attempts + 1):
        named = None
        deadline = time.monotonic() + 30
        while named is None and time.monotonic() < deadline:
            s = others[0].status()
            if s and (s.get("next_leader") or "").lower() == me:
                named = s["view"]
        if named is None:
            log(f"  probe {attempt}: v{victim.index} was not named in 30 s")
            continue
        before = len(collect(others)["timeout_views"])
        victim.process.send_signal(signal.SIGSTOP)
        try:
            devnet.wait("the others to move two views on",
                        lambda: all((n.status() or {}).get("view", 0) > named + 2 for n in others),
                        timeout=60)
        finally:
            victim.process.send_signal(signal.SIGCONT)
        after = len(collect(others)["timeout_views"])
        forced += after > before
        log(f"  probe {attempt}: froze v{victim.index} before view {named + 1}; "
            f"{after - before} timed-out view samples")
        if forced >= wanted:
            break
        tip = max(n.committed() for n in others)
        devnet.wait(f"v{victim.index} to catch up", lambda: victim.committed() >= tip, timeout=120)
    return collect(others)["timeout_views"], forced


def outage(binary, genesis, nodes, victim, max_seconds, gap, probes=PROBES,
           attempts=PROBE_ATTEMPTS):
    survivors = [n for n in nodes if n is not victim]
    forced_views, forced = probe(nodes, victim, probes, attempts)
    log(f"  {forced} forced timeouts, {len(forced_views)} timed-out view samples")
    healthy_from = survivors[0].committed()
    healthy_t = time.monotonic()
    time.sleep(10)
    healthy_rate = (survivors[0].committed() - healthy_from) / (time.monotonic() - healthy_t)
    tip = victim.committed()
    victim.process.send_signal(signal.SIGKILL)
    victim.process.wait()
    log(f"killed v{victim.index} at height {tip}; waiting for a {gap:,}-block gap "
        f"(at most {max_seconds} s)")
    drain(survivors)
    started = time.monotonic()
    while time.monotonic() - started < max_seconds:
        if min(n.committed() for n in survivors) - tip >= gap:
            break
        time.sleep(1)
    outage_views = collect(survivors)["timeout_views"]
    views = outage_views + forced_views
    down_s = time.monotonic() - started
    degraded_rate = (min(n.committed() for n in survivors) - tip) / down_s
    log(f"  {len(outage_views)} timed-out views while down, p99 {fmt(stats(outage_views)[99])} ms; "
        f"{degraded_rate:.1f} blocks/s down from {healthy_rate:.1f}")
    victim.start()
    target = max(n.committed() for n in survivors)
    t0 = time.monotonic()
    restarted = devnet.wait(f"v{victim.index} to restart", victim.status, timeout=300)
    restart_s = time.monotonic() - t0
    survivors_next = None
    while victim.committed() < target:
        if survivors_next is None and min(n.committed() for n in survivors) > target:
            survivors_next = time.monotonic() - t0
        if time.monotonic() - t0 > 300:
            raise RuntimeError(f"v{victim.index} did not catch up in 300 s")
        time.sleep(0.05)
    seconds = time.monotonic() - t0
    blocks = target - tip
    log(f"  caught up {blocks:,} blocks in {seconds:.2f} s (restarted in {restart_s:.2f} s)")
    return {
        "timeout_views": stats(views),
        "timeout_views_n": len(views),
        "timeouts_forced": forced,
        "down_s": down_s,
        "healthy_rate": healthy_rate,
        "degraded_rate": degraded_rate,
        "catchup_blocks": blocks,
        "catchup_s": seconds,
        "restart_s": restart_s,
        "replayed": restarted["replayed"],
        "checkpoint": restarted.get("checkpoint", 0),
        "survivors_next_s": survivors_next,
    }


def capture(cmd):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def conditions(genesis_timing):
    cpu = "unknown"
    memory = "unknown"
    if Path("/proc/cpuinfo").exists():
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                cpu = line.split(":", 1)[1].strip()
                break
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal"):
                memory = f"{int(line.split()[1]) / 1024 / 1024:.1f} GiB"
                break
    elif platform.system() == "Darwin":
        cpu = capture(["sysctl", "-n", "machdep.cpu.brand_string"])
        mem = capture(["sysctl", "-n", "hw.memsize"])
        if mem.isdigit():
            memory = f"{int(mem) / 1024**3:.1f} GiB"
    commit = capture(["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"])
    dirty = capture(["git", "-C", str(ROOT), "status", "--porcelain"])
    return {
        "date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC"),
        "commit": commit + (" (with uncommitted changes)" if dirty not in ("", "unknown") else ""),
        "cpu": cpu,
        "cores": os.cpu_count(),
        "memory": memory,
        "os": platform.platform(),
        "rustc": capture(["rustc", "-V"]),
        "timing": genesis_timing,
    }


def verdict(ok):
    return "**pass**" if ok else "**FAIL**"


def report(cond, steps, out, seconds, recovery=None):
    passing = [s for s in steps if s["pass"]]
    best = max(passing, key=lambda s: s["rate"]) if passing else None
    sustained = best["committed_rate"] if best else 0
    # Within capacity: the passing steps and the recovery step; an overload
    # step's finality is reported in the table but not judged (D-110).
    judged = passing + ([recovery] if recovery else [])
    worst_finality = max((s["finality"][99] or 0) for s in judged) if judged else None
    required = required_throughput(cond["cores"])
    best_rate = best["rate"] if best else 0
    checks = [
        ("Sustained throughput (inclusion p99 ≤ 2 s, backlog drained)",
         f"≥ {TARGETS['throughput']:,} tx/s", f"{sustained:,.0f} tx/s",
         sustained >= TARGETS["throughput"]),
        (f"Highest passing step, per host core (D-109; {cond['cores']} cores)",
         f"≥ {required:,} tx/s", f"{best_rate:,} tx/s step", best_rate >= required),
        ("Overload: a step past capacity, then one at half the sustained rate (D-110)",
         "recovers",
         "no step overloaded" if recovery is None else
         f"{recovery['rate']:,} tx/s step {'passed' if recovery['pass'] else 'failed'}",
         recovery is None or recovery["pass"]),
        ("Submission-to-receipt p99 at that rate", "≤ 2,000 ms",
         f"{fmt(best['inclusion'][99]) if best else '–'} ms",
         bool(best) and best["inclusion"][99] <= TARGETS["inclusion_p99_ms"]),
        ("Proposal-to-finality p99, worst step within capacity", "≤ 1,000 ms",
         f"{fmt(worst_finality)} ms",
         worst_finality is not None and worst_finality <= TARGETS["finality_p99_ms"]),
        ("Timed-out views p99, one validator down (D-190: forced, n > 0)", "≤ 2,000 ms",
         "not measured (no view timed out)" if out["timeout_views"][99] is None else
         f"{fmt(out['timeout_views'][99])} ms (n = {out['timeout_views_n']})",
         # D-190: no sample is no evidence, and fails.
         out["timeout_views"][99] is not None
         and out["timeout_views"][99] <= TARGETS["timeout_view_p99_ms"]),
        ("Catch-up of a restarted validator (target: 1,000 blocks)", "≤ 10 s",
         f"{out['catchup_s']:.2f} s for a {out['catchup_blocks']:,}-block gap",
         out["catchup_s"] <= TARGETS["catchup_s"]),
    ]
    lines = [
        "# M4 performance baseline",
        "",
        "Generated by `scripts/bench.py` (decisions D-94 to D-97, D-108 to D-110). This is a dated",
        "snapshot of one machine, not a guarantee; rerun it to compare. Targets were",
        "fixed before the first measurement (D-96).",
        "",
        "## Conditions",
        "",
        "| | |",
        "| --- | --- |",
        f"| Date | {cond['date']} |",
        f"| Commit | `{cond['commit']}` |",
        f"| CPU | {cond['cpu']} ({cond['cores']} logical cores) |",
        f"| Memory | {cond['memory']} |",
        f"| Operating system | {cond['os']} |",
        f"| Compiler | {cond['rustc']}, release build |",
        "| Topology | 4 equal validators, separate processes, one host, loopback TCP |",
        f"| Genesis timing | {cond['timing']} |",
        "| Limits | protocol defaults (10,000 transactions and 4 MiB per block) |",
        f"| Protocol | version {devnet.default_version(cond['app'])}"
        f"{' (D-216: commitments 1 and 2 certified, wallet accounts)' if cond['app'] == 'exchange' else ' (D-174)'}"
        ", 1,000 blocks per epoch: runs cross epoch boundaries |",
        f"| Workload | open-loop `sagittarius-node load`, fresh accounts per step (at least "
        f"256, and rate / 8), {WORKLOAD[cond['app']]}, {seconds} s per step; each "
        "account sends to one of the four validators in order, in batches every 50 ms, and "
        "transactions refused for the nonce window or a full pool are resent with back-off "
        "for up to 30 s (D-108) |",
        "| Faults | none during the throughput steps; then one validator killed (SIGKILL) "
        "and restarted |",
        "",
        "## Results against the targets",
        "",
        "| Measure | Target | Result | |",
        "| --- | --- | --- | --- |",
    ]
    for name, target, result, ok in checks:
        lines.append(f"| {name} | {target} | {result} | {verdict(ok)} |")
    lines += [
        "",
        "## Throughput steps",
        "",
        "Inclusion is submission to receipt: from the receiving node admitting a",
        "transaction to executing it in a finalized block. Finality is from a leader",
        "broadcasting its proposal to finalizing that block. Milliseconds; p50 / p95 / p99.",
        "",
        "| Offered tx/s | Sent | Resent | Rejected | Committed | Committed tx/s | Drained after | "
        "Inclusion p50 / p95 / p99 | Finality p50 / p95 / p99 | Step |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for s in steps + ([recovery] if recovery else []):
        inc, fin = s["inclusion"], s["finality"]
        lines.append(
            f"| {s['rate']:,} | {s['sent']:,} | {s.get('resent', 0):,} | {s['rejected']:,} | "
            f"{s['committed']:,} | "
            f"{s['committed_rate']:,.0f} | {fmt(s['drain_s'], 1)} s | "
            f"{fmt(inc[50])} / {fmt(inc[95])} / {fmt(inc[99])} | "
            f"{fmt(fin[50])} / {fmt(fin[95])} / {fmt(fin[99])} | "
            f"{'pass' if s['pass'] else 'fail'} |"
        )
    tv = out["timeout_views"]
    lines += [
        "",
        "## One validator down, then restarted",
        "",
        f"Without load, all four finalized {out['healthy_rate']:.1f} blocks/s. With one "
        f"validator killed ({out['down_s']:.0f} s), the other three finalized "
        f"{out['degraded_rate']:.2f} blocks/s. Counting the {out['timeouts_forced']} views made "
        f"to time out beforehand (D-190: the validator frozen while it was the next view's "
        f"proposer), {out['timeout_views_n']} timed-out views were measured "
        f"on them, lasting {fmt(tv[50])} / {fmt(tv[95])} / {fmt(tv[99])} ms (p50 / p95 / "
        f"p99). Restarted, the validator resumed from its executor checkpoint at height "
        f"{out['checkpoint']:,}, replayed {out['replayed']:,} finalized blocks above it, and "
        f"was serving again after {out['restart_s']:.2f} s "
        f"and reached the others' tip ({out['catchup_blocks']:,} blocks above its own) "
        f"after {out['catchup_s']:.2f} s"
        + (f"; the others finalized their next block {out['survivors_next_s']:.2f} s after "
           "the restart" if out["survivors_next_s"] is not None else "")
        + ".",
        "",
    ]
    REPORT.parent.mkdir(parents=True, exist_ok=True)
    REPORT.write_text("\n".join(lines))
    log(f"wrote {REPORT.relative_to(ROOT)}")
    return all(ok for *_, ok in checks)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--binary", type=Path, help="use this binary instead of building")
    parser.add_argument("--smoke", action="store_true", help="short run, no targets, no report")
    parser.add_argument("--duration", type=int, default=20, help="seconds per throughput step")
    parser.add_argument("--dir", type=Path, help="working directory (kept)")
    parser.add_argument("--app", choices=["exchange", "key-value"], default="exchange",
                        help="the application genesis names (D-123, D-125)")
    args = parser.parse_args()

    smoke = args.smoke
    binary = args.binary or devnet.build(release=not smoke)
    workdir = args.dir or Path(tempfile.mkdtemp(prefix="sagittarius-bench-"))
    workdir.mkdir(parents=True, exist_ok=True)
    timing = [] if not smoke else devnet.FAST
    rates = [200] if smoke else RATES
    nodes, genesis, _ = devnet.setup(binary.resolve(), workdir.resolve(), timing=timing,
                                     app=args.app, fund=funding(rates))
    for node in nodes:
        node.start()
    ok = True
    try:
        devnet.wait("the validators to finalize", lambda: all(n.committed() >= 3 for n in nodes))
        seconds = 5 if smoke else args.duration
        steps = throughput(binary, genesis, nodes, rates, seconds, judge=not smoke)
        recovery = None
        if not smoke and steps and not steps[-1]["pass"]:
            # D-110: the last step overloaded the cluster; it must recover.
            best = max((s["rate"] for s in steps if s["pass"]), default=RATES[0] * 2)
            log("after the overload step:")
            recovery = throughput(binary, genesis, nodes, [best // 2], seconds,
                                  judge=False, seed_base=2000)[0]
        out = outage(binary, genesis, nodes, nodes[3], 8 if smoke else 90,
                     50 if smoke else TARGETS["catchup_blocks"],
                     probes=1 if smoke else PROBES, attempts=5 if smoke else PROBE_ATTEMPTS)
        if smoke:
            log("smoke run complete")
        else:
            cond = conditions("Δ 250 ms, base 1 s, cap 30 s (defaults)")
            cond["app"] = args.app
            ok = report(cond, steps, out, seconds, recovery)
    except Exception as error:  # noqa: BLE001 - report and fail
        log(f"FAILED: {error}")
        for node in nodes:
            print(f"--- v{node.index} log tail ---\n{node.tail()}", file=sys.stderr)
        ok = None
    finally:
        for node in nodes:
            if node.process and node.process.poll() is None:
                node.process.send_signal(signal.SIGTERM)
        for node in nodes:
            if node.process:
                node.process.wait(timeout=30)
        if not args.dir:
            shutil.rmtree(workdir, ignore_errors=True)
    if ok is None:
        return 1
    if smoke:
        return 0
    log("all targets met" if ok else "some targets missed (see the report)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
