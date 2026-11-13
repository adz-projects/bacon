export type BlockStyle =
  | { kind: 'heading'; level: number }
  | { kind: 'quote' }
  | { kind: 'code' }
  | { kind: 'list'; ordered: boolean }
  | { kind: 'body' };

const HEADING_RE = /^(#{1,6})\s+/;
const QUOTE_RE = /^>\s?/;
const BULLET_RE = /^[-*+]\s+/;
const ORDERED_RE = /^\d+\.\s+/;
const FENCE_RE = /^(```|~~~)/;

export function styleAtLine(text: string, lineIndex: number): BlockStyle {
  const lines = text.split('\n');
  let inFence = false;
  let fenceMarker = '';
  for (let i = 0; i <= lineIndex && i < lines.length; i++) {
    const line = lines[i];
    const fence = line.match(FENCE_RE);
    if (fence) {
      if (!inFence) {
        inFence = true;
        fenceMarker = fence[1];
      } else if (line.startsWith(fenceMarker)) {
        inFence = false;
      }
      if (i === lineIndex) return { kind: 'code' };
      continue;
    }
    if (i === lineIndex) {
      if (inFence) return { kind: 'code' };
      const heading = line.match(HEADING_RE);
      if (heading) return { kind: 'heading', level: heading[1].length };
      if (QUOTE_RE.test(line)) return { kind: 'quote' };
      if (BULLET_RE.test(line)) return { kind: 'list', ordered: false };
      if (ORDERED_RE.test(line)) return { kind: 'list', ordered: true };
      return { kind: 'body' };
    }
  }
  return { kind: 'body' };
}

export function stripBlockPrefix(line: string): string {
  return line
    .replace(HEADING_RE, '')
    .replace(QUOTE_RE, '')
    .replace(BULLET_RE, '')
    .replace(ORDERED_RE, '');
}

export function applyStyleToLine(line: string, style: BlockStyle): string {
  const bare = stripBlockPrefix(line);
  switch (style.kind) {
    case 'heading':
      return `${'#'.repeat(style.level)} ${bare}`;
    case 'quote':
      return `> ${bare}`;
    case 'list':
      return style.ordered ? `1. ${bare}` : `- ${bare}`;
    case 'code':
    case 'body':
      return bare;
  }
}

export function toggleListPrefix(lines: string[], ordered: boolean): string[] {
  const re = ordered ? ORDERED_RE : BULLET_RE;
  const allOn = lines.every((l) => re.test(l) || l.trim() === '');
  let n = 0;
  return lines.map((l) => {
    if (l.trim() === '') return l;
    if (allOn) return stripBlockPrefix(l);
    const bare = stripBlockPrefix(l);
    n += 1;
    return ordered ? `${n}. ${bare}` : `- ${bare}`;
  });
}

export const TABLE_SKELETON = '| Column 1 | Column 2 |\n| --- | --- |\n|  |  |\n';

export function wordCount(text: string): number {
  const words = text
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/[#>*_`|[\]()!-]/g, ' ')
    .split(/\s+/)
    .filter((w) => /[\p{L}\p{N}]/u.test(w));
  return words.length;
}

export function styleLabel(style: BlockStyle): string {
  switch (style.kind) {
    case 'heading':
      return `Heading ${style.level}`;
    case 'quote':
      return 'Quote';
    case 'code':
      return 'Code';
    case 'list':
      return style.ordered ? 'Numbered list' : 'Bulleted list';
    case 'body':
      return 'Body';
  }
}
