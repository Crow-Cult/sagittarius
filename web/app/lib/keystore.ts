"use client"

/**
 * D-181: the devnet key, kept in this browser's IndexedDB and nowhere else.
 * The seed is stored as it is (a devnet key; no passphrase per visit);
 * export it encrypted to keep it (`encryptKey` in the SDK).
 */
const DB = "sagittarius"
const STORE = "keys"
const KEY = "default"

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

export async function loadKey(): Promise<Uint8Array | undefined> {
  const value = await run<unknown>("readonly", (s) => s.get(KEY))
  return value instanceof Uint8Array && value.length === 32 ? value : undefined
}

export async function saveKey(seed: Uint8Array): Promise<void> {
  await run("readwrite", (s) => s.put(seed, KEY))
}

export async function forgetKey(): Promise<void> {
  await run("readwrite", (s) => s.delete(KEY))
}
