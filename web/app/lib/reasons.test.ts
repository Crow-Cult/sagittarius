import { describe, expect, test } from "bun:test"
import type { ActionResult } from "@sagittarius/sdk"
import { REASON_TEXT, resultText } from "./reasons"

const order = { height: 7n, txIndex: 0, actionIndex: 0 }

function placed(
  filled: bigint,
  rested: bigint,
  end: "done" | "ioc-cancelled" | "match-limit"
): ActionResult {
  return { kind: "placed", order, filled, rested, fills: [], end }
}

describe("reasons", () => {
  test("placed counts lots in the singular and plural", () => {
    expect(resultText(placed(1n, 0n, "done"))).toBe(
      "placed: 1 lot filled, 0 resting"
    )
    expect(resultText(placed(0n, 2n, "done"))).toBe(
      "placed: 0 lots filled, 2 resting"
    )
    expect(resultText(placed(3n, 0n, "ioc-cancelled"))).toBe(
      "placed: 3 lots filled, 0 resting, rest cancelled (IOC)"
    )
  })

  test("a rejection reads its reason", () => {
    expect(
      resultText({ kind: "rejected", reason: "would-take" } as ActionResult)
    ).toBe("rejected: post-only order would have traded")
    expect(Object.values(REASON_TEXT).every((t) => t.length > 0)).toBe(true)
  })
})
