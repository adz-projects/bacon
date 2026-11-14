import { useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { DecisionModelSettings, ProbeResult } from '@/lib/types';
import EmbeddingModelCard from './EmbeddingModelCard';
import { useConfigStore } from '@/stores/configStore';

const DIALECTS = [
  { value: 'systemone', label: 'Self-hosted (llama-server)' },
  { value: 'systemone-url', label: 'Hosted endpoint (URL + key)' },
];

/** Settings → Helper models. Small models that do quick jobs for Bacon so the
    provider model does not have to. Today: the decision model, which files new
    notes by answering a series of yes/no questions. Optional — without it, or
    when its server cannot be reached, filing uses the provider model. */
export default function HelperModelsPanel() {
  const saved = useConfigStore((s) => s.config?.decision_model);
  const [draft, setDraft] = useState<DecisionModelSettings | null>(null);
  // undefined = leave the stored key alone, '' = clear it, text = replace it.
  const [key, setKey] = useState<string | undefined>(undefined);
  const [keySet, setKeySet] = useState(false);
  const [probe, setProbe] = useState<ProbeResult | null>(null);
  const [testing, setTesting] = useState(false);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    if (saved && !draft) setDraft(saved);
  }, [saved, draft]);
  useEffect(() => {
    void ipc
      .getDecisionModelKeySet()
      .then(setKeySet)
      .catch(() => {});
  }, []);

  if (!draft) return null;
  const hosted = draft.dialect === 'systemone-url';
  const edit = (patch: Partial<DecisionModelSettings>) => {
    setDraft({ ...draft, ...patch });
    setProbe(null);
    setMessage(null);
  };

  const test = async () => {
    setTesting(true);
    setProbe(null);
    try {
      setProbe(
        await ipc.testDecisionModel(
          draft.dialect,
          draft.url,
          key ?? null,
          draft.model && draft.model.trim() ? draft.model : null
        )
      );
    } catch (e) {
      setProbe({ ok: false, rtt_ms: null, error: String(e) });
    } finally {
      setTesting(false);
    }
  };

  const save = async () => {
    setSaving(true);
    setMessage(null);
    try {
      if (key !== undefined) {
        await ipc.setDecisionModelKey(key);
        setKeySet(key.trim() !== '');
        setKey(undefined);
      }
      await ipc.patchConfig({
        decision_model: {
          enabled: draft.enabled,
          dialect: draft.dialect,
          url: draft.url.trim(),
          model: draft.model && draft.model.trim() ? draft.model.trim() : null,
        },
      });
      setMessage({ ok: true, text: 'Saved.' });
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <h2>Helper models</h2>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        Small, fast models that do quick jobs so your provider model does not have to.
      </p>

      <EmbeddingModelCard />

      <h3>Decision model</h3>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        A small classifier (such as Liquid d1) that answers yes/no questions. When it is on, Bacon
        files each new note by asking it, for every folder, “does this note belong here?” — and the
        most confident yes wins. It runs on a server you point Bacon at, not inside Bacon. Optional:
        if it is off, or its server cannot be reached, your provider model files the note instead.
      </p>

      <div className="field">
        <label className="field-row" style={{ gap: '0.5rem' }}>
          <input
            type="checkbox"
            checked={draft.enabled}
            onChange={(e) => edit({ enabled: e.target.checked })}
          />
          Use the decision model to file new notes
        </label>
      </div>

      <div className="field">
        <label htmlFor="dm-dialect">Type</label>
        <select
          id="dm-dialect"
          value={draft.dialect}
          onChange={(e) => edit({ dialect: e.target.value })}
        >
          {DIALECTS.map((d) => (
            <option key={d.value} value={d.value}>
              {d.label}
            </option>
          ))}
        </select>
      </div>

      <div className="field">
        <label htmlFor="dm-url">Endpoint</label>
        <input
          id="dm-url"
          value={draft.url}
          placeholder="http://127.0.0.1:8080"
          onChange={(e) => edit({ url: e.target.value })}
        />
        <span className="hint">
          {hosted
            ? 'The full System One endpoint of a hosted gateway, used exactly as given.'
            : 'The root of a llama-server running the model (it answers on /v1/systemone). It must be reachable from this computer.'}
        </span>
      </div>

      {hosted && (
        <>
          <div className="field">
            <label htmlFor="dm-model">Model</label>
            <input
              id="dm-model"
              value={draft.model ?? ''}
              placeholder="the gateway's model id"
              onChange={(e) => edit({ model: e.target.value })}
            />
          </div>
          <div className="field">
            <label htmlFor="dm-key">API key</label>
            <input
              id="dm-key"
              type="password"
              autoComplete="off"
              value={key ?? ''}
              placeholder={keySet && key === undefined ? '•••••••• (key set)' : 'Bearer token'}
              onChange={(e) => {
                setKey(e.target.value);
                setProbe(null);
              }}
            />
            <span className="hint">Kept in the system keychain, never in the settings file.</span>
          </div>
        </>
      )}

      <div className="form-actions">
        <button
          className="ghost-btn"
          onClick={() => void test()}
          disabled={testing || !draft.url.trim()}
        >
          {testing ? 'Testing…' : 'Test'}
        </button>
        <button className="primary-btn" onClick={() => void save()} disabled={saving}>
          {saving ? 'Saving…' : 'Save'}
        </button>
      </div>
      {probe && (
        <p className={probe.ok ? 'form-ok' : 'form-error'} role="status">
          {probe.ok
            ? `Working — it answered in ${probe.rtt_ms} ms.`
            : (probe.error ?? 'It did not answer.')}
        </p>
      )}
      {message && (
        <p className={message.ok ? 'form-ok' : 'form-error'} role="status">
          {message.text}
        </p>
      )}
    </>
  );
}
