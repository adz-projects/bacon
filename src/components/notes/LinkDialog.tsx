import { useEffect, useRef, useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import type { LinkContext } from './editor/formatting';

interface LinkDialogProps {
  context: LinkContext;
  onApply: (url: string, text: string) => void;
  onRemove: () => void;
  onClose: () => void;
}

/** Add or edit a link on the selected text (Slack's "Add link" box). */
export default function LinkDialog({ context, onApply, onRemove, onClose }: LinkDialogProps) {
  const [text, setText] = useState(context.text);
  const [url, setUrl] = useState(context.url);
  const urlRef = useRef<HTMLInputElement>(null);

  // With text already chosen the address is what is missing: go straight to it.
  useEffect(() => {
    if (context.text) setTimeout(() => urlRef.current?.focus(), 0);
  }, [context.text]);

  const submit = () => {
    if (!url.trim()) return;
    onApply(url, text);
    onClose();
  };

  return (
    <Dialog title={context.existing ? 'Edit link' : 'Add link'} onClose={onClose}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <div className="field">
          <label htmlFor="link-text">Text</label>
          <input
            id="link-text"
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Shown in the note"
          />
        </div>
        <div className="field">
          <label htmlFor="link-url">Link</label>
          <input
            id="link-url"
            ref={urlRef}
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder="https://… or name@example.com"
          />
        </div>
        <div className="form-actions">
          <button type="submit" className="primary-btn" disabled={!url.trim()}>
            {context.existing ? 'Save' : 'Add link'}
          </button>
          {context.existing && (
            <button
              type="button"
              className="ghost-btn"
              onClick={() => {
                onRemove();
                onClose();
              }}
            >
              Remove link
            </button>
          )}
          <button type="button" className="ghost-btn" data-close onClick={onClose}>
            Cancel
          </button>
        </div>
      </form>
    </Dialog>
  );
}
