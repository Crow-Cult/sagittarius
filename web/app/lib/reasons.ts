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
  }
}
