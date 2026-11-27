/** The pipelined sequencer (W1.5): nonces, and resending only what did not run. */
import { describe, expect, test } from "bun:test"

import { Sequencer } from "../src/index.ts"

const applied = { kind: "applied", results: [{ kind: "done" }] } as const
const gapped = (expected: bigint) => ({ kind: "gapped", expected, got: expected + 1n }) as const
const stale = (expected: bigint) => ({ kind: "stale", expected, got: expected - 1n }) as const

function states<P>(s: Sequencer<P>) {
  return s.list().map((e) => [e.payload, e.state, e.nonce])
}

describe("the sequencer", () => {
  test("nothing goes out before the node's nonce is known", () => {
    const s = new Sequencer<string>()
    s.add("a")
    expect(s.needsNonce()).toBe(true)
    expect(s.take()).toEqual([])
    s.nonceIs(7n)
    expect(s.take()).toEqual([{ id: 1, nonce: 7n, payload: "a" }])
    expect(s.needsNonce()).toBe(false)
  })

  test("transactions are pipelined with consecutive nonces", () => {
    const s = new Sequencer<string>()
    s.nonceIs(0n)
    s.add("a")
    s.add("b")
    expect(s.take().map((t) => t.nonce)).toEqual([0n, 1n])
    s.add("c")
    expect(s.take().map((t) => t.nonce)).toEqual([2n])
    s.submitted(1, "t1")
    s.receipt(1, applied)
    expect(s.get(1)?.state).toBe("done")
    expect(s.get(1)?.txId).toBe("t1")
  })

  test("a gapped one waits until nothing is in flight, then is re-signed first", () => {
    const s = new Sequencer<string>()
    s.nonceIs(5n)
    for (const p of ["a", "b", "c"]) s.add(p)
    s.take()
    s.submitted(1, "t1")
    s.submitted(2, "t2")
    s.submitted(3, "t3")
    // a was dropped (lost); b and c come back gapped.
    s.receipt(2, gapped(5n))
    expect(s.get(2)?.state).toBe("retrying")
    s.add("d")
    expect(s.take()).toEqual([])
    expect(s.needsNonce()).toBe(false) // a and c are still in flight
    s.lost(1, "")
    s.receipt(3, gapped(5n))
    expect(s.needsNonce()).toBe(true)
    s.nonceIs(5n)
    // Re-queued: the old nonce and transaction no longer describe it.
    expect(s.get(2)).toMatchObject({ state: "queued", nonce: undefined, txId: undefined })
    // a's filler keeps nonce 5; the others skip it.
    expect(s.take()).toEqual([
      { id: 5, nonce: 5n, payload: "" },
      { id: 2, nonce: 6n, payload: "b" },
      { id: 3, nonce: 7n, payload: "c" },
      { id: 4, nonce: 8n, payload: "d" },
    ])
    expect(s.get(1)?.state).toBe("lost")
    expect(s.get(2)?.attempts).toBe(2)
  })

  test("stale (another transaction took the nonce) and refused are resent", () => {
    const s = new Sequencer<string>()
    s.nonceIs(0n)
    s.add("a")
    s.add("b")
    s.take()
    s.submitted(1, "t1")
    s.refused(2, "nonce window")
    s.receipt(1, stale(1n))
    expect(s.needsNonce()).toBe(true)
    s.nonceIs(1n)
    expect(s.take()).toEqual([
      { id: 1, nonce: 1n, payload: "a" },
      { id: 2, nonce: 2n, payload: "b" },
    ])
    expect(s.get(2)?.error).toBe("refused: nonce window")
  })

  test("a resend is tried at most three times", () => {
    const s = new Sequencer<string>()
    s.nonceIs(0n)
    s.add("a")
    for (let i = 0; i < 3; i++) {
      const [t] = s.take()
      expect(t?.nonce).toBe(BigInt(i))
      s.submitted(1, `t${i}`)
      s.receipt(1, gapped(0n))
      s.nonceIs(BigInt(i + 1))
    }
    expect(s.get(1)?.state).toBe("failed")
    expect(s.get(1)?.error).toContain("gave up after 3 attempts")
    expect(s.take()).toEqual([])
  })

  test("bad signatures and malformed bodies are final; applied with rejections is done", () => {
    const s = new Sequencer<string>()
    s.nonceIs(0n)
    for (const p of ["a", "b", "c"]) s.add(p)
    s.take()
    s.receipt(1, { kind: "bad-signature" })
    s.receipt(2, { kind: "malformed" })
    s.receipt(3, { kind: "applied", results: [{ kind: "rejected", reason: "would-take" }] })
    expect(states(s)).toEqual([
      ["a", "failed", 0n],
      ["b", "failed", 1n],
      ["c", "done", 2n],
    ])
    expect(s.needsNonce()).toBe(false)
  })

  test("a refused agent is final; its nonce is read again unless it was used (D-212)", () => {
    const s = new Sequencer<string>()
    s.nonceIs(0n)
    for (const p of ["a", "b"]) s.add(p)
    s.take()
    s.receipt(1, { kind: "agent-refused", refusal: "not-permitted" })
    expect(states(s)[0]).toEqual(["a", "failed", 0n])
    expect(s.get(1)?.error).toBe("agent refused: not-permitted")
    expect(s.needsNonce()).toBe(false)
    s.receipt(2, { kind: "agent-refused", refusal: "expired" })
    expect(states(s)[1]).toEqual(["b", "failed", 1n])
    expect(s.needsNonce()).toBe(true)
    s.nonceIs(1n)
    s.add("c")
    expect(s.take()).toEqual([{ id: 3, nonce: 1n, payload: "c" }])
    expect(s.get(2)?.state).toBe("failed")
  })

  test("the node's nonce is not taken again while all is well", () => {
    const s = new Sequencer<string>()
    s.nonceIs(3n)
    s.add("a")
    s.take()
    s.nonceIs(0n)
    s.add("b")
    expect(s.take()[0]?.nonce).toBe(4n)
  })

  test("a lost one is never resent; an empty transaction fills its nonce", () => {
    const s = new Sequencer<string>()
    s.nonceIs(5n)
    for (const p of ["a", "b"]) s.add(p)
    s.take()
    s.submitted(1, "t1")
    s.submitted(2, "t2")
    s.lost(1, "")
    expect(s.get(1)).toMatchObject({ state: "lost", nonce: 5n })
    s.add("c")
    // The filler takes 5; b keeps 6, waiting behind it; c gets 7.
    expect(s.take()).toEqual([
      { id: 3, nonce: 5n, payload: "" },
      { id: 4, nonce: 7n, payload: "c" },
    ])
    expect(s.get(3)?.fills).toBe(1)
    expect(s.needsNonce()).toBe(false) // no resync: nothing failed
    s.submitted(3, "t3")
    s.receipt(3, { kind: "applied", results: [] })
    expect(s.get(3)?.state).toBe("done")
    expect(s.get(1)).toMatchObject({
      state: "failed",
      error: expect.stringContaining("did not run"),
    })
    expect(s.list().filter((e) => e.payload === "a")).toHaveLength(1) // never resent
  })

  test("a stale filler means the lost one's nonce was used: it ran", () => {
    const s = new Sequencer<string>()
    s.nonceIs(0n)
    s.add("a")
    s.take()
    s.submitted(1, "t1")
    s.lost(1, "")
    s.take()
    s.submitted(2, "t2")
    s.receipt(2, stale(1n))
    expect(s.get(2)).toMatchObject({ state: "done", error: expect.stringContaining("not needed") })
    expect(s.get(1)).toMatchObject({ state: "done", error: expect.stringContaining("it ran") })
    expect(s.needsNonce()).toBe(false)
  })

  test("a lost filler is replaced, three times at most", () => {
    const s = new Sequencer<string>()
    s.nonceIs(0n)
    s.add("a")
    s.take()
    s.submitted(1, "t1")
    s.lost(1, "")
    for (let i = 0; i < 3; i++) {
      const [filler] = s.take()
      expect(filler?.nonce).toBe(0n)
      s.submitted(filler?.id as number, `f${i}`)
      s.lost(filler?.id as number, "")
    }
    expect(s.take()).toEqual([])
    expect(
      s
        .list()
        .filter((e) => e.fills === 1)
        .map((e) => e.state)
    ).toEqual(["lost", "lost", "failed"])
    expect(s.get(1)?.error).toBe("the node forgot it, and its nonce could not be filled")
  })

  test("a refused filler is sent again with its nonce, unless the nonce was used", () => {
    const s = new Sequencer<string>()
    s.nonceIs(0n)
    s.add("a")
    s.take()
    s.submitted(1, "t1")
    s.lost(1, "")
    s.take()
    s.refused(2, "node down")
    expect(s.take()).toEqual([])
    expect(s.needsNonce()).toBe(true)
    s.nonceIs(0n)
    expect(s.take()).toEqual([{ id: 2, nonce: 0n, payload: "" }])
    s.refused(2, "node down")
    s.nonceIs(1n) // meanwhile a ran after all
    expect(s.take()).toEqual([])
    expect(s.get(2)?.state).toBe("done")
    expect(s.get(1)).toMatchObject({ state: "done", error: expect.stringContaining("it ran") })
  })
})
