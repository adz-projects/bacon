import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from 'react';
import { ipc } from '@/lib/ipc';
import { dropIndex, moveToIndex } from '@/lib/ranking';
import type { ProviderView } from '@/lib/types';
import { useConfigStore } from '@/stores/configStore';
import Dialog from '@/components/shared/Dialog';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import ProviderForm from './ProviderForm';

function GripIcon() {
  return (
    <svg width="12" height="16" viewBox="0 0 12 16" fill="currentColor" aria-hidden="true">
      {[3, 8, 13].flatMap((y) =>
        [3, 9].map((x) => <circle key={`${x}-${y}`} cx={x} cy={y} r="1.3" />)
      )}
    </svg>
  );
}

const TIER_LABEL = { local: 'local', personal: 'personal network', remote: 'remote' } as const;

export default function ProvidersPanel() {
  const [providers, setProviders] = useState<ProviderView[]>([]);
  const [editing, setEditing] = useState<ProviderView | 'new' | null>(null);
  const [deleting, setDeleting] = useState<ProviderView | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  const refresh = useCallback(async () => {
    setProviders(await ipc.listProviders());
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const savedTimeout = useConfigStore((s) => s.config?.provider_timeout_secs ?? 45);
  const [timeoutText, setTimeoutText] = useState<string | null>(null);
  const timeout = timeoutText ?? String(savedTimeout);
  const saveTimeout = async () => {
    if (timeoutText === null) return;
    const secs = Math.min(600, Math.max(5, Math.round(Number(timeoutText)) || savedTimeout));
    setTimeoutText(null);
    if (secs === savedTimeout) return;
    try {
      await ipc.patchConfig({ provider_timeout_secs: secs });
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    }
  };

  // Ranking: drag a card by its grip (pointer events — HTML5 drag is swallowed
  // by the window's native file-drop handler), or focus the grip and use the
  // arrow keys.
  const listRef = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<{ id: string; to: number } | null>(null);

  const applyOrder = async (ids: string[]) => {
    setMessage(null);
    // Show the new order at once; the engine and config catch up behind it.
    setProviders((prev) =>
      ids.flatMap((id) => {
        const p = prev.find((x) => x.id === id);
        return p ? [p] : [];
      })
    );
    try {
      await ipc.reorderProviders(ids);
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    }
    await refresh();
  };

  const startDrag = (e: ReactPointerEvent<HTMLElement>, id: string) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const ids = providers.map((p) => p.id);
    const from = ids.indexOf(id);
    let to = from;
    const centres = () =>
      [...(listRef.current?.querySelectorAll<HTMLElement>('[data-rank-card]') ?? [])].map((el) => {
        const r = el.getBoundingClientRect();
        return r.top + r.height / 2;
      });
    const onMove = (ev: globalThis.PointerEvent) => {
      to = dropIndex(centres(), from, ev.clientY);
      setDrag({ id, to });
    };
    const end = (commit: boolean) => {
      window.removeEventListener('pointermove', onMove, true);
      window.removeEventListener('pointerup', onUp, true);
      window.removeEventListener('pointercancel', onCancel, true);
      window.removeEventListener('keydown', onKey, true);
      document.documentElement.classList.remove('is-dragging');
      setDrag(null);
      if (commit && to !== from) void applyOrder(moveToIndex(ids, from, to));
    };
    const onUp = () => end(true);
    const onCancel = () => end(false);
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') end(false);
    };
    document.documentElement.classList.add('is-dragging');
    setDrag({ id, to: from });
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', onUp, true);
    window.addEventListener('pointercancel', onCancel, true);
    window.addEventListener('keydown', onKey, true);
  };

  const onGripKey = (e: ReactKeyboardEvent<HTMLElement>, index: number) => {
    const delta = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : 0;
    if (!delta) return;
    e.preventDefault();
    const ids = providers.map((p) => p.id);
    const next = moveToIndex(ids, index, index + delta);
    if (next !== ids) void applyOrder(next);
  };

  const act = async (id: string, fn: () => Promise<unknown>, okText?: string) => {
    setBusyId(id);
    setMessage(null);
    try {
      await fn();
      if (okText) setMessage({ ok: true, text: okText });
      await refresh();
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    } finally {
      setBusyId(null);
    }
  };

  return (
    <>
      <h2>Providers</h2>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        Bacon never talks to a model provider directly — every AI feature goes through the engine
        using the provider you pick here. The question and the passages it retrieves are sent to
        that provider.
      </p>
      {message && (
        <p className={message.ok ? 'form-ok' : 'form-error'} role="status">
          {message.text}
        </p>
      )}
      {providers.length > 1 && (
        <div className="field">
          <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', margin: '0 0 0.5rem' }}>
            Providers are tried in this order. If one does not start answering within{' '}
            <input
              type="number"
              min={5}
              max={600}
              aria-label="Seconds before trying the next provider"
              style={{ width: '4.5rem' }}
              value={timeout}
              onChange={(e) => setTimeoutText(e.target.value)}
              onBlur={() => void saveTimeout()}
            />{' '}
            seconds (or fails), the next one takes the question. Drag a provider by its grip to rank
            it.
          </p>
        </div>
      )}
      <div ref={listRef}>
        {providers.map((p, index) => (
          <div
            className={`card${drag?.id === p.id ? ' dragging' : ''}${
              drag && drag.to === index && drag.id !== p.id
                ? drag.to > providers.findIndex((x) => x.id === drag.id)
                  ? ' drop-after'
                  : ' drop-before'
                : ''
            }`}
            key={p.id}
            data-rank-card
          >
            <div className="card-row">
              {providers.length > 1 && (
                <button
                  className="rank-grip"
                  aria-label={`Rank of ${p.name}: drag to reorder, or use the up and down arrow keys`}
                  title="Drag to reorder"
                  onPointerDown={(e) => startDrag(e, p.id)}
                  onKeyDown={(e) => onGripKey(e, index)}
                >
                  <GripIcon />
                </button>
              )}
              <div className="grow">
                <div className="card-title">
                  {providers.length > 1 && <span className="rank-number">{index + 1}.</span>}{' '}
                  {p.name}{' '}
                  {p.active && (
                    <span className="badge badge-ok">
                      {providers.length > 1 ? 'first choice' : 'default'}
                    </span>
                  )}
                </div>
                <div className="card-sub">
                  {p.provider_type} · {p.models[0] ?? 'no model'} · {TIER_LABEL[p.network_tier]}
                  {p.requires_key && !p.has_secret ? ' · missing API key' : ''}
                </div>
              </div>
              {!p.active && index === 0 && (
                <button
                  className="ghost-btn"
                  disabled={busyId === p.id}
                  onClick={() => void act(p.id, () => ipc.setDefaultProvider(p.id), 'Default set')}
                >
                  Set default
                </button>
              )}
              <button
                className="ghost-btn"
                disabled={busyId === p.id}
                onClick={() =>
                  void act(p.id, () => ipc.testProviderConnection(p.id), 'Connection OK')
                }
              >
                Test
              </button>
              <button className="ghost-btn" onClick={() => setEditing(p)}>
                Edit
              </button>
              <button
                className="ghost-btn"
                onClick={() => void act(p.id, () => ipc.duplicateProvider(p.id))}
              >
                Duplicate
              </button>
              <button className="danger-btn" onClick={() => setDeleting(p)}>
                Delete
              </button>
            </div>
          </div>
        ))}
      </div>
      <button className="primary-btn" onClick={() => setEditing('new')}>
        Add provider
      </button>

      {editing && (
        <Dialog
          title={editing === 'new' ? 'Add provider' : `Edit ${editing.name}`}
          onClose={() => setEditing(null)}
        >
          <ProviderForm
            initial={editing === 'new' ? undefined : editing}
            onSaved={() => {
              setEditing(null);
              void refresh();
            }}
            onCancel={() => setEditing(null)}
          />
        </Dialog>
      )}
      {deleting && (
        <ConfirmDialog
          title={`Delete ${deleting.name}?`}
          message="The card and its stored API key are removed, including from the engine."
          confirmLabel="Delete provider"
          danger
          onConfirm={() => void act(deleting.id, () => ipc.deleteProvider(deleting.id))}
          onClose={() => setDeleting(null)}
        />
      )}
    </>
  );
}
