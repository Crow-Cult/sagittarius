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
  await place(maker, { side: "sell", price: "64,000", size: "0.0002" })
  await expect(sent(maker).first()).toContainText("placed: 0 lots filled, 2 resting")
  await expect(maker.getByRole("table", { name: "Open orders" })).toContainText("64,000.00")

  await taker.goto("/markets/0")
  await expect(taker.getByRole("table", { name: "Order book" })).toContainText("64,000.00")
  await place(taker, {
    side: "buy",
    price: "64000",
    size: "0.0002",
    tif: "ioc",
  })
  await expect(sent(taker).first()).toContainText("placed: 2 lots filled, 0 resting")

  // Both see the fill: on the tape, and the maker's order is gone.
  for (const page of [maker, taker]) {
    const tape = page.getByRole("table", { name: "Recent trades" })
    await expect(
      tape.getByRole("row").filter({ hasText: "64,000.00" }).filter({ hasText: "0.0002" })
    ).toHaveCount(1)
  }
  // The maker's only order filled: the list is empty (the table gives way to a line).
  await expect(maker.getByText("No open orders in this market.")).toBeVisible()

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
  // The maker cancels its other ask from the browser; no node keeps it.
  await maker.goto("/markets/0")
  const mine = maker.getByRole("table", { name: "Open orders" })
  await mine
    .getByRole("row")
    .filter({ hasText: "65,000.00" })
    .getByRole("button", { name: "Cancel" })
    .click()
  await expect(sent(maker).first()).toContainText(/^Cancel order .*done$/)
  await expect(maker.getByText("No open orders in this market.")).toBeVisible()
  expect(await agreed((n) => n.accountOrders(makerAccount).then((p) => p.orders))).toEqual([])
  const unlocked = await agreed((n) => n.account(makerAccount).then((a) => a.balances))
  expect(unlocked.find((b) => b.asset === 0)?.locked).toBe(0n)

  expect(errorsOf()).toEqual([])
  await makerContext.close()
  await takerContext.close()
})
