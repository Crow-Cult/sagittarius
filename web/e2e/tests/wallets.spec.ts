/**
 * W4.7 done-when (D-209, D-215): a trader connects an Ethereum or a Solana
 * wallet, approves this browser's agent key once, and trades with no
 * further prompt, after a reload too; every node lists the agent and its
 * orders as the wallet account's, and the light client marks the agent
 * verified; the wallet revokes the agent, every node drops it, and the app
 * stops trading until it is approved again. Both wallets are test wallets
 * backed by test keys (`wallets/mock-wallets.ts`).
 */
import { type Browser, expect, test } from "@playwright/test"

import { toHex, walletAccountId } from "@sagittarius/sdk"
import { ed25519 } from "@noble/curves/ed25519.js"
import { secp256k1 } from "@noble/curves/secp256k1.js"
import { keccak_256 } from "@noble/hashes/sha3.js"

import { place, sent, watchErrors } from "./app.ts"
import { scan } from "./axe.ts"
import { agreed } from "./devnet.ts"
import { prompts, withTestWallets } from "./wallets.ts"

const fromHex = (h: string) => Uint8Array.from(h.match(/../g) ?? [], (b) => parseInt(b, 16))

const CASES = [
  {
    scheme: "ethereum" as const,
    wallet: "Test Ethereum",
    keys: { ethereum: "47".repeat(32), solana: "22".repeat(32) },
    // The faucet limits mints per client address (D-181): each case is its own client.
    client: "10.47.0.1",
    ledger: false,
  },
  {
    scheme: "solana" as const,
    wallet: "Test Solana",
    keys: { ethereum: "48".repeat(32), solana: "23".repeat(32) },
    client: "10.47.0.2",
    // Revoked in the off-chain envelope, as a Ledger signs.
    ledger: true,
  },
]

function accountOf(c: (typeof CASES)[number]): string {
  const address =
    c.scheme === "ethereum"
      ? keccak_256(secp256k1.getPublicKey(fromHex(c.keys.ethereum), false).subarray(1)).slice(12)
      : ed25519.getPublicKey(fromHex(c.keys.solana))
  return toHex(walletAccountId({ scheme: c.scheme, address }))
}

async function context(browser: Browser, c: (typeof CASES)[number]) {
  const ctx = await browser.newContext({ extraHTTPHeaders: { "x-forwarded-for": c.client } })
  await withTestWallets(ctx, c.keys)
  return ctx
}

for (const c of CASES) {
  test(`a ${c.scheme} wallet approves an agent once, trades without prompts, and revokes it`, async ({
    browser,
  }) => {
    const account = accountOf(c)
    const ctx = await context(browser, c)
    const page = await ctx.newPage()
    const errors = watchErrors(page)

    // Connect: the wallet asks once.
    await page.goto("/account")
    await page.getByRole("button", { name: new RegExp(`Connect ${c.wallet}`) }).click()
    await expect(page.getByText(`Account ${account}`)).toBeVisible()
    expect(await prompts(page)).toEqual([`${c.scheme}:connect`])

    // Approve this browser's agent key: the wallet asks once more.
    await page.getByRole("button", { name: "Approve agent key" }).click()
    await expect(page.getByText(/Approved: this browser trades/)).toBeVisible()
    await expect(page.getByLabel("Agent key")).toContainText("approved: orders are signed here")
    const signed = c.scheme === "ethereum" ? "ethereum:sign:ApproveAgent" : "solana:sign:text"
    expect(await prompts(page)).toEqual([`${c.scheme}:connect`, signed])
    const agents = page.getByRole("table", { name: "Agents" })
    await expect(agents).toContainText("This browser")
    // The light client proves the agent's record (D-205, D-214).
    await expect(agents.locator("[data-mark=verified]")).toHaveCount(1)
    expect(await scan(page)).toEqual([])

    // Every node lists the agent.
    const agentKey = (
      await agreed(async (n) => (await n.account(account)).agents.map((a) => a.key))
    )[0] as string
    expect(agentKey).toMatch(/^[0-9a-f]{64}$/)

    // Fund the wallet account, then trade: no prompt.
    await page.getByRole("button", { name: "Get devnet funds" }).click()
    await expect(
      page.getByRole("table", { name: "Balances" }).getByRole("cell", { name: "1.00000000" })
    ).toBeVisible()
    await page.goto("/markets/0")
    await place(page, { side: "buy", price: "1,000", size: "0.0001" })
    await expect(sent(page).first()).toContainText("placed: 0 lots filled, 1 resting")
    await expect(page.getByRole("table", { name: "Open orders" })).toContainText("1,000.00")
    // A new page (each counts its own prompts): none.
    expect(await prompts(page)).toEqual([])

    // After a reload the wallet is not asked at all: the agent key signs.
    await page.reload()
    await place(page, { side: "buy", price: "1,001", size: "0.0001" })
    await expect(sent(page).first()).toContainText("placed: 0 lots filled, 1 resting")
    expect(await prompts(page)).toEqual([])
    // Every node holds both orders as the wallet account's.
    const orders = await agreed(async (n) =>
      (await n.accountOrders(account)).orders.map((o) => [o.owner, o.price])
    )
    expect(orders).toHaveLength(2)
    expect(orders.every(([owner]) => owner === account)).toBe(true)
    // The agent signed them, with its own nonce.
    expect((await agreed(async (n) => (await n.account(account)).agents))[0]?.nonce).toBe(2n)

    // Revoke: reconnect (the wallet asks), then sign the revocation.
    await page.goto("/account")
    await page.getByRole("button", { name: `Reconnect ${c.wallet} to sign` }).click()
    if (c.ledger) await page.getByLabel(/Signing with a Ledger/).check()
    await page.getByRole("button", { name: /^Revoke / }).click()
    await expect(page.getByText(/^Revoked /)).toBeVisible()
    const revoked =
      c.scheme === "ethereum" ? "ethereum:sign:RevokeAgent" : `solana:sign:${c.ledger ? "offchain" : "text"}`
    expect(await prompts(page)).toEqual([`${c.scheme}:connect`, revoked])

    // Every node dropped the agent; the app trades no more until approved again.
    expect(await agreed(async (n) => (await n.account(account)).agents.length)).toBe(0)
    await expect(page.getByLabel("Agent key")).toContainText("Approve an agent key for this browser")
    await page.goto("/markets/0")
    await expect(page.getByText(/Approve an agent key for this browser on the account page/)).toBeVisible()
    await expect(page.getByLabel("Price (USDC)")).toHaveCount(0)

    expect(errors).toEqual([])
    await ctx.close()
  })
}
