/**
 * W4.7 (D-215): Solana wallets through the Wallet Standard. Those with
 * `standard:connect` and `solana:signMessage` are listed; the approval's
 * canonical text is signed raw, or in the off-chain message envelope when
 * the trader signs with a Ledger. The SDK checks the signature first.
 */
import {
  type ProtocolContext,
  type WalletAction,
  type WalletOp,
  verifyWalletAction,
  solanaMessage,
} from "@sagittarius/sdk"
import { getWallets } from "@wallet-standard/app"
import type { Wallet, WalletAccount } from "@wallet-standard/base"

import {
  type Connected,
  type Connector,
  type SignOptions,
  WalletDeclined,
  WalletSignatureError,
  safeIcon,
} from "./types"

const CONNECT = "standard:connect"
const SIGN_MESSAGE = "solana:signMessage"

type ConnectFeature = {
  connect(input?: { silent?: boolean }): Promise<{
    accounts: readonly WalletAccount[]
  }>
}
type SignMessageFeature = {
  signMessage(
    ...inputs: { account: WalletAccount; message: Uint8Array }[]
  ): Promise<readonly { signedMessage: Uint8Array; signature: Uint8Array }[]>
}

function feature<T>(wallet: Wallet, name: string): T | undefined {
  const f = (wallet.features as Record<string, unknown>)[name]
  return typeof f === "object" && f !== null ? (f as T) : undefined
}

/** Whether a Wallet Standard wallet can approve agents. */
export function usableSolanaWallet(wallet: Wallet): boolean {
  return (
    wallet.chains.some((c) => c.startsWith("solana:")) &&
    typeof feature<ConnectFeature>(wallet, CONNECT)?.connect === "function" &&
    typeof feature<SignMessageFeature>(wallet, SIGN_MESSAGE)?.signMessage ===
      "function"
  )
}

/** A user's refusal, as Solana wallets report it (EIP-1193's code 4001). */
function declined(error: unknown): boolean {
  return (
    typeof error === "object" &&
    error !== null &&
    ((error as { code?: unknown }).code === 4001 ||
      /reject|declin|denied/i.test(String((error as Error).message)))
  )
}

export function solanaConnector(wallet: Wallet): Connector {
  const connector: Connector = {
    id: `standard:${wallet.name}`,
    name: wallet.name,
    icon: safeIcon(wallet.icon),
    scheme: "solana",
    async connect(): Promise<Connected> {
      let accounts: readonly WalletAccount[]
      try {
        accounts = (
          await (feature<ConnectFeature>(wallet, CONNECT) as ConnectFeature).connect()
        ).accounts
      } catch (error) {
        if (declined(error)) throw new WalletDeclined("declined in the wallet")
        throw error
      }
      const account = accounts.find(
        (a) =>
          a.publicKey.length === 32 &&
          a.chains.some((c) => c.startsWith("solana:")) &&
          a.features.includes(SIGN_MESSAGE)
      )
      if (!account)
        throw new Error("the wallet shared no Solana account that signs messages")
      const owner = {
        scheme: "solana" as const,
        address: Uint8Array.from(account.publicKey),
      }
      return {
        connector,
        owner,
        label: account.address,
        async sign(
          context: ProtocolContext,
          nonce: bigint,
          op: WalletOp,
          options: SignOptions = {}
        ): Promise<WalletAction> {
          const format = options.ledger ? "offchain-v1" : "raw-text"
          const message = solanaMessage(context, owner.address, nonce, op, format)
          let output: readonly { signedMessage: Uint8Array; signature: Uint8Array }[]
          try {
            output = await (
              feature<SignMessageFeature>(wallet, SIGN_MESSAGE) as SignMessageFeature
            ).signMessage({ account, message })
          } catch (error) {
            if (declined(error))
              throw new WalletDeclined("declined in the wallet")
            throw error
          }
          const signature = output[0]?.signature
          if (!(signature instanceof Uint8Array) || signature.length !== 64)
            throw new WalletSignatureError("the wallet returned no signature")
          const action: WalletAction = {
            wallet: owner,
            nonce,
            op,
            proof: { scheme: "solana", format, signature: Uint8Array.from(signature) },
          }
          if (!verifyWalletAction(context, action)) {
            throw new WalletSignatureError(
              "the wallet's signature does not verify: it changed the message, or signed with another key"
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
 * Follows the Wallet Standard's registry: `onChange` gets every usable
 * wallet so far. Returns the unsubscribe.
 */
export function watchSolana(onChange: (connectors: Connector[]) => void): () => void {
  const registry = getWallets()
  const emit = () =>
    onChange(registry.get().filter(usableSolanaWallet).map(solanaConnector))
  const off = [registry.on("register", emit), registry.on("unregister", emit)]
  emit()
  return () => off.forEach((f) => f())
}
