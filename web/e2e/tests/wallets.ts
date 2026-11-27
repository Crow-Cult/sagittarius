/** W4.7 (D-215): the test wallets (`wallets/mock-wallets.ts`) in a browser context. */
import { execFileSync } from "node:child_process"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

import type { BrowserContext, Page } from "@playwright/test"

const HERE = dirname(fileURLToPath(import.meta.url))

let bundle: string | undefined

/** The mock wallets, bundled for the browser once per run. */
function script(): string {
  bundle ??= execFileSync(
    "bun",
    ["build", join(HERE, "../wallets/mock-wallets.ts"), "--target=browser", "--format=iife"],
    { encoding: "utf8", maxBuffer: 16 << 20 }
  )
  return bundle
}

export interface TestKeys {
  /** secp256k1 secret, 32 bytes hex. */
  readonly ethereum: string
  /** Ed25519 seed, 32 bytes hex. */
  readonly solana: string
}

/** Both test wallets in every page of `context`, before the app's code. */
export async function withTestWallets(context: BrowserContext, keys: TestKeys): Promise<void> {
  await context.addInitScript(`window.__testWalletKeys = ${JSON.stringify(keys)};\n${script()}`)
}

/** What the wallets would have asked the trader in this page, in order. */
export async function prompts(page: Page): Promise<string[]> {
  return page.evaluate(() => [...window.__testWallets.prompts])
}
