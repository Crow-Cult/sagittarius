/**
 * W1.6 done-when: two traders in two browsers, each with a key made in its
 * browser and funded by the faucet; one rests an ask, the other takes it;
 * both see the fill, and the fill and both balances agree on every node and
 * with what the screens show; the screens pass axe with real data; the maker
 * cancels an order and no node keeps it.
 */
import { expect, test } from "@playwright/test"

import { formatAmount } from "@sagittarius/sdk"

import {
  expectTheme,
  newFundedAccount,
  place,
  sent,
  shownBalance,
  useTheme,
  watchErrors,
} from "./app.ts"
import { scan } from "./axe.ts"
import { agreed } from "./devnet.ts"

const BTC = { decimals: 8 }
const USDC = { decimals: 6 }

test("two browsers trade, and both see the fill on every node", async ({ browser }) => {
  // The maker in light mode, the taker in dark (the default, D-201): the
  // screens with real data are scanned in both.
  const makerContext = await browser.newContext()
  await useTheme(makerContext, "light")
  // The taker in dark mode: the screens with real data are scanned in both.
  const takerContext = await browser.newContext()
  await useTheme(takerContext, "dark")
  const maker = await makerContext.newPage()
  const taker = await takerContext.newPage()
  const makerErrors = watchErrors(maker)
  const takerErrors = watchErrors(taker)
  const errorsOf = () => [...makerErrors, ...takerErrors]

  const makerAccount = await newFundedAccount(maker)
  const takerAccount = await newFundedAccount(taker)
  expect(makerAccount).not.toBe(takerAccount)

  await maker.goto("/markets/0")
  await place(maker, { side: "sell", price: "64,000", size: "0.0003" })
  await expect(sent(maker).first()).toContainText("placed: 0 lots filled, 3 resting")
  await expect(maker.getByRole("table", { name: "Open orders" })).toContainText("64,000.00")

  // W3: the taker buys 2 of the 3 lots at market, within the default 1%.
  await taker.goto("/markets/0")
  await expect(taker.getByRole("table", { name: "Order book" })).toContainText("64,000.00")
  await place(taker, { market: true, side: "buy", size: "0.0002" })
  await expect(sent(taker).first()).toContainText("placed: 2 lots filled, 0 resting")
  // The taker's market order is closed, filled whole, at its worst price.
  const takerHistory = taker.getByRole("table", { name: "Order history" })
  await expect(takerHistory.getByRole("row").filter({ hasText: "64,640.00" })).toContainText(
    "0.0002 / 0.0002filled"
  )

  // The maker's order is partially filled: 2 of 3 lots, its fill listed.
  const makerOpen = maker
    .getByRole("table", { name: "Open orders" })
    .getByRole("row")
    .filter({ hasText: "64,000.00" })
  await expect(makerOpen).toContainText("0.0002 / 0.0003")
  await expect(makerOpen).toContainText("partially filled")
  await makerOpen.getByRole("button", { name: "Fills (1)" }).click()
  const makerFills = maker.getByRole("table", { name: /^Fills of order / })
  await expect(makerFills).toContainText("64,000.00")
  await expect(makerFills).toContainText("0.012800 USDC")
  await expect(makerFills).toContainText("maker")

  // Both see the fill on the tape.
  for (const page of [maker, taker]) {
    const tape = page.getByRole("table", { name: "Recent trades" })
    await expect(
      tape.getByRole("row").filter({ hasText: "64,000.00" }).filter({ hasText: "0.0002" })
    ).toHaveCount(1)
  }

  // The screens with a book, a tape, a chart and orders pass axe (W1.6).
  await maker.goto("/markets/0")
  await place(maker, { side: "sell", price: "65,000", size: "0.0001" })
  await expect(maker.getByRole("table", { name: "Open orders" })).toContainText("65,000.00")
  await taker.goto("/markets/0")
  await place(taker, { side: "buy", price: "63,000", size: "0.0001" })
  await expect(taker.getByRole("table", { name: "Open orders" })).toContainText("63,000.00")
  const found: string[] = []
  for (const [who, page, theme] of [
    ["maker, light", maker, "light"],
    ["taker, dark", taker, "dark"],
  ] as const) {
    for (const path of ["/", "/markets", "/markets/0", "/account"]) {
      await page.goto(path)
      await expectTheme(page, theme)
      if (path === "/") {
        // The landing's ticker shows the trade the two browsers made (W2).
        await expect(page.getByRole("list", { name: "Latest trades" })).toContainText("64,000.00")
      } else {
        await expect(page.getByRole("link", { name: "Account" })).toBeVisible()
      }
      if (path === "/markets/0") {
        await expect(page.getByRole("table", { name: "Recent trades" })).toContainText("64,000.00")
        await expect(page.getByRole("table", { name: "Order book" })).toContainText("63,000.00")
      }
      found.push(...(await scan(page)).map((v) => `${who} ${path}: ${v}`))
    }
  }
  expect(found).toEqual([])

  // Every node holds the same fill, between these two accounts.
  const fills = await agreed((n) => n.accountTrades(makerAccount).then((p) => p.trades))
  expect(fills).toHaveLength(1)
  expect(fills[0]).toMatchObject({
    maker: makerAccount,
    taker: takerAccount,
    takerSide: "bid",
    size: 2n,
  })
  const takerFills = await agreed((n) => n.accountTrades(takerAccount).then((p) => p.trades))
  expect(takerFills.map((t) => t.cursor)).toEqual(fills.map((t) => t.cursor))

  // Fees as the market charges them (0.1% maker, 0.2% taker), each in the
  // asset its payer receives: the taker 0.0002 BTC, the maker 12.80 USDC.
  const fill = fills[0] as (typeof fills)[number]
  expect(fill.takerFee).toBe(40n)
  expect(fill.makerFee).toBe(12_800n)

  // Every node holds the same balances, to the unit, and the account pages
  // show them. Totals count what the later resting orders lock.
  const START_BTC = 100_000_000n
  const START_USDC = 100_000_000_000n
  for (const [page, account, btc, usdc] of [
    [maker, makerAccount, START_BTC - 20_000n, START_USDC + 12_800_000n - fill.makerFee],
    [taker, takerAccount, START_BTC + 20_000n - fill.takerFee, START_USDC - 12_800_000n],
  ] as const) {
    const view = await agreed((n) => n.account(account).then((a) => a.balances))
    const of = (asset: number) => view.find((b) => b.asset === asset)
    const total = (asset: number) => (of(asset)?.available ?? 0n) + (of(asset)?.locked ?? 0n)
    expect(total(0)).toBe(btc)
    expect(total(1)).toBe(usdc)
    await page.goto("/account")
    await expect
      .poll(() => shownBalance(page, "BTC"))
      .toBe(formatAmount(of(0)?.available ?? -1n, BTC))
    await expect
      .poll(() => shownBalance(page, "USDC"))
      .toBe(formatAmount(of(1)?.available ?? -1n, USDC))
  }
  // The maker cancels its other ask, and the rest of the partly filled one,
  // from the browser; no node keeps either.
  await maker.goto("/markets/0")
  const mine = maker.getByRole("table", { name: "Open orders" })
  await mine
    .getByRole("row")
    .filter({ hasText: "65,000.00" })
    .getByRole("button", { name: "Cancel" })
    .click()
  await expect(sent(maker).first()).toContainText(/^Cancel order .*done$/)
  await mine
    .getByRole("row")
    .filter({ hasText: "64,000.00" })
    .getByRole("button", { name: "Cancel rest" })
    .click()
  await expect(sent(maker).first()).toContainText(/^Cancel order .*done$/)
  await expect(sent(maker)).toHaveCount(2)
  await expect(sent(maker).nth(1)).toContainText(/^Cancel order .*done$/)
  await expect(maker.getByText("No open orders in this market.")).toBeVisible()
  // W3: in its history the partly filled order shows what filled. This page
  // was loaded after it was placed, so its size is known only from fills.
  await expect(
    maker.getByRole("table", { name: "Order history" }).getByRole("row").filter({ hasText: "0.0002" })
  ).toContainText("closed")
  expect(await agreed((n) => n.accountOrders(makerAccount).then((p) => p.orders))).toEqual([])
  const unlocked = await agreed((n) => n.account(makerAccount).then((a) => a.balances))
  expect(unlocked.find((b) => b.asset === 0)?.locked).toBe(0n)

  expect(errorsOf()).toEqual([])
  await makerContext.close()
  await takerContext.close()
})
