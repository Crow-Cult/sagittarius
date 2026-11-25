/** Steps in the app, as a trader takes them. */
import { type BrowserContext, type Page, expect } from "@playwright/test"

/** The app opens dark (D-201); a test picks its theme the way a visitor's
 * choice is kept: next-themes' `theme` key in local storage. */
export async function useTheme(context: BrowserContext, theme: "light" | "dark") {
  await context.addInitScript((t) => window.localStorage.setItem("theme", t), theme)
}

/** The page is in `theme`: a scan of the other theme proves nothing. */
export async function expectTheme(page: Page, theme: "light" | "dark") {
  await expect(page.locator("html")).toHaveClass(new RegExp(`\\b${theme}\\b`))
}

/** Fail the test on any console error or uncaught exception in the page. */
export function watchErrors(page: Page, allow: RegExp[] = []): string[] {
  const errors: string[] = []
  page.on("console", (m) => {
    if (m.type() === "error" && !allow.some((a) => a.test(m.text()))) errors.push(m.text())
  })
  page.on("pageerror", (e) => errors.push(`uncaught: ${e.message}`))
  page.on("dialog", (d) => void d.accept())
  return errors
}

/** A new key in this browser, funded by the faucet; its account. */
export async function newFundedAccount(page: Page): Promise<string> {
  await page.goto("/account")
  await page.getByRole("button", { name: "Create a key" }).click()
  await expect(page.getByText("A new key was made in this browser.")).toBeVisible()
  const account = ((await page.locator("p.font-mono").textContent()) ?? "").trim()
  expect(account).toMatch(/^[0-9a-f]{64}$/)
  await page.getByRole("button", { name: "Get devnet funds" }).click()
  await expect(page.getByText(/Devnet funds sent/)).toBeVisible()
  await expect(
    page.getByRole("table", { name: "Balances" }).getByRole("cell", { name: "1.00000000" })
  ).toBeVisible()
  return account
}

export type Order =
  | {
      readonly side: "buy" | "sell"
      readonly price: string
      readonly size: string
      readonly tif?: "gtc" | "ioc" | "post-only"
    }
  | {
      /** W3: immediate or cancel at the best price within the bound. */
      readonly market: true
      readonly side: "buy" | "sell"
      readonly size: string
      readonly slippage?: string
    }

/** Fill in the order form on a market page and send it. */
export async function place(page: Page, order: Order): Promise<void> {
  const label = order.side === "buy" ? "Buy BTC" : "Sell BTC"
  await page.getByRole("group", { name: "Side" }).getByRole("button", { name: label }).click()
  const type = page.getByRole("group", { name: "Order type" })
  if ("market" in order) {
    await type.getByRole("button", { name: "Market" }).click()
    if (order.slippage !== undefined) await page.getByLabel("Slippage bound (%)").fill(order.slippage)
  } else {
    await type.getByRole("button", { name: "Limit" }).click()
    await page.getByLabel("Time in force").selectOption(order.tif ?? "gtc")
    await page.getByLabel("Price (USDC)").fill(order.price)
  }
  await page.getByLabel("Size (BTC)").fill(order.size)
  await page.locator("form button[type=submit]").click()
}

/** The outcomes listed under "Sent from this browser", newest first. */
export function sent(page: Page) {
  return page.locator("ul[aria-live] li")
}

/** The available amount the account page shows for `symbol`. */
export async function shownBalance(page: Page, symbol: string): Promise<string> {
  const row = page
    .getByRole("table", { name: "Balances" })
    .getByRole("row")
    .filter({
      has: page.getByRole("cell", { name: symbol, exact: true }),
    })
  // Cells: the mark (E8.6), the asset, available, in orders.
  return ((await row.getByRole("cell").nth(2).textContent()) ?? "").trim()
}

/** Press Tab until the focused element matches `css` (and `text`, if given). */
export async function tabTo(page: Page, css: string, text?: string): Promise<void> {
  for (let i = 0; i < 60; i++) {
    await page.keyboard.press("Tab")
    const here = await page.evaluate(
      ([css, text]) => {
        const el = document.activeElement
        return Boolean(
          el && el.matches(css) && (text === undefined || el.textContent?.trim() === text)
        )
      },
      [css, text] as const
    )
    if (here) return
  }
  throw new Error(`Tab never reached ${css}${text ? ` "${text}"` : ""}`)
}
