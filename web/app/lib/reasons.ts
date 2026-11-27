import type { ActionResult, Receipt, Reason } from "@sagittarius/sdk"

/** What each refusal code (D-124) means to a trader. */
export const REASON_TEXT: Readonly<Record<Reason, string>> = {
  "unknown-market": "no such market",
  "unknown-asset": "no such asset",
  "too-small": "price is zero or size below the market minimum",
  overflow: "amount too large",
  "too-many-orders": "too many open orders",
  "book-full": "the book is full",
  "would-take": "post-only order would have traded",
  "insufficient-balance": "not enough available balance",
  "unknown-order": "no such resting order",
  "not-owner": "not your order",
  unauthorized: "not allowed for this key",
  "zero-amount": "amount is zero",
  // M9 (D-220): Bond and Unbond.
  "not-operator": "not this validator's operator",
  "insufficient-bond": "not that much bonded",
  "key-removed": "the validator's key was removed for an offence",
}

function lots(n: bigint): string {
  return `${n} ${n === 1n ? "lot" : "lots"}`
}

export function resultText(r: ActionResult): string {
  switch (r.kind) {
    case "done":
      return "done"
    case "rejected":
      return `rejected: ${REASON_TEXT[r.reason]}`
    case "placed": {
      const end =
        r.end === "ioc-cancelled"
          ? ", rest cancelled (IOC)"
          : r.end === "match-limit"
            ? ", rest cancelled (match limit)"
            : ""
      return `placed: ${lots(r.filled)} filled, ${r.rested} resting${end}`
    }
  }
}

export function receiptText(r: Receipt): string {
  switch (r.kind) {
    case "applied":
      return r.results.map(resultText).join("; ")
    case "stale":
      return `stale nonce (expected ${r.expected})`
    case "gapped":
      return `nonce ahead (expected ${r.expected})`
    case "bad-signature":
      return "bad signature"
    case "malformed":
      return "malformed"
    case "set-change":
      return "set change"
    // W4 (D-212): an agent's transaction refused, or what a wallet did.
    case "agent-refused":
      return {
        "unknown-agent": "refused: this key is not an approved agent",
        "other-approval": "refused: the agent was approved again since",
        expired: "refused: the agent's approval expired",
        "not-permitted": "refused: agents only place and cancel orders",
      }[r.refusal]
    case "wallet":
      return {
        approved: "agent approved",
        revoked: "agent revoked",
        "too-many-agents": "refused: the account has 8 agents",
        "unknown-agent": "no such agent to revoke",
        // M9 (D-220): a wallet's Bond and Unbond.
        bonded: "bonded",
        unbonded: "unbonding",
        "not-operator": "refused: not this validator's operator",
        "insufficient-balance": "refused: not enough available balance",
        "insufficient-bond": "refused: not that much bonded",
        "key-removed": "refused: the validator's key was removed for an offence",
        "zero-amount": "refused: amount is zero",
      }[r.outcome]
    // M9 (D-220): entries nodes submit.
    case "registration":
      return `registration: ${r.outcome.replaceAll("-", " ")}`
    case "evidence":
      return `evidence: ${r.outcome.replaceAll("-", " ")}`
  }
}
