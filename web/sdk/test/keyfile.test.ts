/** D-181: an exported key opens with its passphrase and nothing else. */
import { describe, expect, test } from "bun:test"

import { KeyFileError, decryptKey, encryptKey, publicKeyOf, toHex } from "../src/index.ts"

const seed = new Uint8Array(32).map((_, i) => i + 1)
// Fewer iterations keep the test quick; the format records them.
const FAST = 100_000

describe("key files", () => {
  test("a key round-trips through its file", async () => {
    const file = await encryptKey(seed, "correct horse", FAST)
    expect(file.format).toBe("sagittarius-key")
    expect(file.public_key).toBe(toHex(publicKeyOf(seed)))
    expect(file.ciphertext).not.toContain(toHex(seed))
    expect(await decryptKey(JSON.parse(JSON.stringify(file)), "correct horse")).toEqual(seed)
  })

  test("the default is 600,000 iterations", async () => {
    expect((await encryptKey(seed, "correct horse")).kdf.iterations).toBe(600_000)
  })

  test("a wrong passphrase, an edited file or a weak one is refused", async () => {
    const file = await encryptKey(seed, "correct horse", FAST)
    await expect(decryptKey(file, "wrong horse")).rejects.toThrow("wrong passphrase")
    const other = toHex(publicKeyOf(new Uint8Array(32).fill(9)))
    await expect(decryptKey({ ...file, public_key: other }, "correct horse")).rejects.toThrow(
      "wrong passphrase"
    )
    const flipped = (file.ciphertext[0] === "0" ? "1" : "0") + file.ciphertext.slice(1)
    await expect(decryptKey({ ...file, ciphertext: flipped }, "correct horse")).rejects.toThrow(
      KeyFileError
    )
    await expect(
      decryptKey({ ...file, kdf: { ...file.kdf, iterations: 1_000 } }, "correct horse")
    ).rejects.toThrow("not a Sagittarius key file")
    await expect(decryptKey({ format: "other" }, "x")).rejects.toThrow("not a Sagittarius key file")
    await expect(encryptKey(seed, "short")).rejects.toThrow("at least 8 characters")
  })

  test("a file that opens but holds another key than it names is refused", async () => {
    // Built by hand: another seed, sealed with the named key as its AAD.
    const named = publicKeyOf(seed)
    const salt = new Uint8Array(16).fill(1)
    const iv = new Uint8Array(12).fill(2)
    const subtle = globalThis.crypto.subtle
    const material = await subtle.importKey(
      "raw",
      new TextEncoder().encode("correct horse"),
      "PBKDF2",
      false,
      ["deriveKey"]
    )
    const key = await subtle.deriveKey(
      { name: "PBKDF2", hash: "SHA-256", salt, iterations: FAST },
      material,
      { name: "AES-GCM", length: 256 },
      false,
      ["encrypt"]
    )
    const sealed = await subtle.encrypt(
      { name: "AES-GCM", iv, additionalData: new Uint8Array(named) },
      key,
      new Uint8Array(32).fill(7)
    )
    const file = {
      format: "sagittarius-key",
      version: 1,
      public_key: toHex(named),
      kdf: { name: "PBKDF2-SHA256", iterations: FAST, salt: toHex(salt) },
      cipher: { name: "AES-256-GCM", iv: toHex(iv) },
      ciphertext: toHex(new Uint8Array(sealed)),
    }
    await expect(decryptKey(file, "correct horse")).rejects.toThrow(
      "does not hold the key it names"
    )
  })
})
