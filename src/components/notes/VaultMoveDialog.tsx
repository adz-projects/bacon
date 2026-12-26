import { useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import { deleteQuotingChats, quotingKey, quotingPlace } from '@/lib/quoting';
import type { Quoting } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import Dialog from '@/components/shared/Dialog';

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Confirms a move into the vault. The note's own comments go with the move;
    other chats that were sent its text are the user's to keep or delete, so
    they are listed, none ticked. */
export default function VaultMoveDialog({ ids, title }: { ids: string[]; title: string }) {
  const confirmVaultMove = useNotesStore((s) => s.confirmVaultMove);
  const cancelVaultMove = useNotesStore((s) => s.cancelVaultMove);
  const [found, setFound] = useState<Quoting | 'checking' | 'failed'>('checking');
  const [ticked, setTicked] = useState<Set<string>>(new Set());
  const several = ids.length > 1;

  useEffect(() => {
    let live = true;
    void ipc
      .chatsQuotingNotes(ids)
      .then((q) => live && setFound(q))
      .catch(() => live && setFound('failed'));
    return () => {
      live = false;
    };
  }, [ids]);

  const chats = typeof found === 'string' ? [] : found.chats;
  const deleting = chats.filter((c) => ticked.has(quotingKey(c)));
  const toggle = (key: string) =>
    setTicked((prev) => {
      const next = new Set(prev);
      if (!next.delete(key)) next.add(key);
      return next;
    });

  const move = async () => {
    const toast = useToastStore.getState().show;
    try {
      await confirmVaultMove();
    } catch (e) {
      // Nothing is deleted for a note that did not get there.
      toast(String(e), 'warn');
      return;
    }
    if (deleting.length === 0) return;
    const failed = await deleteQuotingChats(deleting);
    if (failed > 0) {
      toast(`${count(failed, 'chat', 'chats')} could not be deleted.`, 'warn');
    } else {
      toast(`Moved to the vault, and deleted ${count(deleting.length, 'chat', 'chats')}.`, 'info');
    }
  };

  return (
    <Dialog
      title={
        several ? `Move ${title} to the vault?` : `Move “${title || 'Untitled'}” to the vault?`
      }
      onClose={cancelVaultMove}
    >
      <p style={{ fontSize: '0.9rem', marginTop: 0 }}>
        {several
          ? 'From then on the assistant never reads them: they are taken out of search, and their comments and tags are removed. If the vault is encrypted, their version history is removed too.'
          : 'From then on the assistant never reads it: it is taken out of search, and its comments and tags are removed. If the vault is encrypted, its version history is removed too.'}
      </p>
      <div className="vault-chats" aria-live="polite">
        {found === 'checking' && (
          <p className="hint">
            Looking for other chats that have {several ? 'their' : 'its'} text…
          </p>
        )}
        {found === 'failed' && (
          <p className="hint">
            Bacon could not check whether earlier chats have {several ? 'their' : 'its'} text,
            because the engine that keeps them did not answer.
          </p>
        )}
        {chats.length > 0 && (
          <fieldset>
            <legend>
              {count(chats.length, 'other chat was', 'other chats were')} sent text from{' '}
              {several ? 'these notes' : 'this note'} and will still have it. Tick any you want to
              delete for good:
            </legend>
            {chats.length > 1 && (
              <label className="field-row vault-chats-all">
                <input
                  type="checkbox"
                  checked={deleting.length === chats.length}
                  onChange={() =>
                    setTicked(
                      deleting.length === chats.length ? new Set() : new Set(chats.map(quotingKey))
                    )
                  }
                />
                All of them
              </label>
            )}
            <div className="vault-chats-list">
              {chats.map((c) => (
                <label key={quotingKey(c)} className="field-row">
                  <input
                    type="checkbox"
                    checked={ticked.has(quotingKey(c))}
                    onChange={() => toggle(quotingKey(c))}
                  />
                  <span className="vault-chat-title">{c.title.trim() || 'Untitled'}</span>
                  <span className="hint">{quotingPlace(c)}</span>
                </label>
              ))}
            </div>
          </fieldset>
        )}
        {typeof found !== 'string' && found.unchecked > 0 && (
          <p className="hint">
            {count(found.unchecked, 'chat', 'chats')} could not be read, so{' '}
            {found.unchecked === 1 ? 'it' : 'they'} may have {several ? 'their' : 'its'} text too.
          </p>
        )}
      </div>
      <div className="form-actions">
        <button
          className={deleting.length > 0 ? 'danger-btn' : 'primary-btn'}
          onClick={() => void move()}
        >
          {deleting.length > 0
            ? `Move, and delete ${count(deleting.length, 'chat', 'chats')}`
            : 'Move to vault'}
        </button>
        <button className="ghost-btn" data-close onClick={cancelVaultMove}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
