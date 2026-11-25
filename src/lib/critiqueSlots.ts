const HUMAN_SLOT_RE = /\[YOUR TURN:[^\]]*\]/i;

export interface FindingSlot {
  label: string | null;
  text: string;
}

/** Whether `text` contains a `[YOUR TURN: …]` placeholder slot. */
export function hasHumanSlot(text: string): boolean {
  return HUMAN_SLOT_RE.test(text);
}

/** Locate the UTF-16 range of the `[YOUR TURN: …]` placeholder inside
    `insertedText` within `doc`, starting near `hintCharOffset`. */
export function findHumanSlotRange(
  doc: string,
  hintCharOffset: number,
  insertedText: string
): { from: number; to: number } | null {
  let base = -1;
  if (insertedText.length > 0) {
    if (doc.startsWith(insertedText, hintCharOffset)) {
      base = hintCharOffset;
    } else {
      let bestDist = Infinity;
      for (let at = doc.indexOf(insertedText); at >= 0; at = doc.indexOf(insertedText, at + 1)) {
        const dist = Math.abs(at - hintCharOffset);
        if (dist < bestDist) {
          bestDist = dist;
          base = at;
        }
      }
    }
  }
  if (base >= 0) {
    const match = HUMAN_SLOT_RE.exec(doc.slice(base, base + insertedText.length));
    if (match && match.index !== undefined) {
      return {
        from: base + match.index,
        to: base + match.index + match[0].length,
      };
    }
  }
  const fallback = HUMAN_SLOT_RE.exec(doc);
  if (fallback && fallback.index !== undefined) {
    return {
      from: fallback.index,
      to: fallback.index + fallback[0].length,
    };
  }
  return null;
}

/** Extract blockquoted `[YOUR TURN: …]` sketches (with optional preceding
    `**Label**`) from a critique thread's `finding` markdown. */
export function extractFindingSlots(finding: string): FindingSlot[] {
  const lines = finding.replace(/\r\n?/g, '\n').split('\n');
  const slots: FindingSlot[] = [];
  let pendingLabel: string | null = null;
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (/^\s*>/.test(line)) {
      const quoted: string[] = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) {
        quoted.push(lines[i].replace(/^\s*>\s?/, ''));
        i += 1;
      }
      const text = quoted.join('\n').trim();
      if (text && hasHumanSlot(text)) {
        slots.push({ label: pendingLabel, text });
      }
      pendingLabel = null;
      continue;
    }
    const trimmed = line.trim();
    const labelMatch = /^\*\*([^*]+)\*\*$/.exec(trimmed);
    if (labelMatch) {
      pendingLabel = labelMatch[1].trim();
    } else if (trimmed !== '') {
      pendingLabel = null;
    }
    i += 1;
  }
  return slots;
}
