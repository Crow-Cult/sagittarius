/**
 * W2 (D-200): the landing at "/" says what Fathom is, shows the devnet live
 * from the node, leads into the app at "/markets", and works from the
 * keyboard. The node-down case is in restart.spec.ts; axe in a11y.spec.ts.
 */
import { type Page, expect, test } from "@playwright/test"

import { expectTheme, tabTo, watchErrors } from "./app.ts"
import { clients, run } from "./devnet.ts"

const GITHUB = "https://github.com/Crow-Cult/sagittarius"

/** The number under a figure's label in the live strip. */
/** Several figures read from one moment of the strip: a poll between two
 * reads would mix two answers. */
async function figures(page: Page, labels: string[]): Promise<bigint[]> {
  const texts = await page
    .getByRole("region", { name: "The Sagittarius devnet, live" })
    .evaluate((strip, wanted) => {
      const dts = Array.from(strip.querySelectorAll("dt"))
      return wanted.map((label) => {
        const dt = dts.find((d) => d.textContent?.trim() === label)
        return dt?.nextElementSibling?.textContent ?? ""
      })
    }, labels)
  return texts.map((t) => BigInt(t.replaceAll(",", "").trim()))
}

async function figure(page: Page, label: string): Promise<bigint> {
  const strip = page.getByRole("region", { name: "The Sagittarius devnet, live" })
  const value = strip.getByText(label, { exact: true }).locator("xpath=following-sibling::dd[1]")
  return BigInt(((await value.textContent()) ?? "").replaceAll(",", "").trim())
}

test("the landing says what Fathom is and shows the devnet live", async ({ page }) => {
  const errors = watchErrors(page)
  await page.goto("/")
  // A first visit opens in Deep Ocean & Ice, the dark theme (D-201).
  await expectTheme(page, "dark")
  await expect(page).toHaveTitle("Fathom · a spot exchange on the Sagittarius network")
  // The headline types itself. A screen reader gets the whole line at once,
  // including while a clause is still being typed (D-201).
  await expect(page.getByRole("heading", { level: 1 })).toHaveAccessibleName(
    "Keep your keys. Check every step."
  )
  for (const section of [
    "How a trade becomes final",
    "What you can check",
    "What is true today",
    "Built to be checked",
    "Where it is going",
  ]) {
    await expect(page.getByRole("heading", { level: 2, name: section })).toBeVisible()
  }
  // Honest about where it runs (D-201).
  await expect(page.getByText("A devnet: assets are for testing and have no value.")).toBeVisible()

  // Live: the finalized height moves, certified trails it, and the node agrees.
  const strip = page.getByRole("region", { name: "The Sagittarius devnet, live" })
  await expect(strip).toContainText(/Finalized height\s*[0-9]/)
  const first = await figure(page, "Finalized height")
  await expect
    .poll(() => figure(page, "Finalized height"), { timeout: 15_000 })
    .toBeGreaterThan(first)
  const [shown, certified] = (await figures(page, [
    "Finalized height",
    "Certified by validators",
  ])) as [bigint, bigint]
  expect(certified).toBeLessThanOrEqual(shown)
  // The page is fresh: it passes what the node had finalized a moment ago,
  // and never what it has not finalized yet. (The chain makes about a
  // hundred blocks a second here, so a fixed lag in heights would test the
  // machine, not the page.)
  const node = clients()[run().appNode]
  const before = (await node?.status())?.committed ?? 0n
  await expect
    .poll(() => figure(page, "Finalized height"), { timeout: 15_000 })
    .toBeGreaterThanOrEqual(before)
  const now = (await node?.status())?.committed ?? 0n
  expect(shown).toBeLessThanOrEqual(now)
  await expect(strip).toContainText(/Epoch\s*[0-9]/)
  await expect(strip).toContainText(/Last BTC\/USDC/)

  // The links: into the app, and to the code.
  await expect(page.getByRole("link", { name: "Read the code" })).toHaveAttribute("href", GITHUB)
  await expect(page.getByRole("link", { name: "GitHub", exact: true })).toHaveAttribute(
    "href",
    GITHUB
  )
  await expect(page.getByRole("link", { name: "Open source on GitHub" })).toHaveAttribute(
    "href",
    GITHUB
  )
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "How it works" })
    .click()
  await expect(page).toHaveURL(/#how$/)
  await expect(page.getByRole("heading", { name: "How a trade becomes final" })).toBeInViewport()
  expect(errors).toEqual([])
})

test("Open the app leads to the markets, and Fathom leads back", async ({ page }) => {
  await page.goto("/")
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Open the app" })
    .click()
  await expect(page).toHaveURL(/\/markets$/)
  await expect(page.getByRole("heading", { name: "Spot markets" })).toBeVisible()
  await expect(page.getByRole("link", { name: "BTC/USDC" }).first()).toBeVisible()
  await expect(page).toHaveTitle("Markets · Fathom")
  await page.getByRole("link", { name: "Fathom", exact: true }).click()
  await expect(page).toHaveURL(/\/$/)
})

test("keyboard: skip to the content, then into the app", async ({ page }) => {
  await page.goto("/")
  await page.keyboard.press("Tab")
  const skip = page.getByRole("link", { name: "Skip to content" })
  await expect(skip).toBeFocused()
  await expect(skip).toBeVisible() // shown when focused
  await page.keyboard.press("Enter")
  await page.keyboard.press("Tab")
  // The next stop is inside the page's content, not the header again.
  const inMain = await page.evaluate(() => Boolean(document.activeElement?.closest("main")))
  expect(inMain).toBe(true)
  await page.goto("/")
  await tabTo(page, "a", "Open the app")
  await page.keyboard.press("Enter")
  await expect(page).toHaveURL(/\/markets$/)
})
