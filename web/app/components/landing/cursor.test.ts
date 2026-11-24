/** W2: the landing orders fills newest first by their cursor (D-134). */
import { describe, expect, test } from "bun:test"
import type { Trade } from "@sagittarius/sdk"

import { newestFirst } from "./cursor"

const at = (cursor: string) => ({ cursor }) as Trade

describe("the landing's trades", () => {
  test("newest first, comparing each cursor field as a number", () => {
    const sorted = ["9.0.0.0", "10.0.0.0", "10.2.0.1", "10.2.0.0", "10.11.0.0"]
      .map(at)
      .sort(newestFirst)
      .map((t) => t.cursor)
    expect(sorted).toEqual([
      "10.11.0.0",
      "10.2.0.1",
      "10.2.0.0",
      "10.0.0.0",
      "9.0.0.0",
    ])
  })
})
