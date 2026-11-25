/** E8.6 (D-199): the three marks, and the banner that pauses signing. */
import { afterEach, beforeEach, describe, expect, test } from "bun:test"
import { cleanup, fireEvent, render } from "@testing-library/react"

import { fake, resetFake } from "@/test/fake"

const { VerifiedMark, NodesWord } = await import("./verified-mark")
const { LieBanner } = await import("./lie-banner")

beforeEach(resetFake)
afterEach(cleanup)

describe("the marks", () => {
  test("unverified, verified at a height, and refused, each read as words", () => {
    const view = render(
      <>
        <VerifiedMark mark={{ kind: "unverified" }} />
        <VerifiedMark mark={{ kind: "verified", height: 1_230n }} />
        <VerifiedMark mark={{ kind: "refused", reason: "the node showed 5" }} />
      </>
    )
    const marks = view.getAllByRole("img")
    expect(marks.map((m) => m.getAttribute("data-mark"))).toEqual([
      "unverified",
      "verified",
      "refused",
    ])
    expect(marks.map((m) => m.getAttribute("aria-label"))).toEqual([
      "Unverified: the node's latest word, not yet covered by a certificate",
      "Verified at height 1,230 against the certified state",
      "Refused: the node showed 5",
    ])
    expect(marks[1]!.getAttribute("title")).toBe(
      marks[1]!.getAttribute("aria-label")
    )
  })

  test("what is not proven says so", () => {
    expect(render(<NodesWord />).getByText("The node's word")).toBeDefined()
  })
})

describe("the lie banner", () => {
  test("nothing while no lie was caught", () => {
    expect(render(<LieBanner />).container.innerHTML).toBe("")
  })

  test("a caught lie is an alert; continuing asks first, then confirms", () => {
    fake.trust = {
      ...fake.trust,
      lie: { field: "balance:1", reason: "the node showed 9 at height 120" },
      paused: true,
    }
    const view = render(<LieBanner />)
    const alert = view.getByRole("alert")
    expect(alert.textContent).toContain("The node lied.")
    expect(alert.textContent).toContain("the node showed 9 at height 120")
    expect(alert.textContent).toContain("Signing is paused")
    fireEvent.click(view.getByRole("button", { name: "Continue signing…" }))
    fireEvent.click(view.getByRole("button", { name: "Not now" }))
    expect(fake.trust.confirm).not.toHaveBeenCalled()
    fireEvent.click(view.getByRole("button", { name: "Continue signing…" }))
    fireEvent.click(view.getByRole("button", { name: "Yes, continue" }))
    expect(fake.trust.confirm).toHaveBeenCalledTimes(1)
  })

  test("once the trader continued, it stays as a status, without buttons", () => {
    fake.trust = {
      ...fake.trust,
      lie: { field: "nonce", reason: "x" },
      paused: false,
    }
    const view = render(<LieBanner />)
    expect(view.getByRole("status").textContent).toContain(
      "You chose to continue"
    )
    expect(view.queryAllByRole("button")).toHaveLength(0)
  })
})
