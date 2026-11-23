/**
 * An exported key (D-181): the 32-byte Ed25519 seed encrypted with a
 * passphrase, as versioned JSON. PBKDF2-SHA256 (600,000 iterations, a 16-byte
 * salt) derives an AES-256-GCM key; the public key is the cipher's
 * additional data, so a file whose public key was edited does not decrypt.
 * WebCrypto only: the same code in browsers, bun and Node.
 */
import { fromHex, toHex } from "./hex.ts"
import { publicKeyOf } from "./keys.ts"

export const KEY_FILE_FORMAT = "sagittarius-key"
export const PBKDF2_ITERATIONS = 600_000

export interface KeyFile {
  readonly format: typeof KEY_FILE_FORMAT
  readonly version: 1
  readonly public_key: string
  readonly kdf: {
    readonly name: "PBKDF2-SHA256"
    readonly iterations: number
    readonly salt: string
  }
  readonly cipher: { readonly name: "AES-256-GCM"; readonly iv: string }
  readonly ciphertext: string
}

export class KeyFileError extends Error {
  override name = "KeyFileError"
}

const subtle = () => globalThis.crypto.subtle

async function aesKey(passphrase: string, salt: Uint8Array<ArrayBuffer>, iterations: number) {
  const material = await subtle().importKey(
    "raw",
    new TextEncoder().encode(passphrase),
    "PBKDF2",
    false,
    ["deriveKey"]
  )
  return subtle().deriveKey(
    { name: "PBKDF2", hash: "SHA-256", salt, iterations },
    material,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"]
  )
}

function buffer(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(bytes.length)
  out.set(bytes)
  return out
}

export async function encryptKey(
  secretKey: Uint8Array,
  passphrase: string,
  iterations = PBKDF2_ITERATIONS
): Promise<KeyFile> {
  if (secretKey.length !== 32) throw new KeyFileError("a key is 32 bytes")
  if (passphrase.length < 8) throw new KeyFileError("a passphrase of at least 8 characters")
  const salt = globalThis.crypto.getRandomValues(new Uint8Array(16))
  const iv = globalThis.crypto.getRandomValues(new Uint8Array(12))
  const publicKey = publicKeyOf(secretKey)
  const key = await aesKey(passphrase, salt, iterations)
  const sealed = await subtle().encrypt(
    { name: "AES-GCM", iv, additionalData: buffer(publicKey) },
    key,
    buffer(secretKey)
  )
  return {
    format: KEY_FILE_FORMAT,
    version: 1,
    public_key: toHex(publicKey),
    kdf: { name: "PBKDF2-SHA256", iterations, salt: toHex(salt) },
    cipher: { name: "AES-256-GCM", iv: toHex(iv) },
    ciphertext: toHex(new Uint8Array(sealed)),
  }
}

/** The seed in `file`, if `passphrase` opens it and it is the key named. */
export async function decryptKey(file: unknown, passphrase: string): Promise<Uint8Array> {
  const f = file as Partial<KeyFile> | null
  if (
    typeof f !== "object" ||
    f === null ||
    f.format !== KEY_FILE_FORMAT ||
    f.version !== 1 ||
    f.kdf?.name !== "PBKDF2-SHA256" ||
    f.cipher?.name !== "AES-256-GCM" ||
    typeof f.public_key !== "string" ||
    typeof f.ciphertext !== "string" ||
    !Number.isInteger(f.kdf.iterations) ||
    f.kdf.iterations < 100_000
  ) {
    throw new KeyFileError("not a Sagittarius key file")
  }
  const publicKey = buffer(fromHex(f.public_key))
  let plain: ArrayBuffer
  try {
    const key = await aesKey(passphrase, buffer(fromHex(f.kdf.salt)), f.kdf.iterations)
    plain = await subtle().decrypt(
      { name: "AES-GCM", iv: buffer(fromHex(f.cipher.iv)), additionalData: publicKey },
      key,
      buffer(fromHex(f.ciphertext))
    )
  } catch {
    throw new KeyFileError("wrong passphrase, or the file was changed")
  }
  const seed = new Uint8Array(plain)
  if (seed.length !== 32 || toHex(publicKeyOf(seed)) !== f.public_key) {
    throw new KeyFileError("the file does not hold the key it names")
  }
  return seed
}
