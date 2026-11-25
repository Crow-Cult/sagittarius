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
    fake.wallet = { ...fake.wallet, account: null }
    const view = form()
    expect(
      view
        .getByRole("link", { name: "Create or import a key" })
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
})
