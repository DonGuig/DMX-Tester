/**
 * Parses a list of DMX addresses such as "1-10, 15, 20-24" into sorted,
 * unique 1-based addresses. Returns null when the text is not valid.
 */
export function parseAddressList(text: string): number[] | null {
  const found = new Set<number>();
  for (const part of text.split(/[,;]/)) {
    const token = part.trim();
    if (!token) continue;
    const range = token.match(/^(\d+)\s*-\s*(\d+)$/);
    if (range) {
      const a = Number(range[1]);
      const b = Number(range[2]);
      if (a < 1 || b > 512 || a > b) return null;
      for (let i = a; i <= b; i++) found.add(i);
      continue;
    }
    for (const word of token.split(/\s+/)) {
      if (!/^\d+$/.test(word)) return null;
      const n = Number(word);
      if (n < 1 || n > 512) return null;
      found.add(n);
    }
  }
  return [...found].sort((a, b) => a - b);
}

/** The inverse: [1,2,3,7] becomes "1-3, 7". */
export function formatAddressList(addresses: number[]): string {
  const sorted = [...new Set(addresses)].sort((a, b) => a - b);
  const parts: string[] = [];
  for (let i = 0; i < sorted.length; ) {
    let j = i;
    while (j + 1 < sorted.length && sorted[j + 1] === sorted[j] + 1) j++;
    parts.push(j > i ? `${sorted[i]}-${sorted[j]}` : `${sorted[i]}`);
    i = j + 1;
  }
  return parts.join(", ");
}
