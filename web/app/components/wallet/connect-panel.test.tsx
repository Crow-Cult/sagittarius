/** W4.7 (D-215): connecting a wallet, approving the agent key, the agents and revoking. */
import { afterEach, beforeEach, describe, expect, mock, test } from "bun:test"
import type { AgentView } from "@sagittarius/sdk"
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react"

import type { Wallet } from "@/lib/wallet"
import type { Connector } from "@/lib/wallets/types"
import { fake, resetFake } from "@/test/fake"

const { ConnectPanel, defaultAgentName } = await import("./connect-panel")
const { AccountPanel } = await import("./account-panel")

beforeEach(resetFake)
afterEach(cleanup)

const DAY = 86_400_000n
const MINE = "cd".repeat(32)
const agent = (key: string, name: string, days = 20n): AgentView => ({
  key,
  name,
  approval: 1n,
  expiresAt: BigInt(Date.now()) + days * DAY,
  nonce: 4n,
})
const connector = (id: string, name: string, scheme: "ethereum" | "solana"): Connector => ({
  id,
  name,
  scheme,
  icon: undefined,
  connect: mock(async () => {
    throw new Error("not in this test")
  }),
})
const session = (scheme: "ethereum" | "solana") => ({
  connectorId: scheme === "ethereum" ? "eip6963:io.metamask" : "standard:Phantom",
  connectorName: scheme === "ethereum" ? "MetaMask" : "Phantom",
  scheme,
  address: "11".repeat(scheme === "ethereum" ? 20 : 32),
  label: scheme === "ethereum" ? `0x${"11".repeat(20)}` : "Base58Address",
  account: "ab".repeat(32),
})

function inWallet(over: Partial<Wallet>, agents: AgentView[] = []) {
  fake.wallet = {
    ...fake.wallet,
    mode: "wallet",
    session: session("ethereum"),
    connected: true,
    agent: { kind: "none", why: "no-key" },
    ...over,
  }
  fake.account = { ...(fake.account as NonNullable<typeof fake.account>), agents }
}

describe("connecting", () => {
  test("lists the wallets found, and connects the one chosen", async () => {
    const list = [connector("eip6963:io.metamask", "MetaMask", "ethereum"), connector("standard:Phantom", "Phantom", "solana")]
    const view = render(<ConnectPanel connectors={list} />)
    const buttons = view.getByRole("list", { name: "Wallets" }).querySelectorAll("button")
    expect([...buttons].map((b) => b.textContent)).toEqual(["Connect MetaMaskEthereum", "Connect PhantomSolana"])
    fireEvent.click(buttons[1] as HTMLButtonElement)
    await waitFor(() => expect(fake.wallet.connect).toHaveBeenCalledWith(list[1]))
  })

  test("without a wallet it says so; the devnet key is offered below", () => {
    const view = render(<AccountPanel />)
    expect(view.getByText(/No wallet found in this browser/)).toBeDefined()
    expect(view.getByText("Devnet key")).toBeDefined()
  })

  test("a remembered wallet that has not answered this visit is reconnected to sign", async () => {
    const metamask = connector("eip6963:io.metamask", "MetaMask", "ethereum")
    inWallet({ connected: false })
    const view = render(<ConnectPanel connectors={[metamask]} />)
    expect(view.getByLabelText("Wallet address").textContent).toBe(`0x${"11".repeat(20)}`)
    expect((view.getByRole("button", { name: "Approve agent key" }) as HTMLButtonElement).disabled).toBe(true)
    fireEvent.click(view.getByRole("button", { name: "Reconnect MetaMask to sign" }))
    await waitFor(() => expect(fake.wallet.connect).toHaveBeenCalledWith(metamask))
    // The devnet key is not offered while a wallet is the account.
    expect(render(<AccountPanel />).queryByText("Devnet key")).toBeNull()
  })
})

describe("the agent key", () => {
  test("approve with a name; a Solana wallet may ask for the Ledger format", async () => {
    inWallet({ session: session("solana") })
    const view = render(<ConnectPanel connectors={[]} />)
    fireEvent.change(view.getByLabelText("Name of this browser's key"), { target: { value: "Desk" } })
    fireEvent.click(view.getByLabelText(/Signing with a Ledger/))
    fireEvent.click(view.getByRole("button", { name: "Approve agent key" }))
    await waitFor(() => expect(fake.wallet.approve).toHaveBeenCalledWith("Desk", { ledger: true }))
    await waitFor(() => expect(view.getByText(/Approved: this browser trades/)).toBeDefined())
  })

  test("an Ethereum wallet has no Ledger option; a refusal is shown", async () => {
    inWallet({
      approve: mock(async () => {
        throw new Error("declined in the wallet")
      }),
    })
    const view = render(<ConnectPanel connectors={[]} />)
    expect(view.queryByLabelText(/Signing with a Ledger/)).toBeNull()
    fireEvent.click(view.getByRole("button", { name: "Approve agent key" }))
    await waitFor(() => expect(view.getByRole("alert").textContent).toBe("declined in the wallet"))
  })

  test("an approved key needs nothing; an expiring or expired one is approved again", () => {
    const mine = agent(MINE, "Laptop")
    inWallet({ agent: { kind: "ready", record: mine, expiring: false }, agentKey: MINE }, [mine])
    let view = render(<ConnectPanel connectors={[]} />)
    expect(view.getByLabelText("Agent key").textContent).toMatch(/approved: orders are signed here/)
    expect(view.queryByRole("button", { name: /Approve/ })).toBeNull()
    cleanup()
    inWallet({ agent: { kind: "ready", record: mine, expiring: true }, agentKey: MINE }, [mine])
    view = render(<ConnectPanel connectors={[]} />)
    expect(view.getByLabelText("Agent key").textContent).toMatch(/expires .*approve it again/)
    expect(view.getByRole("button", { name: "Approve again" })).toBeDefined()
    cleanup()
    inWallet({ agent: { kind: "none", why: "expired" }, agentKey: MINE }, [agent(MINE, "Laptop", -1n)])
    view = render(<ConnectPanel connectors={[]} />)
    expect(view.getByRole("button", { name: "Approve again" })).toBeDefined()
    expect(view.getByText("Expired")).toBeDefined()
  })

  test("with 8 live agents, revoke one first", () => {
    const eight = Array.from({ length: 8 }, (_, i) => agent(`${i}`.padStart(64, "e"), `Device ${i}`))
    inWallet({}, eight)
    const view = render(<ConnectPanel connectors={[]} />)
    expect((view.getByRole("button", { name: "Approve agent key" }) as HTMLButtonElement).disabled).toBe(true)
    expect(view.getByRole("alert").textContent).toMatch(/8 agents already: revoke one first/)
  })

  test("a browser without Ed25519 keys is told to use a devnet key", () => {
    inWallet({ agent: { kind: "unsupported" } })
    const view = render(<ConnectPanel connectors={[]} />)
    expect(view.getByLabelText("Agent key").textContent).toMatch(/can't hold an agent key/)
  })
})

describe("the agents", () => {
  test("each with its mark, this browser's named; revoking signs with the wallet", async () => {
    const mine = agent(MINE, "Laptop")
    const other = agent("ef".repeat(32), "Phone")
    inWallet({ agent: { kind: "ready", record: mine, expiring: false }, agentKey: MINE }, [mine, other])
    fake.verification = {
      ...fake.verification,
      agents: new Map([[MINE, { height: 120n, epoch: 0n, record: { approval: 1n, expiresAt: mine.expiresAt, nonce: 4n, name: "Laptop" } }]]),
    }
    const view = render(<ConnectPanel connectors={[]} />)
    const rows = [...view.getByRole("table", { name: "Agents" }).querySelectorAll("tbody tr")]
    expect(rows.map((r) => r.querySelector("[data-mark]")?.getAttribute("data-mark"))).toEqual(["verified", "unverified"])
    expect(rows[0]?.textContent).toMatch(/^Laptop This browsercdcdcdcd…Until/)
    fireEvent.click(view.getByRole("button", { name: "Revoke Phone" }))
    await waitFor(() => expect(fake.wallet.revoke).toHaveBeenCalledWith("ef".repeat(32), { ledger: false }))
    await waitFor(() => expect(view.getByText("Revoked Phone.")).toBeDefined())
  })

  test("nothing is signed while signing is paused (D-199)", () => {
    inWallet({}, [agent("ef".repeat(32), "Phone")])
    fake.trust = { ...fake.trust, paused: true }
    const view = render(<ConnectPanel connectors={[]} />)
    expect((view.getByRole("button", { name: "Revoke Phone" }) as HTMLButtonElement).disabled).toBe(true)
    expect((view.getByRole("button", { name: "Approve agent key" }) as HTMLButtonElement).disabled).toBe(true)
  })
})

test("a browser's agent is named after it, in safe characters", () => {
  expect(
    defaultAgentName("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/153.0 Safari/537.36")
  ).toBe("Chrome on Linux")
  expect(defaultAgentName("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) Gecko/20100101 Firefox/140.0")).toBe(
    "Firefox on macOS"
  )
  expect(defaultAgentName("curl/8")).toBe("Browser")
})
