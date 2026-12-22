// Find and replace over what the reader sees. CodeMirror's own search reads
// the markdown, where a phrase with one bold word in it is not one phrase,
// and a straight quote is not the curly one on the page. Here the note is
// read as its visible text, with the place each character comes from; a match
// is a range of the note whatever markup it crosses, and replacing it goes
// through `wholeRuns.ts`, which keeps the formatting around it whole.

import { CharCategory, EditorState, type Extension } from '@codemirror/state';
import { search, setSearchQuery, type SearchQuery } from '@codemirror/search';
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import type { Tree } from '@lezer/common';
import { readRuns, visibleOf } from '@/lib/runs';
import { MARKUP, RAW_BLOCKS, contentStart, definesLink } from './wholeRuns';

interface Visible {
  text: string;
  /** Where each character of `text` starts and ends in the note. */
  from: Int32Array;
  to: Int32Array;
}

interface Match {
  from: number;
  to: number;
  match: RegExpExecArray;
  /** CodeMirror replaces only matches it is told are exact. */
  precise: true;
}

const SAME: Record<string, string> = {
  '’': "'",
  '‘': "'",
  '“': '"',
  '”': '"',
  '\u00a0': ' ',
};
const plain = (s: string) => s.replace(/[’‘“”\u00a0]/g, (ch) => SAME[ch]);

const read = new WeakMap<Tree, { doc: unknown; visible: Visible }>();

/** The note as its visible text. Read once for each state of the text. */
export function visibleText(state: EditorState): Visible {
  const { doc } = state;
  const tree = ensureSyntaxTree(state, doc.length, 200) ?? syntaxTree(state);
  const known = read.get(tree);
  if (known && known.doc === doc) return known.visible;

  const raw: { from: number; to: number }[] = [];
  tree.iterate({
    enter: (n) => {
      if (!RAW_BLOCKS.has(n.name)) return undefined;
      raw.push({ from: n.from, to: n.to });
      return false;
    },
  });
  const from: number[] = [];
  const to: number[] = [];
  let text = '';
  const put = (s: string, a: number, b: number | null) => {
    for (let i = 0; i < s.length; i++) {
      from.push(b === null ? a + i : a);
      to.push(b === null ? a + i + 1 : b);
    }
    text += s;
  };
  const defined = definesLink(doc);
  let r = 0;
  let pos = 0;
  for (const line of doc.iterLines()) {
    const end = pos + line.length;
    while (r < raw.length && raw[r].to < pos) r += 1;
    if (r < raw.length && raw[r].from <= end) put(line, pos, null);
    else {
      const start = contentStart(line);
      const rest = line.slice(start);
      if (!MARKUP.test(rest)) put(rest, pos + start, null);
      else {
        for (const c of readRuns(rest, { offset: pos + start, defined }).chars) {
          put(visibleOf([c]), c.from, c.to);
        }
      }
    }
    put('\n', end, null);
    pos = end + 1;
  }
  const visible = { text: plain(text), from: Int32Array.from(from), to: Int32Array.from(to) };
  read.set(tree, { doc, visible });
  return visible;
}

function pattern(spec: SearchQuery): RegExp | null {
  const { unquoted } = spec as unknown as { unquoted: string };
  let source = plain(spec.regexp ? spec.search : unquoted);
  if (!spec.regexp) {
    source = source
      .replace(/[\\^$.*+?()[\]{}|/]/g, '\\$&')
      // As typed, whether or not it was made into one character.
      .replace(/\\\.\\\.\\\./g, '(?:\\.\\.\\.|…)')
      .replace(/--/g, '(?:--|—|–)');
  }
  try {
    return new RegExp(source, spec.caseSensitive ? 'gmu' : 'gimu');
  } catch {
    return null;
  }
}

/** What CodeMirror's search asks of a query (its `QueryType`). */
class VisibleQuery {
  private known: { visible: Visible; matches: Match[] } | null = null;

  constructor(readonly spec: SearchQuery) {}

  private matches(state: EditorState): Match[] {
    const visible = visibleText(state);
    if (this.known?.visible === visible) return this.known.matches;
    const matches: Match[] = [];
    const re = this.spec.valid ? pattern(this.spec) : null;
    const { text, from, to } = visible;
    const kind = state.charCategorizer(state.selection.main.head);
    const word = (i: number) => i >= 0 && i < text.length && kind(text[i]) === CharCategory.Word;
    for (let m = re?.exec(text); re && m; m = re.exec(text)) {
      if (m[0] === '') {
        re.lastIndex += 1;
        continue;
      }
      const a = m.index;
      const b = a + m[0].length;
      const inWord = (word(a - 1) && word(a)) || (word(b - 1) && word(b));
      if (this.spec.wholeWord && inWord) continue;
      const end = Math.min(to[b - 1], state.doc.length);
      if (end > from[a]) matches.push({ from: from[a], to: end, match: m, precise: true });
    }
    this.known = { visible, matches };
    return matches;
  }

  nextMatch(state: EditorState, curFrom: number, curTo: number): Match | null {
    const all = this.matches(state);
    const next = all.find((m) => m.from >= curTo) ?? all[0];
    return !next || (next.from === curFrom && next.to === curTo) ? null : next;
  }

  prevMatch(state: EditorState, curFrom: number, curTo: number): Match | null {
    const all = this.matches(state);
    let prev = all[all.length - 1];
    for (const m of all) {
      if (m.to > curFrom) break;
      prev = m;
    }
    return !prev || (prev.from === curFrom && prev.to === curTo) ? null : prev;
  }

  matchAll(state: EditorState, limit: number): Match[] | null {
    const all = this.matches(state);
    return all.length > limit ? null : all;
  }

  highlight(state: EditorState, from: number, to: number, add: (a: number, b: number) => void) {
    for (const m of this.matches(state)) {
      if (m.from > to) break;
      if (m.to >= from) add(m.from, m.to);
    }
  }

  getReplacement(result: Match): string {
    const spec = this.spec as SearchQuery & { unquote: (s: string) => string };
    const text = spec.unquote(spec.replace);
    if (!spec.regexp) return text;
    return text.replace(/\$([$&]|\d+)/g, (m, i: string) => {
      if (i === '&') return result.match[0];
      if (i === '$') return '$';
      for (let l = i.length; l > 0; l--) {
        const n = Number(i.slice(0, l));
        if (n > 0 && n < result.match.length) return (result.match[n] ?? '') + i.slice(l);
      }
      return m;
    });
  }
}

/** Every query set from now on searches the visible text. */
const searchVisible = EditorState.transactionFilter.of((tr) => {
  for (const e of tr.effects) {
    if (!e.is(setSearchQuery)) continue;
    const query = e.value as unknown as {
      search: string;
      unquoted: string;
      create: () => unknown;
    };
    // Opened over a selection, the box starts with it: as read, not as written.
    const sel = tr.startState.selection.main;
    if (!sel.empty && query.search !== '') {
      const written = tr.startState.sliceDoc(sel.from, sel.to);
      if (query.search === written.replace(/\n/g, '\\n') && MARKUP.test(written)) {
        const { text, from, to } = visibleText(tr.startState);
        let seen = '';
        for (let i = 0; i < text.length; i++) {
          if (from[i] >= sel.from && to[i] <= sel.to) seen += text[i];
        }
        query.search = seen.replace(/\n/g, '\\n');
        query.unquoted = seen;
      }
    }
    query.create = () => new VisibleQuery(e.value);
  }
  return tr;
});

export function visibleSearch(): Extension {
  return [search(), searchVisible];
}
