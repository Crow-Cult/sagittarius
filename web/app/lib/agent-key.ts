/**
 * W4.7 (D-215): this browser's agent key for a wallet account. A
 * non-extractable Ed25519 WebCrypto key, kept in IndexedDB under the wallet
 * account's ID: script in the page can have it sign while the page is open,
 * but cannot copy it anywhere.
 */
import type { AgentSigner } from "@sagittarius/sdk"

export interface AgentKey {
  readonly publicKey: Uint8Array
  readonly signer: AgentSigner
}

/** Where keys are kept: IndexedDB in the browser, a map in tests. */
export interface KeyStore {
  get(account: string): Promise<unknown>
  put(account: string, value: StoredKey): Promise<void>
  delete(account: string): Promise<void>
}

export interface StoredKey {
  readonly publicKey: Uint8Array
  readonly privateKey: CryptoKey
}

const ED25519 = { name: "Ed25519" } as const

function agentKey(stored: StoredKey): AgentKey {
  return {
    publicKey: stored.publicKey,
    signer: {
      publicKey: stored.publicKey,
      sign: async (message) =>
        new Uint8Array(
          await crypto.subtle.sign(
            ED25519,
            stored.privateKey,
            message as BufferSource
          )
        ),
    },
  }
}

/** Whether this browser's WebCrypto makes Ed25519 keys (D-215). */
export async function agentKeysSupported(): Promise<boolean> {
  try {
    await crypto.subtle.generateKey(ED25519, false, ["sign"])
    return true
  } catch {
    return false
  }
}

/** A new key, not yet kept: it is kept once its approval commits. */
export async function newAgentKey(): Promise<StoredKey> {
  const pair = (await crypto.subtle.generateKey(ED25519, false, [
    "sign",
    "verify",
  ])) as CryptoKeyPair
  if (pair.privateKey.extractable)
    throw new Error("the browser made an extractable key")
  return {
    publicKey: new Uint8Array(
      await crypto.subtle.exportKey("raw", pair.publicKey)
    ),
    privateKey: pair.privateKey,
  }
}

export async function keepAgentKey(
  store: KeyStore,
  account: string,
  key: StoredKey
): Promise<AgentKey> {
  await store.put(account, key)
  return agentKey(key)
}

export async function loadAgentKey(
  store: KeyStore,
  account: string
): Promise<AgentKey | undefined> {
  const value = await store.get(account)
  if (typeof value !== "object" || value === null) return undefined
  const { publicKey, privateKey } = value as Partial<StoredKey>
  if (
    !(publicKey instanceof Uint8Array) ||
    publicKey.length !== 32 ||
    typeof CryptoKey === "undefined" ||
    !(privateKey instanceof CryptoKey) ||
    privateKey.extractable
  )
    return undefined
  return agentKey({ publicKey, privateKey })
}

export const forgetAgentKey = (store: KeyStore, account: string) =>
  store.delete(account)

/** A database of its own, so the devnet key's (D-181) is untouched. */
const DB = "sagittarius-agents"
const STORE = "keys"

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB, 1)
    request.onupgradeneeded = () => request.result.createObjectStore(STORE)
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error)
  })
}

async function run<T>(
  mode: IDBTransactionMode,
  act: (s: IDBObjectStore) => IDBRequest<T>
): Promise<T> {
  const db = await open()
  try {
    return await new Promise<T>((resolve, reject) => {
      const request = act(db.transaction(STORE, mode).objectStore(STORE))
      request.onsuccess = () => resolve(request.result)
      request.onerror = () => reject(request.error)
    })
  } finally {
    db.close()
  }
}

export const indexedDbKeys: KeyStore = {
  get: (account) => run<unknown>("readonly", (s) => s.get(account)),
  put: async (account, value) => {
    await run("readwrite", (s) => s.put(value, account))
  },
  delete: async (account) => {
    await run("readwrite", (s) => s.delete(account))
  },
}
