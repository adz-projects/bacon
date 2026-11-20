import { useCallback, useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { ProviderView } from '@/lib/types';
import Dialog from '@/components/shared/Dialog';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import ProviderForm from './ProviderForm';

const TIER_LABEL = { local: 'local', personal: 'personal network', remote: 'remote' } as const;

/** Settings → Providers: the services Bacon reaches models through, each
    with its key and the models it may use. Which model does what is
    Settings → AI models. */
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
      <p className="hint" style={{ marginTop: 0 }}>
        Bacon never talks to a model provider directly — every AI feature goes through the engine
        using a provider you add here. The question and the passages it retrieves are sent to the
        provider of the model that answers. Choose which model does what in AI models.
      </p>
      {message && (
        <p className={message.ok ? 'form-ok' : 'form-error'} role="status">
          {message.text}
        </p>
      )}
      {providers.map((p) => {
        const on = p.models.filter((m) => !p.disabled_models.includes(m)).length;
        return (
          <div className="card" key={p.id}>
            <div className="card-row">
              <div className="grow">
                <div className="card-title">{p.name}</div>
                <div className="card-sub">
                  {p.provider_type} · {TIER_LABEL[p.network_tier]} ·{' '}
                  {p.models.length === 0
                    ? 'no models'
                    : `${on} of ${p.models.length} model${p.models.length === 1 ? '' : 's'} on`}
                  {p.requires_key && !p.has_secret ? ' · missing API key' : ''}
                </div>
              </div>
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
              <button className="danger-btn" onClick={() => setDeleting(p)}>
                Delete
              </button>
            </div>
          </div>
        );
      })}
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
          message="The provider and its stored API key are removed, including from the engine. Any AI use that ran on one of its models will need a new model."
          confirmLabel="Delete provider"
          danger
          onConfirm={() => void act(deleting.id, () => ipc.deleteProvider(deleting.id))}
          onClose={() => setDeleting(null)}
        />
      )}
    </>
  );
}
