/**
 * JSON with exact integers. The node writes amounts, prices, nonces and
 * heights as JSON numbers up to 2^64 - 1; `JSON.parse` rounds any above
 * 2^53 - 1. This parser reads every integer literal as a `bigint` and every
 * other number as a `number` (D-192: amounts are never `number`).
 */

export type Json = null | boolean | bigint | number | string | Json[] | { [key: string]: Json }

export class JsonError extends Error {
  override name = "JsonError"
}

const WHITESPACE = new Set([" ", "\t", "\n", "\r"])
const NUMBER = /-?(?:0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?/y

export function parseJson(text: string): Json {
  let at = 0

  const fail = (what: string): never => {
    throw new JsonError(`${what} at ${at}`)
  }
  const skip = () => {
    while (at < text.length && WHITESPACE.has(text[at] as string)) at++
  }
  const expect = (literal: string) => {
    if (text.startsWith(literal, at)) at += literal.length
    else fail(`expected ${literal}`)
  }

  function string(): string {
    expect('"')
    let out = ""
    for (;;) {
      const c = text[at++]
      if (c === undefined) return fail("unterminated string")
      if (c === '"') return out
      if (c < " ") return fail("control character in string")
      if (c !== "\\") {
        out += c
        continue
      }
      const e = text[at++]
      switch (e) {
        case '"':
        case "\\":
        case "/":
          out += e
          break
        case "b":
          out += "\b"
          break
        case "f":
          out += "\f"
          break
        case "n":
          out += "\n"
          break
        case "r":
          out += "\r"
          break
        case "t":
          out += "\t"
          break
        case "u": {
          const hex = text.slice(at, at + 4)
          if (!/^[0-9a-fA-F]{4}$/.test(hex)) fail("bad \\u escape")
          out += String.fromCharCode(parseInt(hex, 16))
          at += 4
          break
        }
        default:
          fail("bad escape")
      }
    }
  }

  function value(depth: number): Json {
    if (depth > 64) fail("nested too deeply")
    skip()
    const c = text[at]
    if (c === "{") {
      at++
      const out: { [key: string]: Json } = {}
      skip()
      if (text[at] === "}") {
        at++
        return out
      }
      for (;;) {
        skip()
        const key = string()
        skip()
        expect(":")
        out[key] = value(depth + 1)
        skip()
        if (text[at] === ",") {
          at++
          continue
        }
        expect("}")
        return out
      }
    }
    if (c === "[") {
      at++
      const out: Json[] = []
      skip()
      if (text[at] === "]") {
        at++
        return out
      }
      for (;;) {
        out.push(value(depth + 1))
        skip()
        if (text[at] === ",") {
          at++
          continue
        }
        expect("]")
        return out
      }
    }
    if (c === '"') return string()
    if (text.startsWith("true", at)) return ((at += 4), true)
    if (text.startsWith("false", at)) return ((at += 5), false)
    if (text.startsWith("null", at)) return ((at += 4), null)
    NUMBER.lastIndex = at
    const m = NUMBER.exec(text)
    if (!m) return fail("unexpected character")
    at += m[0].length
    return m[1] === undefined && m[2] === undefined ? BigInt(m[0]) : Number(m[0])
  }

  const out = value(0)
  skip()
  if (at !== text.length) fail("trailing characters")
  return out
}
