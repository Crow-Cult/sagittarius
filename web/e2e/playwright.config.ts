/**
 * W1.6: the web app end to end against a four-validator devnet. The global
 * setup starts the devnet (`scripts/devnet.py --serve`) and the built app
 * (`next start`); the tests share them and run one at a time, in order.
 *
 * Needs the node built in release (`cargo build --release -p
 * sagittarius-node`, or SAGITTARIUS_NODE_BINARY) and the app built
 * (`bun run --cwd app build`).
 */
import { defineConfig, devices } from "@playwright/test"

export default defineConfig({
  testDir: "tests",
  globalSetup: "./global-setup.ts",
  fullyParallel: false,
  workers: 1,
  // One devnet for the whole run, and the faucet allows five mints an hour
  // per address: a retry would hide a flaky test and spend the allowance.
  retries: 0,
  forbidOnly: Boolean(process.env.CI),
  timeout: 120_000,
  expect: { timeout: 30_000 },
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    ...devices["Desktop Chrome"],
    baseURL: process.env.SAGITTARIUS_E2E_URL,
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
})
