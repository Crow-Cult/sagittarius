/**
 * W1.6: the validator the app reads from is killed while an order is on its
 * way, and started again. The screens say the node is not answering and
 * recover; the order ends placed, or lost and settled by an empty
 * transaction that fills its nonce (D-195), and never runs twice; the next
 * order goes through; every node agrees. Then a loss made certain: with two
 * of four validators paused nothing commits while the app's node is
 * restarted, so it forgets the order, and the filler settles it.
 */
import { type Locator, type Page, expect, test } from "@playwright/test"

import { newFundedAccount, place, sent, watchErrors } from "./app.ts"
import { scan } from "./axe.ts"
import { agreed, kill, pause, restart, resume, run } from "./devnet.ts"

/** Wait for `entry` to match, or fail listing every entry the browser sent. */
async function settles(page: Page, entry: Locator, outcome: RegExp, timeout: number) {
  try {
    await expect(entry).toContainText(outcome, { timeout })
  } catch (error) {
    const all = await sent(page).allTextContents()
    throw new Error(`${String(error)}\nsent from this browser:\n${all.join("\n")}`)
  }
}

test("the app's node restarts while an order is in flight", async ({ page }) => {
  test.setTimeout(240_000)
  // While the node is down the proxy answers 502 and the browser logs the
  // failed fetches; nothing else may reach the console.
  const errors = watchErrors(page, [/502|Bad Gateway|Failed to load resource/])
  const account = await newFundedAccount(page)
  await page.goto("/markets/0")
  await expect(page.getByRole("table", { name: "Order book" })).toBeVisible()
  const notAnswering = page.getByRole("alert").filter({ hasText: "The node is not answering" })

  // 1. Killed right after the order is sent.
  const appNode = run().appNode
  await place(page, { side: "buy", price: "50,000", size: "0.0001" })
  await kill(appNode)
  let down: string[]
  try {
    await expect(notAnswering.first()).toBeVisible()
    // The screen as it is while the node is down passes the same rules.
    down = await scan(page)
    // So does the landing (W2), which says the devnet is not answering.
    const landing = await page.context().newPage()
    await landing.goto("/")
    await expect(
      landing.getByRole("status").filter({ hasText: "The devnet is not answering right now" })
    ).toBeVisible()
    down.push(...(await scan(landing)).map((v) => `landing: ${v}`))
    await landing.close()
    await page.waitForTimeout(2_000)
  } finally {
    // Whatever failed, the later tests get their node back.
    await restart(appNode)
  }
  expect(down).toEqual([])
  await expect(notAnswering).toHaveCount(0, { timeout: 60_000 })

  const first = sent(page).filter({ hasText: "Buy 0.0001 at 50,000.00 (gtc)" })
  await settles(page, first, /placed: 0 lots filled, 1 resting|did not run|it ran/, 60_000)
  const firstText = (await first.textContent()) ?? ""
  console.log(`the order in flight: ${firstText.replace("Buy 0.0001 at 50,000.00 (gtc)", "")}`)
  const resting = await agreed((n) => n.accountOrders(account).then((p) => p.orders))
  expect(resting).toHaveLength(/did not run/.test(firstText) ? 0 : 1)

  // The next order goes through: nothing waits behind a gap.
  await place(page, { side: "buy", price: "50,001", size: "0.0001" })
  await settles(
    page,
    sent(page).filter({ hasText: "50,001.00" }),
    /placed: 0 lots filled, 1 resting/,
    30_000
  )
  const after = await agreed((n) => n.accountOrders(account).then((p) => p.orders))
  expect(after).toHaveLength(resting.length + 1)
  // Two nonces used: the first by the order or its filler, the second by the next.
  expect(await agreed((n) => n.account(account).then((a) => a.nonce))).toBe(2n)

  // 2. A loss made certain. Two of four validators paused: nothing commits.
  // The order reaches the app's node, which is restarted and forgets it;
  // after 20 s without a receipt it is lost and an empty transaction is sent
  // with its nonce (2). When the chain resumes one of the two takes it.
  const [a, b] = [1, 2, 3].filter((i) => i !== appNode) as [number, number]
  const forgotten = sent(page).filter({ hasText: "Buy 0.0001 at 49,000.00 (gtc)" })
  pause(a)
  pause(b)
  try {
    await place(page, { side: "buy", price: "49,000", size: "0.0001" })
    await expect(forgotten).toContainText("in the mempool")
    await kill(appNode)
    await restart(appNode)
    await settles(page, forgotten, /an empty transaction is taking its nonce/, 45_000)
  } finally {
    resume(a)
    resume(b)
  }
  await settles(page, forgotten, /did not run|it ran/, 60_000)
  const didNotRun = /did not run/.test((await forgotten.textContent()) ?? "")
  // One filler settles it: it took the nonce, or the order had (a filler the
  // node dropped for the order's sake is lost and replaced first).
  const fillers = sent(page).filter({ hasText: "Empty transaction for nonce 2" })
  await expect(
    fillers.filter({ hasText: didNotRun ? "took the nonce" : "not needed" })
  ).toHaveCount(1)
  console.log(`the forgotten order: ${didNotRun ? "did not run; a filler took its nonce" : "ran"}`)
  const now = await agreed((n) => n.accountOrders(account).then((p) => p.orders))
  expect(now).toHaveLength(after.length + (didNotRun ? 0 : 1))
  expect(await agreed((n) => n.account(account).then((a) => a.nonce))).toBe(3n)

  // And the account is not wedged: the next order goes through.
  await place(page, { side: "buy", price: "49,001", size: "0.0001" })
  await settles(
    page,
    sent(page).filter({ hasText: "49,001.00" }),
    /placed: 0 lots filled, 1 resting/,
    30_000
  )
  expect(errors).toEqual([])
})
