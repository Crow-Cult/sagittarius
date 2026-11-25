/**
 * E8.6 (D-197, D-199): the browser checks what the node shows. A funded
 * balance appears at once, unverified, and turns verified once a
 * certificate covers it (E8.7: within 5 s). Then the app's node lies about
 * it (the liar in front of it inflates the balance in its live answers):
 * the light client catches the contradiction with the certified root, the
 * balance is refused, the screens say the node lied, and nothing is signed
 * until the trader confirms. E8.7: so too for a lie about an order, which
 * pauses signing again, and for a forged epoch link.
 */
import { expect, test } from "@playwright/test"

import { newFundedAccount, place, sent, watchErrors } from "./app.ts"
import { scan } from "./axe.ts"
import { clients, forgeLinks, lie, run } from "./devnet.ts"

/** E8.7: an honest value turns verified this soon after it is first shown. */
const VERIFIED_WITHIN_MS = 5_000

const PAUSED =
  "Signing is paused: the node's answers were refused. Confirm in the banner to continue."

test("a balance turns verified, and a node lying about it is refused", async ({ page }) => {
  const errors = watchErrors(page)
  // Every mark the USDC row shows, in order, with its available amount and
  // when, from before the key exists, on every page load (funding loads the
  // account page itself).
  await page.addInitScript(() => {
    const seen: { mark: string; amount: string; at: number }[] = []
    ;(window as unknown as { usdcMarks: typeof seen }).usdcMarks = seen
    const look = () => {
      const row = Array.from(document.querySelectorAll('table[aria-label="Balances"] tbody tr')).find(
        (r) => r.textContent?.includes("USDC")
      )
      const mark = row?.querySelector("[data-mark]")?.getAttribute("data-mark")
      const amount = row?.querySelectorAll("td")[2]?.textContent ?? ""
      const last = seen[seen.length - 1]
      if (mark && (last?.mark !== mark || last.amount !== amount)) {
        seen.push({ mark, amount, at: Date.now() })
      }
    }
    new MutationObserver(look).observe(document, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["data-mark"],
    })
  })
  const account = await newFundedAccount(page)
  const usdc = page
    .getByRole("table", { name: "Balances" })
    .getByRole("row")
    .filter({ has: page.getByRole("cell", { name: "USDC", exact: true }) })
  const mark = usdc.locator("[data-mark]")

  // Live first, then verified (D-199).
  await expect(mark).toHaveAttribute("data-mark", "verified", { timeout: 60_000 })
  await expect(mark).toHaveAttribute("aria-label", /^Verified at height \d/)
  const seen = await page.evaluate(
    () => (window as unknown as { usdcMarks: { mark: string; amount: string; at: number }[] }).usdcMarks
  )
  expect(seen[0]?.mark).toBe("unverified")
  // E8.7: the funded amount, from when it is first shown to verified.
  const shown = seen.find((s) => s.amount !== "" && !/^0\.0+$/.test(s.amount))
  const verified = seen.find((s) => s.mark === "verified" && s.amount === shown?.amount)
  expect(shown, JSON.stringify(seen)).toBeDefined()
  expect(verified, JSON.stringify(seen)).toBeDefined()
  expect((verified?.at ?? 0) - (shown?.at ?? 0)).toBeLessThanOrEqual(VERIFIED_WITHIN_MS)
  // (Next.js keeps a route announcer with the alert role: look for the banner.)
  const banner = page.getByRole("alert").filter({ hasText: "The node lied." })
  await expect(banner).toHaveCount(0)

  // The node lies: a million USDC units more, in its live answers only.
  await lie(account, { asset: 1, add: 1_000_000n })
  try {
    await expect(banner).toBeVisible({ timeout: 90_000 })
    await expect(banner).toContainText("its certified root holds")
    await expect(mark).toHaveAttribute("data-mark", "refused")
    await expect(
      page.getByRole("button", { name: "Get devnet funds" })
    ).toBeDisabled()
    // The screen that says so passes the same accessibility rules.
    expect(await scan(page)).toEqual([])

    // Nothing is signed against its answers until the trader confirms.
    await page.goto("/markets/0")
    await expect(banner).toBeVisible({ timeout: 90_000 })
    await page.getByLabel("Price (USDC)").fill("50,000")
    const submit = page.locator("form button[type=submit]")
    await expect(submit).toBeDisabled()
    await expect(page.getByRole("alert").filter({ hasText: PAUSED })).toBeVisible()
    await page.getByRole("button", { name: "Continue signing…" }).click()
    await page.getByRole("button", { name: "Yes, continue" }).click()
    await expect(page.getByRole("status").filter({ hasText: "You chose to continue" })).toBeVisible()
    await expect(submit).toBeEnabled()

    // E8.7: an order rests, turns verified, and then the node lies about
    // its size: another value refused, so signing pauses again.
    await place(page, { side: "sell", price: "99,000", size: "0.0001" })
    await expect(sent(page).first()).toContainText("resting")
    const row = page.getByRole("table", { name: "Open orders" }).getByRole("row").filter({ hasText: "99,000.00" })
    const orderMark = row.locator("[data-mark]")
    await expect(orderMark).toHaveAttribute("data-mark", "verified", { timeout: 60_000 })
    await lie(account, { order: 3n })
    const orderBanner = page.getByRole("alert").filter({ hasText: "listed an order" })
    await expect(orderBanner).toBeVisible({ timeout: 90_000 })
    await expect(orderMark).toHaveAttribute("data-mark", "refused")
    await expect(submit).toBeDisabled()
    await expect(row.getByRole("button", { name: "Cancel" })).toBeDisabled()
  } finally {
    await lie(account)
  }
  expect(errors).toEqual([])
})

test("a node serving a forged epoch link is refused", async ({ browser }) => {
  // A browser that has nothing cached follows the links from genesis, once
  // the chain is past its first epoch.
  const node = clients()[run().appNode]
  await expect
    .poll(async () => (await node?.status())?.epoch ?? 0n, { timeout: 60_000 })
    .toBeGreaterThan(0n)
  const context = await browser.newContext()
  const page = await context.newPage()
  const errors = watchErrors(page)
  await forgeLinks(true)
  try {
    await page.goto("/account")
    await page.getByRole("button", { name: "Create a key" }).click()
    const banner = page.getByRole("alert").filter({ hasText: "The node lied." })
    await expect(banner).toBeVisible({ timeout: 60_000 })
    await expect(banner).toContainText("epoch link that does not verify")
    // Nothing it shows can be checked: every value is refused.
    const marks = page.locator("[data-mark]")
    await expect(marks.first()).toBeVisible()
    for (const mark of await marks.all()) await expect(mark).toHaveAttribute("data-mark", "refused")
    await expect(page.getByRole("button", { name: "Get devnet funds" })).toBeDisabled()
  } finally {
    await forgeLinks(false)
    await context.close()
  }
  expect(errors).toEqual([])
})
