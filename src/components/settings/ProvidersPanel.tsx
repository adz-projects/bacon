import { useCallback, useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import { moveRanked } from '@/lib/ranking';
import type { ProviderView } from '@/lib/types';
import { useConfigStore } from '@/stores/configStore';
import Dialog from '@/components/shared/Dialog';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import ProviderForm from './ProviderForm';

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

  const [reordering, setReordering] = useState(false);
  const move = async (index: number, delta: number) => {
    setReordering(true);
    setMessage(null);
    try {
      await ipc.reorderProviders(
        moveRanked(
          providers.map((p) => p.id),
          index,
          delta
        )
      );
      await refresh();
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
      await refresh();
    } finally {
      setReordering(false);
    }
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
            seconds (or fails), the next one takes the question. Use the arrows to rank them.
          </p>
        </div>
      )}
      {providers.map((p, index) => (
        <div className="card" key={p.id}>
          <div className="card-row">
            {providers.length > 1 && (
              <div className="rank-controls" role="group" aria-label={`Rank of ${p.name}`}>
                <button
                  className="ghost-btn rank-btn"
                  disabled={index === 0 || reordering}
                  onClick={() => void move(index, -1)}
                  aria-label={`Rank ${p.name} higher`}
                  title="Try this one earlier"
                >
                  ▲
                </button>
                <button
                  className="ghost-btn rank-btn"
                  disabled={index === providers.length - 1 || reordering}
                  onClick={() => void move(index, 1)}
                  aria-label={`Rank ${p.name} lower`}
                  title="Try this one later"
                >
                  ▼
                </button>
              </div>
            )}
            <div className="grow">
              <div className="card-title">
                {providers.length > 1 && <span className="rank-number">{index + 1}.</span>} {p.name}{' '}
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
