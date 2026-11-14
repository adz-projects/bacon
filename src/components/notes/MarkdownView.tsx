import { useEffect, useRef } from 'react';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { livePreview } from './editor/livePreview';
import { tableEditing } from './editor/tableWidget';
import { linkClicks } from './editor/formatting';

/// Read-only rendered markdown for imported sources. Reuses the editor's
/// live preview, which in read-only mode hides every marker so the content
/// reads as formatted text (headings, emphasis, lists, links).
export default function MarkdownView({ text }: { text: string }) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!host.current) return;
    const view = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: text,
        extensions: [
          EditorView.editable.of(false),
          EditorView.lineWrapping,
          markdown({ base: markdownLanguage }),
          livePreview,
          tableEditing,
          linkClicks(),
          EditorView.contentAttributes.of({
            'aria-label': 'Source content',
            role: 'document',
          }),
        ],
      }),
    });
    return () => view.destroy();
  }, [text]);

  return <div ref={host} className="markdown-view" />;
}
