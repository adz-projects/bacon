// Footnotes for the app's markdown: `[^label]` references and `[^label]: …`
// definitions. @lezer/markdown's GFM has no footnote syntax, so this is a
// small parser extension shared by the editor, the renderer and the
// clipboard, keeping one reading of the text everywhere.

import {
  GFM,
  parser,
  type BlockContext,
  type Element,
  type Line,
  type MarkdownConfig,
} from '@lezer/markdown';

/** A definition's opening marker: `[^label]:` (and one space after it). */
export const DEF_MARK = /^\s{0,3}\[\^([^\]\n]+)\]:[ \t]?/;

/** Whether a label is a footnote label: non-empty, no brackets inside. */
function validLabel(label: string): boolean {
  return label.trim() !== '' && !/[[\]]/.test(label);
}

/** The footnote syntax, as a parser extension. */
export const Footnotes: MarkdownConfig = {
  defineNodes: [
    { name: 'FootnoteReference' },
    { name: 'FootnoteDefinition', block: true },
    { name: 'FootnoteMark' },
  ],
  parseInline: [
    {
      name: 'FootnoteReference',
      // Before the link parser (both start at `[`), after escapes and code.
      before: 'Link',
      parse(cx, next, pos) {
        if (next !== 91 /* [ */ || cx.char(pos + 1) !== 94 /* ^ */ || cx.hasOpenLink) return -1;
        let i = pos + 2;
        while (i < cx.end && cx.char(i) !== 93 /* ] */ && cx.char(i) !== 10) i++;
        if (i >= cx.end || cx.char(i) !== 93) return -1;
        const label = cx.slice(pos + 2, i);
        if (!validLabel(label)) return -1;
        return cx.addElement(cx.elt('FootnoteReference', pos, i + 1));
      },
    },
  ],
  parseBlock: [
    {
      name: 'FootnoteDefinition',
      // Eager, so a definition is never mistaken for a link reference (whose
      // label parser would also take `[^1]`). A definition is its first line
      // plus any indented continuation lines; a flush-left line ends it.
      before: 'LinkReference',
      // A definition may start right under a paragraph, as a link reference
      // can: the paragraph ends where the marker begins.
      endLeaf(_cx, line) {
        return DEF_MARK.test(line.text.slice(line.pos));
      },
      parse(cx: BlockContext, line: Line) {
        const m = DEF_MARK.exec(line.text.slice(line.pos));
        if (!m || !validLabel(m[1])) return false;
        const from = cx.lineStart + line.pos;
        const markTo = from + m[0].length;
        const baseIndent = line.indent;
        const markers = line.markers.length;
        let to = cx.lineStart + line.text.length;
        const children: Element[] = [
          cx.elt('FootnoteMark', from, markTo),
          ...cx.parser.parseInline(line.text.slice(line.pos + m[0].length), markTo),
        ];
        // Indented lines continue the definition; a blank or flush-left line
        // ends it (and is read again as the start of the next block). Fewer
        // composite markers (a quote's `>`) means the container ended too.
        while (cx.nextLine() && line.markers.length >= markers) {
          if (line.pos == line.text.length || line.indent <= baseIndent) break;
          const start = cx.lineStart + line.pos;
          children.push(...cx.parser.parseInline(line.text.slice(line.pos), start));
          to = cx.lineStart + line.text.length;
        }
        cx.addElement(cx.elt('FootnoteDefinition', from, to, children));
        return true;
      },
    },
  ],
};

/** The app's markdown parser: GFM plus footnotes. */
export const baconMarkdown = parser.configure([GFM, Footnotes]);
