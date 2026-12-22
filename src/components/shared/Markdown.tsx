import { Fragment, type ReactNode } from 'react';
import { ipc } from '@/lib/ipc';
import { decodeEntity } from '@/lib/entities';
import { baconMarkdown, DEF_MARK } from '@/lib/footnotes';
import { drawnTag } from '@/lib/runs';
import NoteImage from './NoteImage';
import type { SyntaxNode } from '@lezer/common';

const md = baconMarkdown;

/** Nodes that are markup only: their text never shows. */
const MARKS = new Set([
  'HeaderMark',
  'EmphasisMark',
  'CodeMark',
  'LinkMark',
  'QuoteMark',
  'ListMark',
  'StrikethroughMark',
  'TableDelimiter',
  'CodeInfo',
  'LinkTitle',
  'LinkLabel',
  'TaskMarker',
  'FootnoteMark',
]);

const SAFE_HREF = /^(https?:|mailto:)/i;

const labelKey = (label: string) => label.trim().toLowerCase();

/** The tag that closes an opening one, among the nodes after it. */
function closingTag(text: string, open: SyntaxNode, name: string): SyntaxNode | null {
  let depth = 0;
  for (let n = open.nextSibling; n; n = n.nextSibling) {
    if (n.name !== 'HTMLTag') continue;
    const tag = drawnTag(text.slice(n.from, n.to));
    if (tag?.name !== name) continue;
    if (tag.kind === 'open') depth += 1;
    else if (depth === 0) return n;
    else depth -= 1;
  }
  return null;
}

interface MarkdownProps {
  text: string;
  /** How plain text runs are drawn (e.g. to put citation chips inside them). */
  renderText?: (text: string, key: string) => ReactNode;
  className?: string;
  /** Levels each heading moves down: 2 by default, so a note's `#` sits
      below a chat answer's own headings; 0 keeps them as written (print). */
  headingShift?: number;
  /** Each line of a paragraph as a paragraph of its own, as the editor shows
      them (a single Enter is a new paragraph to the writer). For the HTML put
      on the clipboard, where a bare newline would collapse into a space. */
  linesAsParagraphs?: boolean;
}

/** Markdown (GFM) drawn as formatted text: headings, emphasis, lists,
    quotes, code, links, pictures and tables. A few inline HTML tags (`<sub>`,
    `<u>`) are drawn as elements of their own; any other HTML is shown as text,
    never run. */
export default function Markdown({
  text,
  renderText,
  className,
  headingShift = 2,
  linesAsParagraphs = false,
}: MarkdownProps) {
  const tree = md.parse(text);
  const draw = renderText ?? ((t: string, key: string) => <Fragment key={key}>{t}</Fragment>);
  let keyN = 0;
  const key = () => `m${keyN++}`;

  /** Where the text's `[label]: address` lines send a link. */
  let defined: Map<string, string> | null = null;
  const definitions = () => {
    if (!defined) {
      defined = new Map();
      for (const m of text.matchAll(/^\s{0,3}\[(?!\^)([^\]]+)\]:\s*<?([^\s>]+)/gm)) {
        if (!defined.has(labelKey(m[1]))) defined.set(labelKey(m[1]), m[2]);
      }
    }
    return defined;
  };

  const children = (node: SyntaxNode): SyntaxNode[] => {
    const out: SyntaxNode[] = [];
    for (let c = node.firstChild; c; c = c.nextSibling) out.push(c);
    return out;
  };

  /** The inline content of `node` between `from` and `to`. */
  const inline = (node: SyntaxNode, from = node.from, to = node.to): ReactNode[] => {
    const out: ReactNode[] = [];
    let pos = from;
    for (const child of children(node)) {
      // (Text already drawn inside an HTML tag's element is not drawn again.)
      if (child.to <= from || child.from >= to || child.from < pos) continue;
      if (child.from > pos) out.push(draw(text.slice(pos, child.from), key()));
      const tag = child.name === 'HTMLTag' ? drawnTag(text.slice(child.from, child.to)) : null;
      const close = tag?.kind === 'open' ? closingTag(text, child, tag.name) : null;
      if (tag && close && close.to <= to) {
        const Tag = tag.name as 'sub';
        out.push(<Tag key={key()}>{inline(node, child.to, close.from)}</Tag>);
        pos = close.to;
        continue;
      }
      out.push(inlineNode(child));
      pos = child.to;
    }
    if (pos < to) out.push(draw(text.slice(pos, to), key()));
    return out;
  };

  const link = (href: string, content: ReactNode[]) =>
    SAFE_HREF.test(href) ? (
      <a
        key={key()}
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          void ipc.openLink(href).catch(() => {});
        }}
      >
        {content}
      </a>
    ) : (
      <Fragment key={key()}>{content}</Fragment>
    );

  const inlineNode = (node: SyntaxNode): ReactNode => {
    const name = node.name;
    if (MARKS.has(name)) return null;
    switch (name) {
      case 'Emphasis':
        return <em key={key()}>{inline(node)}</em>;
      case 'StrongEmphasis':
        return <strong key={key()}>{inline(node)}</strong>;
      case 'Strikethrough':
        return <s key={key()}>{inline(node)}</s>;
      case 'InlineCode':
        return (
          <code key={key()}>
            {draw(text.slice(node.from, node.to).replace(/^`+|`+$/g, ''), key())}
          </code>
        );
      case 'HardBreak':
        return <br key={key()} />;
      case 'Entity': {
        const raw = text.slice(node.from, node.to);
        return draw(decodeEntity(raw) ?? raw, key());
      }
      case 'HTMLTag': {
        const raw = text.slice(node.from, node.to);
        return drawnTag(raw)?.kind === 'void' ? <br key={key()} /> : draw(raw, key());
      }
      case 'FootnoteReference':
        return (
          <sup key={key()} className="md-footnote-ref">
            {text.slice(node.from + 2, node.to - 1)}
          </sup>
        );
      case 'Escape':
        return draw(text.slice(node.from + 1, node.to), key());
      case 'URL': {
        const raw = text.slice(node.from, node.to);
        // An address inside a link's label (`[x](x)`, as autolinking writes
        // it) is that link's text, not a second link nested inside it.
        if (node.parent?.name === 'Link') return draw(raw, key());
        const href = /^www\./i.test(raw)
          ? `https://${raw}`
          : /^[^@\s]+@[^@\s]+$/.test(raw)
            ? `mailto:${raw}`
            : raw;
        return link(href, [raw]);
      }
      case 'Autolink': {
        const url = children(node).find((c) => c.name === 'URL');
        const raw = url ? text.slice(url.from, url.to) : '';
        return link(raw, [raw]);
      }
      case 'Link':
      case 'Image': {
        const marks = children(node).filter((c) => c.name === 'LinkMark');
        const url = children(node).find((c) => c.name === 'URL');
        const ref = node.getChild('LinkLabel');
        const target = url
          ? text.slice(url.from, url.to)
          : ref
            ? definitions().get(labelKey(text.slice(ref.from + 1, ref.to - 1)))
            : undefined;
        if (marks.length < 2 || !target) return draw(text.slice(node.from, node.to), key());
        const labelFrom = marks[0].to;
        const labelTo = marks[1].from;
        const label = inline(node, labelFrom, labelTo).filter((c) => c !== null);
        if (name === 'Image') {
          const alt = text.slice(labelFrom, labelTo);
          return <NoteImage key={key()} src={target} alt={alt} forClipboard={linesAsParagraphs} />;
        }
        return link(target, label.length > 0 ? label : [target]);
      }
      default:
        return children(node).length > 0 ? (
          <Fragment key={key()}>{inline(node)}</Fragment>
        ) : (
          draw(text.slice(node.from, node.to), key())
        );
    }
  };

  const block = (node: SyntaxNode): ReactNode => {
    const name = node.name;
    if (MARKS.has(name)) return null;
    const heading = /^(?:ATXHeading|SetextHeading)(\d)$/.exec(name);
    if (heading) {
      const H = `h${Math.min(6, Number(heading[1]) + headingShift)}` as 'h3';
      // The heading text starts after the `#`s and the space that follows them.
      const mark = node.getChild('HeaderMark');
      let from = node.from;
      // A heading made by a row of dashes under it ends above the row.
      if (mark && mark.from > node.from && name.startsWith('Setext')) {
        return <H key={key()}>{inline(node, from, mark.from - 1)}</H>;
      }
      if (mark && mark.from === node.from) {
        from = mark.to;
        while (text[from] === ' ' || text[from] === '\t') from += 1;
      }
      return <H key={key()}>{inline(node, from)}</H>;
    }
    switch (name) {
      case 'Paragraph': {
        if (!linesAsParagraphs) return <p key={key()}>{inline(node)}</p>;
        // Split only at newlines between inline runs, never inside one.
        const cuts: number[] = [];
        let at = node.from;
        for (const child of [...children(node), null]) {
          const end = child ? child.from : node.to;
          for (let i = at; i < end; i++) if (text[i] === '\n') cuts.push(i);
          if (child) at = child.to;
        }
        const out: ReactNode[] = [];
        let from = node.from;
        for (const cut of [...cuts, node.to]) {
          while (from < cut && (text[from] === ' ' || text[from] === '\t')) from += 1;
          if (cut > from) out.push(<p key={key()}>{inline(node, from, cut)}</p>);
          from = cut + 1;
        }
        return <Fragment key={key()}>{out}</Fragment>;
      }
      case 'FootnoteDefinition': {
        const mark = node.getChild('FootnoteMark');
        const m = mark ? DEF_MARK.exec(text.slice(mark.from, mark.to)) : null;
        return (
          <p key={key()} className="md-footnote-def">
            <sup className="md-footnote-label">{m?.[1] ?? ''}</sup>
            {inline(node, mark ? mark.to : node.from)}
          </p>
        );
      }
      case 'BulletList':
        return <ul key={key()}>{children(node).map(block)}</ul>;
      case 'OrderedList': {
        const first = node.firstChild?.getChild('ListMark');
        const start = first ? parseInt(text.slice(first.from, first.to), 10) : 1;
        return (
          <ol key={key()} start={Number.isFinite(start) ? start : 1}>
            {children(node).map(block)}
          </ol>
        );
      }
      case 'ListItem': {
        // A task item carries its box as a glyph (☐/☑, as the Word export
        // writes it) and no bullet: copied HTML keeps the box in Word/mail.
        const task = node.getChild('Task');
        if (task) {
          const marker = task.firstChild;
          const checked = marker ? /x/i.test(text.slice(marker.from, marker.to)) : false;
          return (
            <li key={key()} style={{ listStyle: 'none' }}>
              {checked ? '☑' : '☐'}
              {inline(task, marker ? marker.to : task.from)}
              {/* Whatever else the item holds (a nested list, more paragraphs). */}
              {children(node)
                .filter((c) => c.name !== 'Task' && c.name !== 'ListMark')
                .map(block)}
            </li>
          );
        }
        return <li key={key()}>{children(node).map(block)}</li>;
      }
      case 'Blockquote':
        return <blockquote key={key()}>{children(node).map(block)}</blockquote>;
      case 'FencedCode':
      case 'CodeBlock': {
        const code = children(node)
          .filter((c) => c.name === 'CodeText')
          .map((c) => text.slice(c.from, c.to))
          .join('\n');
        const body =
          name === 'CodeBlock' && !code
            ? text.slice(node.from, node.to).replace(/^ {4}/gm, '')
            : code;
        // Through `draw` like all text, so a caller's placeholders (citation
        // chips) are never left raw inside code.
        return (
          <pre key={key()}>
            <code>{draw(body, key())}</code>
          </pre>
        );
      }
      case 'HorizontalRule':
        return <hr key={key()} />;
      case 'Table': {
        const rows = children(node).filter(
          (c) => c.name === 'TableHeader' || c.name === 'TableRow'
        );
        const cells = (row: SyntaxNode, header: boolean) =>
          children(row)
            .filter((c) => c.name === 'TableCell')
            .map((c) =>
              header ? <th key={key()}>{inline(c)}</th> : <td key={key()}>{inline(c)}</td>
            );
        const [head, ...body] = rows;
        return (
          <table key={key()}>
            {head && (
              <thead>
                <tr>{cells(head, true)}</tr>
              </thead>
            )}
            <tbody>
              {body.map((r) => (
                <tr key={key()}>{cells(r, false)}</tr>
              ))}
            </tbody>
          </table>
        );
      }
      case 'LinkReference':
        return null;
      default:
        // HTML blocks, comments and anything unknown show as plain text.
        return <p key={key()}>{draw(text.slice(node.from, node.to), key())}</p>;
    }
  };

  return <div className={`markdown ${className ?? ''}`}>{children(tree.topNode).map(block)}</div>;
}
