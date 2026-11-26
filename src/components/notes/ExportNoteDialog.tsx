import { useState } from 'react';
import { open, save } from '@tauri-apps/plugin-dialog';
import Dialog from '@/components/shared/Dialog';
import { ipc } from '@/lib/ipc';
import type { ExportCheck } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

function escapeRegex(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function safeDefaultName(raw: string, fallback: string): string {
  return (
    raw
      .replace(/[\\/:*?"<>|]/g, '_')
      .trim()
      .replace(/\.+$/, '') || fallback
  );
}

interface AltState {
  alt: string;
  busy: boolean;
}

/** Export a note: the open one, or `note` (a row in the list's menu). */
export default function ExportNoteDialog({
  onClose,
  note: target,
}: {
  onClose: () => void;
  note?: { id: string; title: string };
}) {
  const current = useNotesStore((s) => s.currentNote);
  const note = target ?? current!;
  const [checks, setChecks] = useState<ExportCheck[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [alts, setAlts] = useState<Record<number, AltState>>({});

  const flushIfOpen = async () => {
    if (useNotesStore.getState().currentNote?.id === note.id) {
      await useNotesStore.getState().flushEditor();
    }
  };

  const startWord = async () => {
    setBusy(true);
    setMessage(null);
    try {
      await flushIfOpen();
      const found = await ipc.preexportChecks(note.id);
      if (found.length > 0) {
        setChecks(found);
      } else {
        await writeWord();
      }
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  const draftAlt = async (index: number, src: string) => {
    setAlts((prev) => ({ ...prev, [index]: { alt: '', busy: true } }));
    try {
      const draft = await ipc.draftAltText(src);
      setAlts((prev) => ({ ...prev, [index]: { alt: draft.alt, busy: false } }));
    } catch (e) {
      setAlts((prev) => ({ ...prev, [index]: { alt: '', busy: false } }));
      setMessage({ ok: false, text: String(e) });
    }
  };

  const applyAlt = async (index: number, src: string) => {
    const draft = alts[index];
    if (!draft || !draft.alt.trim()) return;
    const alt = draft.alt.trim().replace(/[[\]]/g, '');
    const re = new RegExp(`!\\[[^\\]]*\\]\\(${escapeRegex(src)}\\)`);
    try {
      // Rewrite the body as it is on screen, not as it was when this opened.
      await useNotesStore.getState().flushEditor();
      const fresh = await ipc.getNote(note.id);
      const newBody = fresh.body_md.replace(re, `![${alt}](${src})`);
      const updated = await ipc.updateNote(note.id, null, newBody);
      if (useNotesStore.getState().currentNote?.id === note.id) {
        useNotesStore.setState({ currentNote: updated, dirty: false });
      }
      setAlts((prev) => {
        const next = { ...prev };
        delete next[index];
        return next;
      });
      const found = await ipc.preexportChecks(note.id);
      setChecks(found.length > 0 ? found : null);
      setMessage({ ok: true, text: 'Alt text added.' });
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    }
  };

  const writeWord = async () => {
    const dest = await save({
      defaultPath: `${safeDefaultName(note.title, 'note')}.docx`,
      filters: [{ name: 'Word document', extensions: ['docx'] }],
    });
    if (!dest) return;
    setBusy(true);
    try {
      await flushIfOpen();
      await ipc.exportNoteDocx(note.id, dest);
      // Done: close the dialog and say where the file went.
      useToastStore.getState().show(`Exported to ${dest}`);
      onClose();
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  const writeMarkdown = async () => {
    const dest = await save({
      defaultPath: `${safeDefaultName(note.title, 'note')}.md`,
      filters: [{ name: 'Markdown', extensions: ['md'] }],
    });
    if (!dest) return;
    setBusy(true);
    setMessage(null);
    try {
      await flushIfOpen();
      await ipc.exportNoteMd(note.id, dest);
      useToastStore.getState().show(`Exported to ${dest}`);
      onClose();
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  const writeCsv = async () => {
    const dir = await open({ directory: true, multiple: false });
    if (!dir || typeof dir !== 'string') return;
    setBusy(true);
    setMessage(null);
    try {
      await flushIfOpen();
      const paths = await ipc.exportNoteCsv(note.id, dir);
      useToastStore.getState().show(`Exported ${paths.length} table(s) to ${dir}`);
      onClose();
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog title="Export note" onClose={onClose}>
      {checks === null ? (
        <>
          <p style={{ fontSize: '0.85rem', marginTop: 0 }}>
            Export is deterministic — the same note always produces the same file. No model is
            involved.
          </p>
          <div className="form-actions" style={{ flexDirection: 'column', alignItems: 'stretch' }}>
            <button className="primary-btn" onClick={() => void startWord()} disabled={busy}>
              Word (.docx)
            </button>
            <button className="ghost-btn" onClick={() => void writeMarkdown()} disabled={busy}>
              Markdown (.md)
            </button>
            <button className="ghost-btn" onClick={() => void writeCsv()} disabled={busy}>
              Tables as CSV (one file per table)
            </button>
          </div>
        </>
      ) : (
        <>
          <p style={{ fontSize: '0.85rem', marginTop: 0 }}>
            Accessibility findings — fix them in the note, or export anyway:
          </p>
          <ul style={{ fontSize: '0.82rem', margin: '0 0 0.75rem', paddingLeft: '1.2rem' }}>
            {checks.map((c, i) => (
              <li key={i} style={{ marginBottom: '0.4rem' }}>
                {c.line > 0 ? `Line ${c.line}: ` : ''}
                {c.message}
                {c.kind === 'image_alt' && c.image_src && (
                  <div style={{ marginTop: '0.25rem' }}>
                    {alts[i]?.alt ? (
                      <div className="field-row" style={{ gap: '0.4rem', flexWrap: 'wrap' }}>
                        <span style={{ fontStyle: 'italic' }}>“{alts[i].alt}”</span>
                        <button
                          className="ghost-btn"
                          onClick={() => void applyAlt(i, c.image_src!)}
                        >
                          Use
                        </button>
                        <button
                          className="ghost-btn"
                          onClick={() =>
                            setAlts((prev) => {
                              const next = { ...prev };
                              delete next[i];
                              return next;
                            })
                          }
                        >
                          Dismiss
                        </button>
                      </div>
                    ) : (
                      <button
                        className="ghost-btn"
                        disabled={alts[i]?.busy}
                        onClick={() => void draftAlt(i, c.image_src!)}
                      >
                        {alts[i]?.busy ? 'Drafting…' : 'Draft alt text'}
                      </button>
                    )}
                  </div>
                )}
              </li>
            ))}
          </ul>
          <div className="form-actions">
            <button className="primary-btn" onClick={() => void writeWord()} disabled={busy}>
              Export anyway
            </button>
            <button className="ghost-btn" data-close onClick={() => setChecks(null)}>
              Back
            </button>
          </div>
        </>
      )}
      {message && <p className={message.ok ? 'form-ok' : 'form-error'}>{message.text}</p>}
      <div className="form-actions">
        <button className="ghost-btn" data-close onClick={onClose}>
          Close
        </button>
      </div>
    </Dialog>
  );
}
