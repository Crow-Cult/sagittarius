/**
 * W4.7 (D-215): Ethereum wallets through the standards themselves.
 * EIP-6963 finds injected wallets; EIP-1193 connects (`eth_requestAccounts`)
 * and signs the SDK's typed data (`eth_signTypedData_v4`). The signature is
 * checked with the SDK before it leaves the browser.
 */
import {
  type ProtocolContext,
  type WalletAction,
  type WalletOp,
  eip712Json,
  ethereumSignature,
  fromHex,
  toHex,
  verifyWalletAction,
} from "@sagittarius/sdk"

import {
  type Connected,
  type Connector,
  WalletDeclined,
  WalletSignatureError,
  safeIcon,
} from "./types"

/** EIP-1193's provider, as far as the app uses it. */
export interface Eip1193Provider {
  request(args: { method: string; params?: unknown[] }): Promise<unknown>
}

interface Announced {
  readonly info: { uuid: string; name: string; icon: string; rdns: string }
  readonly provider: Eip1193Provider
}

function announced(detail: unknown): Announced | undefined {
  if (typeof detail !== "object" || detail === null) return undefined
  const { info, provider } = detail as Partial<Announced>
  if (
    typeof info !== "object" ||
    info === null ||
    typeof info.uuid !== "string" ||
    typeof info.name !== "string" ||
    typeof info.rdns !== "string" ||
    info.rdns.length === 0 ||
    typeof provider?.request !== "function"
  )
    return undefined
  return { info, provider }
}

/** EIP-1193 errors carry a code; 4001 is the user's refusal. */
function declined(error: unknown): boolean {
  return (
    typeof error === "object" &&
    error !== null &&
    (error as { code?: unknown }).code === 4001
  )
}

function address(value: unknown): Uint8Array {
  if (typeof value !== "string" || !/^0x[0-9a-fA-F]{40}$/.test(value))
    throw new Error("the wallet returned no Ethereum address")
  return fromHex(value.slice(2).toLowerCase())
}

export function ethereumConnector(
  info: Announced["info"],
  provider: Eip1193Provider
): Connector {
  const connector: Connector = {
    id: `eip6963:${info.rdns}`,
    name: info.name,
    icon: safeIcon(info.icon),
    scheme: "ethereum",
    async connect(): Promise<Connected> {
      let accounts: unknown
      try {
        accounts = await provider.request({ method: "eth_requestAccounts" })
      } catch (error) {
        if (declined(error)) throw new WalletDeclined("declined in the wallet")
        throw error
      }
      if (!Array.isArray(accounts) || accounts.length === 0)
        throw new Error("the wallet shared no account")
      const owner = { scheme: "ethereum" as const, address: address(accounts[0]) }
      const label = `0x${toHex(owner.address)}`
      return {
        connector,
        owner,
        label,
        async sign(
          context: ProtocolContext,
          nonce: bigint,
          op: WalletOp
        ): Promise<WalletAction> {
          let result: unknown
          try {
            result = await provider.request({
              method: "eth_signTypedData_v4",
              params: [label, eip712Json(context, nonce, op)],
            })
          } catch (error) {
            if (declined(error))
              throw new WalletDeclined("declined in the wallet")
            throw error
          }
          if (typeof result !== "string")
            throw new WalletSignatureError("the wallet returned no signature")
          let signature: Uint8Array
          try {
            signature = ethereumSignature(result)
          } catch {
            throw new WalletSignatureError("the wallet returned no signature")
          }
          const action: WalletAction = {
            wallet: owner,
            nonce,
            op,
            proof: { scheme: "ethereum", signature },
          }
          if (!verifyWalletAction(context, action)) {
            throw new WalletSignatureError(
              "the wallet's signature does not verify: it signed something else, or for another address"
            )
          }
          return action
        },
      }
    },
  }
  return connector
}

/**
 * Follows EIP-6963 announcements: `onChange` gets every wallet so far, one
 * per `rdns` (the newest announcement wins). Returns the unsubscribe.
 */
export function watchEthereum(
  target: Window,
  onChange: (connectors: Connector[]) => void
): () => void {
  const byRdns = new Map<string, Connector>()
  const listener = (event: Event) => {
    const a = announced((event as CustomEvent).detail)
    if (!a) return
    byRdns.set(a.info.rdns, ethereumConnector(a.info, a.provider))
    onChange([...byRdns.values()])
  }
  target.addEventListener("eip6963:announceProvider", listener)
  target.dispatchEvent(new Event("eip6963:requestProvider"))
  return () => target.removeEventListener("eip6963:announceProvider", listener)
}
