/**
 * The canonical codec (docs/protocol.md, "Encodings"): big-endian integers,
 * `Bytes = len u32 ‖ bytes`, `Vec<T> = len u32 ‖ T...`, `Option<T> = 0x00 |
 * 0x01 ‖ T`. One encoding per value: decoders read exactly, refuse trailing
 * bytes, and bound every length before allocating (D-192).
 */

export class DecodeError extends Error {
  override name = "DecodeError"
}

const U64_MAX = (1n << 64n) - 1n
const U128_MAX = (1n << 128n) - 1n

export class Writer {
  private readonly parts: Uint8Array[] = []
  private length = 0

  private push(bytes: Uint8Array): this {
    this.parts.push(bytes)
    this.length += bytes.length
    return this
  }

  private int(value: number, size: 1 | 2 | 4): this {
    if (!Number.isInteger(value) || value < 0 || value >= 2 ** (8 * size)) {
      throw new RangeError(`${value} is not a u${8 * size}`)
    }
    const out = new Uint8Array(size)
    const view = new DataView(out.buffer)
    if (size === 1) view.setUint8(0, value)
    else if (size === 2) view.setUint16(0, value)
    else view.setUint32(0, value)
    return this.push(out)
  }

  u8(value: number): this {
    return this.int(value, 1)
  }

  u16(value: number): this {
    return this.int(value, 2)
  }

  u32(value: number): this {
    return this.int(value, 4)
  }

  u64(value: bigint): this {
    if (value < 0n || value > U64_MAX) throw new RangeError(`${value} is not a u64`)
    const out = new Uint8Array(8)
    new DataView(out.buffer).setBigUint64(0, value)
    return this.push(out)
  }

  u128(value: bigint): this {
    if (value < 0n || value > U128_MAX) throw new RangeError(`${value} is not a u128`)
    return this.u64(value >> 64n).u64(value & U64_MAX)
  }

  /** Fixed-length bytes, as they are (keys, IDs, signatures). */
  raw(bytes: Uint8Array, length?: number): this {
    if (length !== undefined && bytes.length !== length) {
      throw new RangeError(`expected ${length} bytes, got ${bytes.length}`)
    }
    return this.push(bytes.slice())
  }

  /** `Bytes`: a u32 length, then the bytes. */
  bytes(bytes: Uint8Array): this {
    return this.u32(bytes.length).raw(bytes)
  }

  /** `Vec<T>`: a u32 count, then each item. */
  seq<T>(items: readonly T[], write: (w: Writer, item: T) => void): this {
    this.u32(items.length)
    for (const item of items) write(this, item)
    return this
  }

  option<T>(value: T | undefined, write: (w: Writer, item: T) => void): this {
    if (value === undefined) return this.u8(0)
    this.u8(1)
    write(this, value)
    return this
  }

  finish(): Uint8Array {
    const out = new Uint8Array(this.length)
    let at = 0
    for (const part of this.parts) {
      out.set(part, at)
      at += part.length
    }
    return out
  }
}

export class Reader {
  private at = 0
  private readonly view: DataView

  constructor(private readonly bytes: Uint8Array) {
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  }

  get remaining(): number {
    return this.bytes.length - this.at
  }

  private take(n: number): number {
    if (n > this.remaining) {
      throw new DecodeError(`needs ${n} bytes at ${this.at}, has ${this.remaining}`)
    }
    const start = this.at
    this.at += n
    return start
  }

  u8(): number {
    return this.view.getUint8(this.take(1))
  }

  u16(): number {
    return this.view.getUint16(this.take(2))
  }

  u32(): number {
    return this.view.getUint32(this.take(4))
  }

  u64(): bigint {
    return this.view.getBigUint64(this.take(8))
  }

  u128(): bigint {
    const high = this.u64()
    return (high << 64n) | this.u64()
  }

  raw(length: number): Uint8Array {
    const start = this.take(length)
    return this.bytes.slice(start, start + length)
  }

  /** `Bytes` of at most `max` bytes (checked before reading them). */
  bytesField(max: number): Uint8Array {
    const length = this.u32()
    if (length > max) throw new DecodeError(`${length} bytes, at most ${max}`)
    return this.raw(length)
  }

  /** `Vec<T>` of at most `max` items (checked before reading them). */
  seq<T>(max: number, read: (r: Reader) => T): T[] {
    const count = this.u32()
    if (count > max) throw new DecodeError(`${count} items, at most ${max}`)
    const out: T[] = []
    for (let i = 0; i < count; i++) out.push(read(this))
    return out
  }

  option<T>(read: (r: Reader) => T): T | undefined {
    const tag = this.u8()
    if (tag === 0) return undefined
    if (tag === 1) return read(this)
    throw new DecodeError(`option tag ${tag}`)
  }

  /** Refuses trailing bytes: one encoding per value. */
  end(): void {
    if (this.remaining !== 0) throw new DecodeError(`${this.remaining} trailing bytes`)
  }
}

/** Decodes all of `bytes` with `read`, refusing trailing bytes. */
export function decodeExact<T>(bytes: Uint8Array, read: (r: Reader) => T): T {
  const reader = new Reader(bytes)
  const value = read(reader)
  reader.end()
  return value
}

export function encode(write: (w: Writer) => void): Uint8Array {
  const writer = new Writer()
  write(writer)
  return writer.finish()
}
