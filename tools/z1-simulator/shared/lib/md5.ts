/** Per-round left rotations (RFC 1321). */
const SHIFTS = [
  7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5,
  9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11,
  16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15,
  21,
]

/** floor(|sin(i + 1)| × 2³²). */
const CONSTANTS = Uint32Array.from({ length: 64 }, (_, index) =>
  Math.floor(Math.abs(Math.sin(index + 1)) * 2 ** 32)
)

/**
 * MD5 of bytes as lowercase hex, synchronously: the Z1 checks an uploaded file by it, and the
 * machine core asks for it where Node's crypto answered at once. Not for anything secret.
 */
export function md5Hex(bytes: Uint8Array): string {
  const length = bytes.byteLength
  // The message, a 1 bit, zeros to 56 bytes mod 64, then its length in bits (little-endian).
  const padded = new Uint8Array((((length + 8) >>> 6) + 1) * 64)
  padded.set(bytes)
  padded[length] = 0x80
  const view = new DataView(padded.buffer)
  view.setUint32(padded.length - 8, (length * 8) >>> 0, true)
  view.setUint32(padded.length - 4, Math.floor(length / 0x20000000), true)

  let a0 = 0x67452301
  let b0 = 0xefcdab89
  let c0 = 0x98badcfe
  let d0 = 0x10325476
  const words = new Uint32Array(16)
  for (let block = 0; block < padded.length; block += 64) {
    for (let index = 0; index < 16; index++)
      words[index] = view.getUint32(block + index * 4, true)
    let a = a0
    let b = b0
    let c = c0
    let d = d0
    for (let index = 0; index < 64; index++) {
      let f: number
      let word: number
      if (index < 16) {
        f = (b & c) | (~b & d)
        word = index
      } else if (index < 32) {
        f = (d & b) | (~d & c)
        word = (5 * index + 1) % 16
      } else if (index < 48) {
        f = b ^ c ^ d
        word = (3 * index + 5) % 16
      } else {
        f = c ^ (b | ~d)
        word = (7 * index) % 16
      }
      const sum = (a + f + CONSTANTS[index] + words[word]) >>> 0
      a = d
      d = c
      c = b
      b = (b + ((sum << SHIFTS[index]) | (sum >>> (32 - SHIFTS[index])))) >>> 0
    }
    a0 = (a0 + a) >>> 0
    b0 = (b0 + b) >>> 0
    c0 = (c0 + c) >>> 0
    d0 = (d0 + d) >>> 0
  }
  const digest = new DataView(new ArrayBuffer(16))
  ;[a0, b0, c0, d0].forEach((word, index) =>
    digest.setUint32(index * 4, word, true)
  )
  let hex = ""
  for (let index = 0; index < 16; index++)
    hex += digest.getUint8(index).toString(16).padStart(2, "0")
  return hex
}
