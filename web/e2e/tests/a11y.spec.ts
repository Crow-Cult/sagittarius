/**
 * W1.6: every screen passes axe's WCAG 2.0 and 2.1 A and AA rules, light
 * and dark, with and without a key; and a trader can create a key, fund it
 * and place an order with the keyboard alone. W2 adds the landing at "/",
 * the markets at "/markets", and the Fathom theme (dark by default, D-201).
 */
import { type Page, expect, test } from "@playwright/test"

import { expectTheme, sent, tabTo, useTheme } from "./app.ts"
import { scan } from "./axe.ts"

/** Each screen once its data is in. */
const SCREENS: [string, string, (page: Page) => Promise<void>][] = [
  [
    "landing",
    "/",
    (page) =>
      expect(page.getByRole("region", { name: "The Sagittarius devnet, live" })).toContainText(
        /Finalized height\s*[0-9]/
      ),
  ],
  [
    "markets",
    "/markets",
    (page) => expect(page.getByRole("link", { name: "BTC/USDC" }).first()).toBeVisible(),
  ],
  [
    "market",
    "/markets/0",
    (page) => expect(page.getByRole("table", { name: "Order book" })).toBeVisible(),
  ],
  [
    "account",
    "/account",
    (page) => expect(page.getByRole("heading", { name: "Account" })).toBeVisible(),
  ],
  [
    "unknown market",
    "/markets/99",
    (page) => expect(page.getByText(/no market 99|not found/i).first()).toBeVisible(),
  ],
]

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} mode`, () => {
    test.use({ colorScheme: scheme })
    test.beforeEach(async ({ context }) => useTheme(context, scheme))

    test("every screen without a key", async ({ page }) => {
      const found: string[] = []
      for (const [name, path, ready] of SCREENS) {
        await page.goto(path)
        await ready(page)
        await expectTheme(page, scheme)
        found.push(...(await scan(page)).map((v) => `${name}: ${v}`))
      }
      expect(found).toEqual([])
    })

    test("every screen with a key", async ({ page }) => {
      await page.goto("/account")
      await page.getByRole("button", { name: "Create a key" }).click()
      await expect(page.getByText("A new key was made in this browser.")).toBeVisible()
      const found: string[] = []
      for (const [name, path, ready] of SCREENS) {
        await page.goto(path)
        await ready(page)
        await expectTheme(page, scheme)
        found.push(...(await scan(page)).map((v) => `${name}: ${v}`))
      }
      // The order form's other states: sell chosen, and an entry refused.
      await page.goto("/markets/0")
      await page
        .getByRole("group", { name: "Side" })
        .getByRole("button", { name: "Sell BTC" })
        .click()
      await page.getByLabel("Price (USDC)").fill("64000.001")
      await page.getByLabel("Size (BTC)").fill("0.0001")
      await expect(page.getByText("A price is a multiple of 0.01.")).toBeVisible()
      found.push(...(await scan(page)).map((v) => `order form, sell, refused: ${v}`))
      expect(found).toEqual([])
    })
  })
}

test("keyboard only: create a key, fund it and place an order", async ({ page }) => {
  await page.goto("/account")
  await tabTo(page, "button", "Create a key")
  await page.keyboard.press("Enter")
  await expect(page.getByText("A new key was made in this browser.")).toBeVisible()
  await tabTo(page, "button", "Get devnet funds")
  await page.keyboard.press("Enter")
  await expect(
    page.getByRole("table", { name: "Balances" }).getByRole("cell", { name: "1.00000000" })
  ).toBeVisible()

  await tabTo(page, "a", "Markets")
  await page.keyboard.press("Enter")
  await expect(page).toHaveURL(/\/markets$/)
  await tabTo(page, "a", "BTC/USDC")
  await page.keyboard.press("Enter")
  await expect(page).toHaveURL(/\/markets\/0$/)

  await tabTo(page, "button[aria-pressed]", "Sell BTC")
  await page.keyboard.press("Enter")
  await tabTo(page, "#price")
  await page.keyboard.type("70000")
  await tabTo(page, "#size")
  await page.keyboard.type("0.0001")
  await tabTo(page, "#tif")
  await page.keyboard.press("ArrowDown") // gtc → ioc
  await page.keyboard.press("ArrowDown") // ioc → post-only
  await expect(page.locator("#tif")).toHaveValue("post-only")
  await tabTo(page, "form button[type=submit]")
  await page.keyboard.press("Enter")
  await expect(sent(page).first()).toContainText("Sell 0.0001 at 70,000.00 (post-only)")
  await expect(sent(page).first()).toContainText("placed: 0 lots filled, 1 resting")
})
