/**
 * E8.6 (D-197, D-199): the browser checks what the node shows. A funded
 * balance appears at once, unverified, and turns verified once a
 * certificate covers it. Then the app's node lies about it (the liar in
 * front of it inflates the balance in its live answers): the light client
 * catches the contradiction with the certified root, the balance is
 * refused, the screens say the node lied, and nothing is signed until the
 * trader confirms.
 */
import { expect, test } from "@playwright/test"

import { newFundedAccount, watchErrors } from "./app.ts"
import { scan } from "./axe.ts"
import { lie } from "./devnet.ts"

const PAUSED =
  "Signing is paused: the node's answers were refused. Confirm in the banner to continue."

test("a balance turns verified, and a node lying about it is refused", async ({ page }) => {
  const errors = watchErrors(page)
  // Every mark the USDC row shows, in order, from before the key exists,
  // on every page load (funding loads the account page itself).
  await page.addInitScript(() => {
    const seen: string[] = []
    ;(window as unknown as { usdcMarks: string[] }).usdcMarks = seen
    const look = () => {
      const row = Array.from(document.querySelectorAll('table[aria-label="Balances"] tbody tr')).find(
        (r) => r.textContent?.includes("USDC")
      )
      const mark = row?.querySelector("[data-mark]")?.getAttribute("data-mark")
      if (mark && seen[seen.length - 1] !== mark) seen.push(mark)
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
  const seen = await page.evaluate(() => (window as unknown as { usdcMarks: string[] }).usdcMarks)
  expect(seen[0]).toBe("unverified")
  expect(seen).toContain("verified")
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
  } finally {
    await lie(account)
  }
  expect(errors).toEqual([])
})
