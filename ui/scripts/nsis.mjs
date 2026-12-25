// Reads what an NSIS installer carries, because the compression hides it from a plain search.

const SIGNATURE = Buffer.from('efbeadde4e756c6c736f6674496e7374', 'hex');

/** Decodes a raw LZMA stream that starts with its five bytes of properties and has no size. */
export function lzma(input) {
  const props = input[0];
  if (props >= 225) throw new Error('not LZMA');
  const lc = props % 9, rest = (props - lc) / 9, lp = rest % 5, pb = (rest - lp) / 5;
  const probs = (n) => new Uint16Array(n).fill(1024);
  const literal = probs(0x300 << (lc + lp)), isMatch = probs(192), isRep = probs(12), isRepG0 = probs(12),
    isRepG1 = probs(12), isRepG2 = probs(12), isRep0Long = probs(192), slots = probs(256),
    special = probs(128), align = probs(16);
  const coder = () => ({ choice: probs(2), low: probs(128), mid: probs(128), high: probs(256) });
  const lengths = coder(), repLengths = coder();
  let out = Buffer.allocUnsafe(1 << 24), size = 0, at = 10, range = 0xffffffff, code = input.readUInt32BE(6);
  const normalize = () => {
    if (range < 0x1000000) {
      if (at >= input.length) throw new Error('truncated LZMA stream');
      range = (range << 8) >>> 0;
      code = ((code << 8) | input[at++]) >>> 0;
    }
  };
  const bit = (table, i) => {
    normalize();
    const p = table[i], bound = (range >>> 11) * p;
    if (code < bound) { range = bound; table[i] = p + ((2048 - p) >> 5); return 0; }
    range -= bound; code -= bound; table[i] = p - (p >> 5); return 1;
  };
  const tree = (table, base, bits) => {
    let m = 1;
    for (let i = 0; i < bits; i++) m = (m << 1) | bit(table, base + m);
    return m - (1 << bits);
  };
  const reverse = (table, base, bits) => {
    let m = 1, value = 0;
    for (let i = 0; i < bits; i++) { const b = bit(table, base + m); m = (m << 1) | b; value |= b << i; }
    return value;
  };
  const length = (c, pos) =>
    !bit(c.choice, 0) ? tree(c.low, pos << 3, 3) : !bit(c.choice, 1) ? 8 + tree(c.mid, pos << 3, 3) : 16 + tree(c.high, 0, 8);
  let state = 0, r0 = 0, r1 = 0, r2 = 0, r3 = 0;
  for (;;) {
    if (size + 300 > out.length) out = Buffer.concat([out, Buffer.allocUnsafe(out.length)]);
    const pos = size & ((1 << pb) - 1);
    if (!bit(isMatch, (state << 4) + pos)) {
      const before = size ? out[size - 1] : 0;
      const base = 0x300 * (((size & ((1 << lp) - 1)) << lc) + (before >> (8 - lc)));
      let symbol = 1;
      if (state >= 7) {
        let match = out[size - r0 - 1];
        do {
          const expected = match >> 7;
          match = (match << 1) & 0xff;
          const b = bit(literal, base + ((1 + expected) << 8) + symbol);
          symbol = (symbol << 1) | b;
          if (expected !== b) break;
        } while (symbol < 0x100);
      }
      while (symbol < 0x100) symbol = (symbol << 1) | bit(literal, base + symbol);
      out[size++] = symbol & 0xff;
      state = state < 4 ? 0 : state < 10 ? state - 3 : state - 6;
      continue;
    }
    let len;
    if (bit(isRep, state)) {
      if (!bit(isRepG0, state)) {
        if (!bit(isRep0Long, (state << 4) + pos)) {
          state = state < 7 ? 9 : 11;
          out[size] = out[size - r0 - 1];
          size++;
          continue;
        }
      } else {
        let distance;
        if (!bit(isRepG1, state)) distance = r1;
        else {
          if (!bit(isRepG2, state)) distance = r2;
          else { distance = r3; r3 = r2; }
          r2 = r1;
        }
        r1 = r0; r0 = distance;
      }
      len = length(repLengths, pos);
      state = state < 7 ? 8 : 11;
    } else {
      r3 = r2; r2 = r1; r1 = r0;
      len = length(lengths, pos);
      state = state < 7 ? 7 : 10;
      const slot = tree(slots, Math.min(len, 3) << 6, 6);
      if (slot < 4) r0 = slot;
      else {
        const direct = (slot >> 1) - 1;
        const high = ((2 | (slot & 1)) << direct) >>> 0;
        if (slot < 14) r0 = high + reverse(special, high - slot, direct);
        else {
          let value = 0;
          for (let i = 0; i < direct - 4; i++) {
            normalize();
            range >>>= 1;
            if (code >= range) { code -= range; value = value * 2 + 1; } else value *= 2;
          }
          r0 = high + value * 16 + reverse(align, 0, 4);
          if (r0 === 0xffffffff) return out.subarray(0, size);
        }
      }
    }
    if (r0 >= size) throw new Error('damaged LZMA stream');
    for (let i = len + 2; i > 0; i--, size++) out[size] = out[size - r0 - 1];
  }
}

/** Everything that an NSIS installer carries, and what the uninstaller in it carries. */
export function unpack(file, name = 'installer') {
  const parts = [];
  for (let at = file.indexOf(SIGNATURE); at >= 0; at = file.indexOf(SIGNATURE, at + 1)) {
    const start = at + SIGNATURE.length + 8;
    const data = lzma(file.subarray(start));
    const inner = `${name} > payload`;
    parts.push([inner, data], ...unpack(data, inner));
  }
  return parts;
}

/** The programs and libraries in the data of an installer, where the size of each file goes before it. */
export function embedded(data) {
  const found = [];
  for (let at = data.indexOf("MZ", 4); at >= 0; at = data.indexOf("MZ", at + 1)) {
    const size = data.readUInt32LE(at - 4);
    if (size < 256 || at + size > data.length) continue;
    const bytes = data.subarray(at, at + size);
    const header = bytes.readUInt32LE(60);
    if (header + 24 > size || bytes.toString("latin1", header, header + 4) !== "PE\0\0") continue;
    const library = (bytes.readUInt16LE(header + 22) & 0x2000) !== 0;
    found.push({ name: library ? "library" : bytes.includes(SIGNATURE) ? "uninstaller" : "program", bytes });
    at += size - 1;
  }
  return found;
}
