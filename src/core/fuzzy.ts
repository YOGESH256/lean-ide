// Subsequence fuzzy matcher. Scores prefer: consecutive matches, matches at word starts,
// and shorter targets. Runs well under a millisecond per candidate; the palette budget is 50 ms.

export interface FuzzyResult {
  score: number;
  /** Indices of matched characters in the target, for highlighting. */
  positions: number[];
}

export function fuzzyMatch(query: string, target: string): FuzzyResult | null {
  if (!query) return { score: 0, positions: [] };
  const q = query.toLowerCase();
  const t = target.toLowerCase();
  const positions: number[] = [];
  let score = 0;
  let ti = 0;
  let prev = -2;
  for (let qi = 0; qi < q.length; qi++) {
    const ch = q[qi];
    const idx = t.indexOf(ch, ti);
    if (idx === -1) return null;
    positions.push(idx);
    // Consecutive characters score higher than scattered ones.
    if (idx === prev + 1) score += 4;
    // Matching the start of a word is a strong signal.
    if (idx === 0 || /[\s\-_:/.]/.test(t[idx - 1])) score += 3;
    else score += 1;
    prev = idx;
    ti = idx + 1;
  }
  // Prefer shorter targets and earlier first match.
  score -= positions[0] * 0.1;
  score -= t.length * 0.02;
  return { score, positions };
}

export function highlight(target: string, positions: number[]): DocumentFragment {
  const frag = document.createDocumentFragment();
  const set = new Set(positions);
  let run = "";
  let runIsMatch = false;
  const flush = () => {
    if (!run) return;
    if (runIsMatch) {
      const b = document.createElement("b");
      b.textContent = run;
      frag.append(b);
    } else frag.append(document.createTextNode(run));
    run = "";
  };
  for (let i = 0; i < target.length; i++) {
    const m = set.has(i);
    if (m !== runIsMatch) {
      flush();
      runIsMatch = m;
    }
    run += target[i];
  }
  flush();
  return frag;
}
