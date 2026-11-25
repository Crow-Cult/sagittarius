/** W1.6: the account page's key actions and balances. */
import { afterEach, beforeEach, describe, expect, mock, test } from "bun:test"
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react"

import { ACCOUNT, fake, resetFake } from "@/test/fake"

const { AccountPanel } = await import("./account-panel")

beforeEach(resetFake)
afterEach(cleanup)

describe("the account panel", () => {
  test("without a key: create one", async () => {
    fake.wallet = { ...fake.wallet, account: null }
    const view = render(<AccountPanel />)
    expect(view.getByText("No key in this browser yet.")).toBeDefined()
    expect(
      view.queryByRole("button", { name: "Export encrypted key" })
    ).toBeNull()
    fireEvent.click(view.getByRole("button", { name: "Create a key" }))
    await waitFor(() =>
      expect(view.getByRole("status").textContent).toBe(
        "A new key was made in this browser."
      )
    )
    expect(fake.wallet.create).toHaveBeenCalledTimes(1)
  })

  test("balances in whole units, and funding reports its transaction", async () => {
    const view = render(<AccountPanel />)
    expect(view.getByText(ACCOUNT)).toBeDefined()
    const rows = view
      .getByRole("table", { name: "Balances" })
      .querySelectorAll("tbody tr")
    expect([...rows].map((r) => r.textContent)).toEqual([
      "BTC1.000000000.00000000",
      "USDC99,957.4989136.300000",
    ])
    expect(view.getByText("Nonce 3 · 0 open orders")).toBeDefined()
    fireEvent.click(view.getByRole("button", { name: "Get devnet funds" }))
    await waitFor(() =>
      expect(
        view.getByText(/Devnet funds sent \(transaction cdcdcdcdcdcd…\)/)
      ).toBeDefined()
    )
  })

  test("a refused faucet and a refused import are shown as alerts", async () => {
    fake.wallet = {
      ...fake.wallet,
      fund: mock(async () => {
        throw new Error("this account was funded recently")
      }),
      import: mock(async () => {
        throw new Error("wrong passphrase, or the file was changed")
      }),
    }
    const view = render(<AccountPanel />)
    fireEvent.click(view.getByRole("button", { name: "Get devnet funds" }))
    await waitFor(() =>
      expect(view.getByRole("alert").textContent).toBe(
        "this account was funded recently"
      )
    )
    const importButton = view.getByRole("button", {
      name: "Import",
    }) as HTMLButtonElement
    expect(importButton.disabled).toBe(true) // no file chosen yet
    const file = new File(['{"format":"sagittarius-key"}'], "key.json", {
      type: "application/json",
    })
    fireEvent.change(view.getByLabelText("Key file to import"), {
      target: { files: [file] },
    })
    fireEvent.change(
      view.getByLabelText("Passphrase (for export and import)"),
      { target: { value: "not it at all" } }
    )
    fireEvent.click(importButton)
    await waitFor(() =>
      expect(view.getAllByRole("alert").map((a) => a.textContent)).toContain(
        "wrong passphrase, or the file was changed"
      )
    )
    expect(fake.wallet.import).toHaveBeenCalledWith(
      { format: "sagittarius-key" },
      "not it at all"
    )
  })

  test("forgetting asks first, and a no keeps the key", async () => {
    const view = render(<AccountPanel />)
    const confirm = mock(() => false)
    window.confirm = confirm
    fireEvent.click(view.getByRole("button", { name: "Forget key" }))
    await waitFor(() => expect(confirm).toHaveBeenCalledTimes(1))
    expect(fake.wallet.forget).not.toHaveBeenCalled()
    window.confirm = mock(() => true)
    fireEvent.click(view.getByRole("button", { name: "Forget key" }))
    await waitFor(() =>
      expect(view.getByRole("status").textContent).toBe("Forgotten.")
    )
    expect(fake.wallet.forget).toHaveBeenCalledTimes(1)
  })

  test("balances and the nonce carry D-199's marks, and funding waits while paused", () => {
    const marks = () =>
      render(<AccountPanel />)
        .getAllByRole("img")
        .map((m) => m.getAttribute("data-mark"))
    // BTC, USDC, then the nonce: nothing proven yet.
    expect(marks()).toEqual(["unverified", "unverified", "unverified"])
    cleanup()
    // Proven at 118: BTC and the nonce as shown, USDC not (it changed since).
    fake.verification = {
      ...fake.verification,
      account: {
        height: 118n,
        epoch: 0n,
        nonce: 3n,
        balances: [
          { asset: 0, available: 100_000_000n, locked: 0n },
          { asset: 1, available: 1n, locked: 0n },
        ],
      },
      refused: new Map([["nonce", "the node showed nonce 3 at height 118"]]),
    }
    const view = render(<AccountPanel />)
    expect(
      view.getAllByRole("img").map((m) => m.getAttribute("aria-label"))
    ).toEqual([
      "Verified at height 118 against the certified state",
      "Unverified: the node's latest word, not yet covered by a certificate",
      "Refused: the node showed nonce 3 at height 118",
    ])
    cleanup()
    fake.trust = { ...fake.trust, paused: true }
    const paused = render(<AccountPanel />)
    expect(
      (
        paused.getByRole("button", {
          name: "Get devnet funds",
        }) as HTMLButtonElement
      ).disabled
    ).toBe(true)
  })
})
