/**
 * W4.7 (D-209, D-215): what the app needs of a wallet, whichever standard
 * reaches it. A wallet only approves and revokes agents; the agent key in
 * this browser signs the trades.
 */
import type {
  ProtocolContext,
  Wallet as Owner,
  WalletAction,
  WalletOp,
} from "@sagittarius/sdk"

export interface SignOptions {
  /** Solana: sign the off-chain message envelope, which Ledger needs, instead of the raw text (D-215). */
  readonly ledger?: boolean
}

/** A wallet found in the page (EIP-6963 or the Wallet Standard). */
export interface Connector {
  /** Stable across visits: `eip6963:<rdns>` or `standard:<name>`. */
  readonly id: string
  readonly name: string
  /** A `data:image/…` URI, or nothing. */
  readonly icon: string | undefined
  readonly scheme: Owner["scheme"]
  /** Asks the wallet for an account (the wallet may prompt). */
  connect(): Promise<Connected>
}

/** A wallet account the trader connected. */
export interface Connected {
  readonly connector: Connector
  readonly owner: Owner
  /** As the wallet shows it: `0x…` or the base58 Solana address. */
  readonly label: string
  /**
   * Has the wallet sign `op` at the account's `nonce`, and checks the
   * signature with the SDK before returning it (D-215).
   */
  sign(
    context: ProtocolContext,
    nonce: bigint,
    op: WalletOp,
    options?: SignOptions
  ): Promise<WalletAction>
}

/** A wallet signed something that does not verify. */
export class WalletSignatureError extends Error {}

/** The trader declined in the wallet. */
export class WalletDeclined extends Error {}

/** Only `data:image/` icons are shown: an icon is the wallet's word (EIP-6963). */
export function safeIcon(icon: unknown): string | undefined {
  return typeof icon === "string" && /^data:image\/[a-z+.-]+[;,]/i.test(icon)
    ? icon
    : undefined
}
