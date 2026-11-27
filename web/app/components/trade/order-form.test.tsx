/** W1.6: the order form's validation, totals and what it sends. */
import { afterEach, beforeEach, describe, expect, mock, test } from "bun:test"
import { cleanup, fireEvent, render } from "@testing-library/react"

import { MARKET, UNITS, fake, resetFake } from "@/test/fake"

mock.module("next/link", () => ({
  default: ({
    href,
    children,
    ...rest
  }: {
    href: string
    children: React.ReactNode
  }) => (
    <a href={href} {...rest}>
      {children}
    </a>
  ),
}))
const { OrderForm } = await import("./order-form")

function form(minLots = 1n) {
  return render(
    <OrderForm
      market={0}
      units={UNITS}
      minLots={minLots}
      takerFeeBps={MARKET.takerFeeBps}
    />
  )
}

beforeEach(resetFake)
afterEach(cleanup)

describe("the order form", () => {
  test("without a key it points to the account page", () => {
    fake.wallet = {
      ...fake.wallet,
      account: null,
      blocked: "Create or import a key, or connect a wallet, to trade",
    }
    const view = form()
    expect(
      view
        .getByRole("link", { name: "Connect a wallet, or create or import a key" })
        .getAttribute("href")
    ).toBe("/account")
    expect(view.queryByLabelText("Price (USDC)")).toBeNull()
  })

  test("a wallet without an approved agent points to the account page (W4.7)", () => {
    fake.wallet = {
      ...fake.wallet,
      mode: "wallet",
      blocked:
        "Approve an agent key for this browser on the account page to trade",
    }
    const view = form()
    expect(view.getByText(/Approve an agent key for this browser/)).toBeTruthy()
    expect(
      view
        .getByRole("link", { name: "Go to the account page" })
        .getAttribute("href")
    ).toBe("/account")
    expect(view.queryByLabelText("Price (USDC)")).toBeNull()
  })

  test("a buy shows its total, the taker fee rounded up, and sends exact units", () => {
    const view = form()
    expect(view.getByText("Available 99,957.498913 USDC")).toBeDefined()
    fireEvent.change(view.getByLabelText("Price (USDC)"), {
      target: { value: "64,000.01" },
    })
    fireEvent.change(view.getByLabelText("Size (BTC)"), {
      target: { value: "0.0003" },
    })
    // 64,000.01 × 0.0003 = 19.200003 USDC; 0.2% = 0.0384000060 → 0.038401 up.
    expect(view.getByText("19.200003 USDC")).toBeDefined()
    expect(view.getByText("0.038401 USDC")).toBeDefined()
    const submit = view.container.querySelector(
      "button[type=submit]"
    ) as HTMLButtonElement
    expect(submit.textContent).toBe("Buy BTC")
    fireEvent.click(submit)
    expect(fake.wallet.submitted).toEqual([
      [
        {
          kind: "place",
          market: 0,
          side: "bid",
          price: 6_400_001n,
          size: 3n,
          tif: "gtc",
        },
      ],
    ])
  })

  test("a sell shows the base balance and sends its side and time in force", () => {
    const view = form()
    fireEvent.click(
      view
        .getByRole("group", { name: "Side" })
        .querySelectorAll("button")[1] as HTMLElement
    )
    expect(view.getByText("Available 1.00000000 BTC")).toBeDefined()
    fireEvent.change(view.getByLabelText("Time in force"), {
      target: { value: "post-only" },
    })
    fireEvent.change(view.getByLabelText("Price (USDC)"), {
      target: { value: "70000" },
    })
    fireEvent.submit(
      view.getByLabelText("Price (USDC)").closest("form") as HTMLFormElement
    )
    expect(fake.wallet.submitted).toEqual([
      [
        {
          kind: "place",
          market: 0,
          side: "ask",
          price: 7_000_000n,
          size: 1n,
          tif: "post-only",
        },
      ],
    ])
  })

  test("entries it cannot send are refused, in sentences, and nothing is sent", () => {
    const view = form(2n)
    const price = view.getByLabelText("Price (USDC)")
    const size = view.getByLabelText("Size (BTC)")
    const submit = () =>
      fireEvent.submit(price.closest("form") as HTMLFormElement)
    const alert = () => view.getByRole("alert").textContent
    const button = () =>
      (view.container.querySelector("button[type=submit]") as HTMLButtonElement)
        .disabled

    fireEvent.change(price, { target: { value: "64000.001" } })
    expect(alert()).toBe("A price is a multiple of 0.01.")
    fireEvent.change(price, { target: { value: "abc" } })
    expect(alert()).toBe("Not a number: abc.")
    fireEvent.change(price, { target: { value: "0" } })
    expect(alert()).toBe("Enter a price above zero.")
    fireEvent.change(price, { target: { value: "64000" } })
    fireEvent.change(size, { target: { value: "0.00015" } })
    expect(alert()).toBe("A size is a multiple of 0.0001.")
    fireEvent.change(size, { target: { value: "0.0001" } })
    expect(alert()).toBe("The smallest order is 0.0002 BTC.")
    expect(
      view.getByLabelText("Price (USDC)").getAttribute("aria-invalid")
    ).toBeNull()
    expect(button()).toBe(true)
    submit()
    fireEvent.change(size, { target: { value: "0" } })
    expect(alert()).toBe("Enter a size above zero.")
    expect(view.getByLabelText("Size (BTC)").getAttribute("aria-invalid")).toBe(
      "true"
    )
    submit()
    expect(fake.wallet.submitted).toEqual([])
  })

  test("without the chain context it cannot sign, and says why", () => {
    fake.wallet = {
      ...fake.wallet,
      context: undefined,
      contextError: new Error("the chain is not configured"),
    }
    const view = form()
    fireEvent.change(view.getByLabelText("Price (USDC)"), {
      target: { value: "64000" },
    })
    expect(view.getByRole("alert").textContent).toBe(
      "Cannot sign: the chain is not configured"
    )
    expect(
      (view.container.querySelector("button[type=submit]") as HTMLButtonElement)
        .disabled
    ).toBe(true)
  })

  test("while signing is paused nothing is sent, and the form says why", () => {
    fake.trust = {
      ...fake.trust,
      lie: { field: "balance:1", reason: "x" },
      paused: true,
    }
    const view = form()
    fireEvent.change(view.getByLabelText("Price (USDC)"), {
      target: { value: "64,000" },
    })
    const submit = view.container.querySelector(
      "button[type=submit]"
    ) as HTMLButtonElement
    expect(submit.disabled).toBe(true)
    fireEvent.submit(submit.closest("form") as HTMLFormElement)
    expect(fake.wallet.submitted).toEqual([])
    expect(view.getByRole("alert").textContent).toBe(
      "Signing is paused: the node's answers were refused. Confirm in the banner to continue."
    )
  })

  test("W3: a market buy is immediate or cancel at the best ask plus the slippage bound", () => {
    const view = form()
    fireEvent.click(view.getByRole("button", { name: "Market" }))
    expect(view.queryByLabelText("Price (USDC)")).toBeNull()
    expect(view.queryByLabelText("Time in force")).toBeNull()
    // Best ask 64,000.00; 1% above: 64,640.00.
    expect(view.getByText("64,640.00 USDC")).toBeDefined()
    fireEvent.change(view.getByLabelText("Size (BTC)"), {
      target: { value: "0.0002" },
    })
    fireEvent.click(
      view.container.querySelector("button[type=submit]") as HTMLButtonElement
    )
    expect(fake.wallet.submitted).toEqual([
      [
        {
          kind: "place",
          market: 0,
          side: "bid",
          price: 6_464_000n,
          size: 2n,
          tif: "ioc",
        },
      ],
    ])
    // A wider bound, and a bound out of range.
    fireEvent.change(view.getByLabelText("Slippage bound (%)"), {
      target: { value: "2.5" },
    })
    expect(view.getByText("65,600.00 USDC")).toBeDefined()
    fireEvent.change(view.getByLabelText("Slippage bound (%)"), {
      target: { value: "60" },
    })
    expect(view.getByRole("alert").textContent).toBe(
      "Enter a slippage bound from 0.01% to 50%."
    )
  })

  test("W3: a market sell with no bids to sell to cannot be sent", () => {
    fake.book = { ...(fake.book as NonNullable<typeof fake.book>), bids: [] }
    const view = form()
    fireEvent.click(view.getByRole("button", { name: /^Sell/ }))
    fireEvent.click(view.getByRole("button", { name: "Market" }))
    expect(view.getByRole("alert").textContent).toBe(
      "There are no bids to sell to."
    )
    expect(
      (view.container.querySelector("button[type=submit]") as HTMLButtonElement)
        .disabled
    ).toBe(true)
  })

  test("W3: sizes from a share of the balance, in whole lots", () => {
    const view = form()
    const size = () =>
      (view.getByLabelText("Size (BTC)") as HTMLInputElement).value
    // A buy needs a price first.
    expect(
      (view.getByRole("button", { name: "50%" }) as HTMLButtonElement).disabled
    ).toBe(true)
    fireEvent.change(view.getByLabelText("Price (USDC)"), {
      target: { value: "64,000" },
    })
    // Half of 99,957.498913 USDC at 6.4 USDC a lot: 7,809 lots.
    fireEvent.click(view.getByRole("button", { name: "50%" }))
    expect(size()).toBe("0.7809")
    // A quarter of 1 BTC.
    fireEvent.click(view.getByRole("button", { name: /^Sell/ }))
    fireEvent.click(view.getByRole("button", { name: "25%" }))
    expect(size()).toBe("0.2500")
  })
})
