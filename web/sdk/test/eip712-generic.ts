/**
 * A generic EIP-712 encoder, written apart from `src/wallet.ts`, as a wallet
 * computes the digest from `eth_signTypedData_v4`'s JSON. The SDK's tests
 * check `eip712Json` against it, and the end-to-end suite's mock wallet
 * signs with it (D-215). It covers the types Sagittarius and EIP-712's
 * published example use: strings, bytes, `bytesN`, `uintN`, `address`,
 * `bool` and nested structs.
 */
import { keccak_256 } from "@noble/hashes/sha3.js"

type Field = { name: string; type: string }
type Types = Record<string, Field[]>
export interface TypedData {
  types: Types
  primaryType: string
  domain: Record<string, unknown>
  message: Record<string, unknown>
}

const utf8 = new TextEncoder()

function bytesOf(hex: unknown): Uint8Array {
  if (typeof hex !== "string" || !/^0x([0-9a-fA-F]{2})*$/.test(hex)) throw new Error(`not hex: ${String(hex)}`)
  return Uint8Array.from(hex.slice(2).match(/../g) ?? [], (b) => parseInt(b, 16))
}

function concat(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0))
  let at = 0
  for (const p of parts) {
    out.set(p, at)
    at += p.length
  }
  return out
}

function uint(value: unknown, bits: number): Uint8Array {
  const n = BigInt(value as string | number | bigint)
  if (n < 0n || n >= 1n << BigInt(bits)) throw new Error(`uint${bits} out of range: ${n}`)
  return Uint8Array.from(n.toString(16).padStart(64, "0").match(/../g) as string[], (b) => parseInt(b, 16))
}

function dependencies(types: Types, name: string, found = new Set<string>()): Set<string> {
  if (found.has(name) || !types[name]) return found
  found.add(name)
  for (const f of types[name]) dependencies(types, f.type, found)
  return found
}

function encodeType(types: Types, name: string): string {
  const deps = [...dependencies(types, name)].filter((d) => d !== name).sort()
  return [name, ...deps].map((t) => `${t}(${(types[t] as Field[]).map((f) => `${f.type} ${f.name}`).join(",")})`).join("")
}

function encodeValue(types: Types, type: string, value: unknown): Uint8Array {
  if (types[type]) return hashStruct(types, type, value as Record<string, unknown>)
  if (type === "string") return keccak_256(utf8.encode(value as string))
  if (type === "bytes") return keccak_256(bytesOf(value))
  if (type === "bool") return uint(value ? 1 : 0, 8)
  if (type === "address") {
    const a = bytesOf(value)
    if (a.length !== 20) throw new Error("an address is 20 bytes")
    return concat([new Uint8Array(12), a])
  }
  const fixed = /^bytes([1-9]|[12][0-9]|3[0-2])$/.exec(type)
  if (fixed) {
    const b = bytesOf(value)
    if (b.length !== Number(fixed[1])) throw new Error(`${type}: ${b.length} bytes`)
    return concat([b, new Uint8Array(32 - b.length)])
  }
  const u = /^uint(\d+)$/.exec(type)
  if (u) return uint(value, Number(u[1]))
  throw new Error(`unsupported EIP-712 type ${type}`)
}

export function hashStruct(types: Types, name: string, data: Record<string, unknown>): Uint8Array {
  const fields = types[name] as Field[]
  for (const key of Object.keys(data)) {
    if (!fields.some((f) => f.name === key)) throw new Error(`${name} has no field ${key}`)
  }
  return keccak_256(
    concat([keccak_256(utf8.encode(encodeType(types, name))), ...fields.map((f) => encodeValue(types, f.type, data[f.name]))])
  )
}

/** The digest a wallet signs for `eth_signTypedData_v4`'s JSON. */
export function typedDataDigest(json: string): Uint8Array {
  const data = JSON.parse(json) as TypedData
  if (!data.types.EIP712Domain) throw new Error("no EIP712Domain type")
  return keccak_256(
    concat([
      new Uint8Array([0x19, 0x01]),
      hashStruct(data.types, "EIP712Domain", data.domain),
      hashStruct(data.types, data.primaryType, data.message),
    ])
  )
}
