// Bacon's own spellcheck on the note page: words are pulled from prose only
// (never code, web addresses or HTML), checked in Rust against the bundled
// en-US/en-GB dictionary plus the personal one, and misspellings drawn with
// a wavy underline. Right-click offers suggestions (editor/contextMenu.ts).
// Android keeps the keyboard's checker; this extension is not installed there.
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import { EditorState, type Extension } from '@codemirror/state';
import {
  Decoration,
  EditorView,
  ViewPlugin,
  type DecorationSet,
  type ViewUpdate,
} from '@codemirror/view';
import { ipc } from '@/lib/ipc';

export interface WordRange {
  from: number;
  to: number;
  word: string;
}

/** Subtrees whose text is never checked: code of every kind, addresses,
    HTML, link titles, escapes and footnote labels. Link labels (the words
    shown) and footnote bodies are prose and stay in. */
const SKIP = new Set([
  'InlineCode',
  'CodeBlock',
  'FencedCode',
  'CodeText',
  'CodeMark',
  'CodeInfo',
  'URL',
  'Autolink',
  'HTMLTag',
  'HTMLBlock',
  'CommentBlock',
  'LinkTitle',
  'Escape',
  'Frontmatter',
  'FootnoteReference',
  'FootnoteMark',
  'TableDelimiter',
]);

/** A word-shaped token: letters (with internal apostrophes), digits allowed
    in the match so a token containing one can be rejected whole. */
const TOKEN = /[\p{L}\p{N}]+(?:['’][\p{L}\p{N}]+)*/gu;

/** Whether a token is worth checking: no digits, at least two letters, not
    an acronym or shouted word (ALL CAPS, apostrophes allowed: `DON'T`, and a
    possessive or plural tail: `NASA's`, `PDFs`), not camelCase or an inner
    capital (`iPhone`, `JavaScript`) — names and identifiers, not prose. */
export function checkableWord(token: string): string | null {
  if (/\p{N}/u.test(token)) return null;
  const word = token.replace(/^['’]+|['’]+$/g, '');
  if (word.length < 2) return null;
  const stem = word.replace(/(?:['’][sS]|(?<=\p{Lu}{2})s)$/u, '');
  if (stem === stem.toUpperCase() && stem !== stem.toLowerCase()) return null;
  if (/\p{Ll}\p{Lu}/u.test(word)) return null;
  return word;
}

/** Every checkable word in the document's prose, in order, with its UTF-16
    range. Pure over the editor state (the syntax tree decides what prose
    is); the same reading everywhere, tested. */
export function proseWordRanges(state: EditorState): WordRange[] {
  const tree = ensureSyntaxTree(state, state.doc.length, 200) ?? syntaxTree(state);
  const skipped: { from: number; to: number }[] = [];
  tree.iterate({
    enter(node) {
      if (SKIP.has(node.name)) {
        skipped.push({ from: node.from, to: node.to });
        return false;
      }
      // A reference link's `[id]` (`[text][id]` or `[id]: url`) is an identifier,
      // not prose; a shortcut `[word]` starts at the link's own start and stays in.
      if (node.name === 'LinkLabel') {
        const parent = node.node.parent;
        if (
          parent?.name === 'LinkReference' ||
          (parent?.name === 'Link' && state.sliceDoc(parent.from, node.from).includes(']'))
        ) {
          skipped.push({ from: node.from, to: node.to });
          return false;
        }
      }
      return undefined;
    },
  });
  const out: WordRange[] = [];
  const doc = state.doc;
  const limit = Math.min(doc.length, tree.length);
  const scan = (from: number, to: number) => {
    if (to <= from) return;
    const text = doc.sliceString(from, to);
    for (const m of text.matchAll(TOKEN)) {
      const word = checkableWord(m[0]);
      if (!word) continue;
      const lead = m[0].length - m[0].replace(/^['’]+/, '').length;
      const start = from + (m.index ?? 0) + lead;
      out.push({ from: start, to: start + word.length, word });
    }
  };
  let cursor = 0;
  for (const s of skipped) {
    scan(cursor, Math.min(s.from, limit));
    cursor = Math.max(cursor, s.to);
  }
  scan(cursor, limit);
  return out;
}

/** A suggestion dressed like the word it replaces (HELLO → WORLD,
    Hello → World, curly apostrophes preserved). */
export function matchCase(original: string, suggestion: string): string {
  const apostrophe = original.includes('’') ? suggestion.replace(/'/g, '’') : suggestion;
  if (original === original.toUpperCase() && original !== original.toLowerCase()) {
    return apostrophe.toUpperCase();
  }
  const first = original[0];
  if (first && first === first.toUpperCase() && first !== first.toLowerCase()) {
    return apostrophe.charAt(0).toUpperCase() + apostrophe.slice(1);
  }
  return apostrophe;
}

const misspelledMark = Decoration.mark({ class: 'cm-misspelled' });

class SpellcheckPlugin {
  decorations: DecorationSet = Decoration.none;
  misspelled: WordRange[] = [];
  private timer: ReturnType<typeof setTimeout> | null = null;
  private generation = 0;
  private destroyed = false;

  constructor(view: EditorView) {
    this.schedule(view, 50);
  }

  update(update: ViewUpdate) {
    if (update.docChanged) {
      // Keep each underline on its word until the re-check answers: map the
      // ranges through the edit, and drop the ones the edit touched (the
      // word being typed is judged again when the check comes back).
      const changes = update.changes;
      this.misspelled = this.misspelled.flatMap((r) => {
        if (changes.touchesRange(r.from, r.to)) return [];
        const from = changes.mapPos(r.from, 1);
        const to = changes.mapPos(r.to, -1);
        return to > from ? [{ ...r, from, to }] : [];
      });
      this.decorations = Decoration.set(
        this.misspelled.map((r) => misspelledMark.range(r.from, r.to)),
        true
      );
      this.schedule(update.view, 400);
    } else if (syntaxTree(update.startState) !== syntaxTree(update.state)) {
      this.schedule(update.view, 50);
    }
  }

  destroy() {
    this.destroyed = true;
    if (this.timer !== null) clearTimeout(this.timer);
  }

  schedule(view: EditorView, delay: number) {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.check(view), delay);
  }

  private async check(view: EditorView) {
    const generation = ++this.generation;
    const doc = view.state.doc;
    const ranges = proseWordRanges(view.state);
    const unique = [...new Set(ranges.map((r) => r.word))];
    let bad: string[] = [];
    if (unique.length > 0) {
      try {
        bad = await ipc.spellCheck(unique);
      } catch {
        return; // offline engine or a refused turn: no underlines, no error
      }
    }
    // A newer change (or a closed view) supersedes this answer.
    if (this.destroyed || generation !== this.generation || view.state.doc !== doc) return;
    const badSet = new Set(bad);
    this.misspelled = ranges.filter((r) => badSet.has(r.word));
    this.decorations = Decoration.set(
      this.misspelled.map((r) => misspelledMark.range(r.from, r.to)),
      true
    );
    view.dispatch({}); // re-read the decorations
  }
}

const spellcheckPlugin = ViewPlugin.fromClass(SpellcheckPlugin, {
  decorations: (v) => v.decorations,
});

/** The misspelling under a position, for the right-click menu. */
export function misspellingAt(view: EditorView, pos: number): WordRange | null {
  const plugin = view.plugin(spellcheckPlugin);
  return plugin?.misspelled.find((r) => r.from <= pos && pos < r.to) ?? null;
}

/** Re-check at once (after a word joined the personal dictionary). */
export function recheckSpelling(view: EditorView): void {
  view.plugin(spellcheckPlugin)?.schedule(view, 0);
}

/** The extension for one enabled/disabled state. On desktop, the webview's
    own checker is always off (either Bacon's checker runs, or the user turned
    spellcheck off); `nativeSpellcheck` is true only on Android, where the
    keyboard's checker handles prose. */
export function spellcheck(enabled: boolean, nativeSpellcheck = false): Extension {
  return [
    EditorView.contentAttributes.of({ spellcheck: nativeSpellcheck ? 'true' : 'false' }),
    ...(enabled ? [spellcheckPlugin] : []),
  ];
}
