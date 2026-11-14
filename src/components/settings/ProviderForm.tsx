import { useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { ProviderProfile, ProviderView } from '@/lib/types';

const TYPES = [
  { id: 'openai', label: 'OpenAI', base: 'https://api.openai.com/v1' },
  { id: 'anthropic', label: 'Anthropic', base: 'https://api.anthropic.com' },
  { id: 'openrouter', label: 'OpenRouter', base: 'https://openrouter.ai/api/v1' },
  { id: 'ollama', label: 'Ollama (self-hosted)', base: 'http://localhost:11434' },
  { id: 'fireworks', label: 'Fireworks', base: 'https://api.fireworks.ai/inference/v1' },
  { id: 'deepinfra', label: 'DeepInfra', base: 'https://api.deepinfra.com/v1/openai' },
  { id: 'custom_openai', label: 'Custom OpenAI-compatible', base: '' },
];

function emptyProfile(): ProviderProfile {
  return {
    id: '',
    name: '',
    provider_type: 'openai',
    base_url: 'https://api.openai.com/v1',
    models: [],
    is_trusted: false,
    temperature: null,
    top_p: null,
    top_k: null,
    min_p: null,
    presence_penalty: null,
    frequency_penalty: null,
    max_tokens: null,
    context_length: null,
    parallel_slots: null,
    supports_tools: null,
    supports_vision: false,
    created_at: '',
  };
}

interface ProviderFormProps {
  initial?: ProviderView;
  onSaved: () => void;
  onCancel: () => void;
}

export default function ProviderForm({ initial, onSaved, onCancel }: ProviderFormProps) {
  const [profile, setProfile] = useState<ProviderProfile>(
    initial ? { ...initial } : emptyProfile()
  );
  const [secret, setSecret] = useState('');
  const [model, setModel] = useState(initial?.models[0] ?? '');
  const [models, setModels] = useState<string[]>([]);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<{ ok: boolean; text: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const set = <K extends keyof ProviderProfile>(key: K, value: ProviderProfile[K]) =>
    setProfile((p) => ({ ...p, [key]: value }));

  // The form edits the first (default) model; any others the profile carries
  // are kept as they are.
  const withModel = () => {
    const rest = profile.models.slice(1).filter((m) => m !== model);
    return model ? [model, ...rest] : rest;
  };

  const changeType = (typeId: string) => {
    const type = TYPES.find((t) => t.id === typeId);
    setProfile((p) => ({
      ...p,
      provider_type: typeId,
      base_url: type?.base ?? p.base_url,
    }));
  };

  const test = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const text = await ipc.testProviderDraft({ ...profile, models: withModel() }, secret || null);
      setTestResult({ ok: true, text });
    } catch (e) {
      setTestResult({ ok: false, text: String(e) });
    } finally {
      setTesting(false);
    }
  };

  const fetchModels = async () => {
    setError(null);
    try {
      const list = await ipc.discoverProviderModels(profile.base_url, profile.id || null);
      setModels(list);
      if (list.length === 0) setError('The endpoint listed no models.');
    } catch (e) {
      setError(String(e));
    }
  };

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const saved = await ipc.upsertProvider(
        { ...profile, models: withModel() },
        secret === '' ? null : secret
      );
      if (!initial) {
        await ipc.setDefaultProvider(saved.id).catch(() => {});
      }
      onSaved();
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  };

  const requiresKey = !['ollama', 'custom_openai'].includes(profile.provider_type);

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <div className="field">
        <label htmlFor="prov-name">Name</label>
        <input
          id="prov-name"
          value={profile.name}
          onChange={(e) => set('name', e.target.value)}
          placeholder="My provider"
          required
        />
      </div>
      <div className="field">
        <label htmlFor="prov-type">Provider</label>
        <select
          id="prov-type"
          value={profile.provider_type}
          onChange={(e) => changeType(e.target.value)}
        >
          {TYPES.map((t) => (
            <option key={t.id} value={t.id}>
              {t.label}
            </option>
          ))}
        </select>
      </div>
      <div className="field">
        <label htmlFor="prov-base">Base URL</label>
        <input
          id="prov-base"
          value={profile.base_url}
          onChange={(e) => set('base_url', e.target.value)}
          required
        />
      </div>
      <div className="field">
        <label htmlFor="prov-key">
          API key {requiresKey ? '' : '(optional)'}
          {initial?.has_secret && secret === '' ? ' — stored; leave blank to keep' : ''}
        </label>
        <input
          id="prov-key"
          type="password"
          value={secret}
          onChange={(e) => setSecret(e.target.value)}
          autoComplete="off"
        />
      </div>
      <div className="field">
        <label htmlFor="prov-model">Model</label>
        <div className="field-row">
          <input
            id="prov-model"
            value={model}
            onChange={(e) => setModel(e.target.value)}
            list="prov-model-list"
            placeholder="model name"
            style={{ flex: 1 }}
          />
          <button type="button" className="ghost-btn" onClick={() => void fetchModels()}>
            Fetch models
          </button>
        </div>
        <datalist id="prov-model-list">
          {models.map((m) => (
            <option key={m} value={m} />
          ))}
        </datalist>
      </div>
      <details>
        <summary style={{ fontSize: '0.85rem', cursor: 'pointer' }}>Sampling and limits</summary>
        <div className="field-row" style={{ flexWrap: 'wrap', marginTop: '0.6rem' }}>
          {(
            [
              ['temperature', 'Temperature'],
              ['top_p', 'Top P'],
              ['max_tokens', 'Max tokens'],
              ['context_length', 'Context length'],
              ['parallel_slots', 'Parallel slots'],
            ] as const
          ).map(([key, label]) => (
            <div className="field" key={key} style={{ width: '150px' }}>
              <label htmlFor={`prov-${key}`}>{label}</label>
              <input
                id={`prov-${key}`}
                type="number"
                step="any"
                value={profile[key] ?? ''}
                onChange={(e) => set(key, e.target.value === '' ? null : Number(e.target.value))}
              />
            </div>
          ))}
        </div>
        <div className="field">
          <label htmlFor="prov-tools">
            <input
              id="prov-tools"
              type="checkbox"
              checked={profile.supports_tools !== false}
              onChange={(e) => set('supports_tools', e.target.checked ? null : false)}
            />{' '}
            This model can call tools
          </label>
        </div>
        <div className="field">
          <label htmlFor="prov-vision">
            <input
              id="prov-vision"
              type="checkbox"
              checked={profile.supports_vision}
              onChange={(e) => set('supports_vision', e.target.checked)}
            />{' '}
            This model supports vision (reading images)
          </label>
        </div>
      </details>
      {testResult && (
        <p className={testResult.ok ? 'form-ok' : 'form-error'} role="status">
          {testResult.text}
        </p>
      )}
      {error && <p className="form-error">{error}</p>}
      <div className="form-actions">
        <button type="submit" className="primary-btn" disabled={saving}>
          {saving ? 'Saving…' : 'Save provider'}
        </button>
        <button type="button" className="ghost-btn" onClick={() => void test()} disabled={testing}>
          {testing ? 'Testing…' : 'Test connection'}
        </button>
        <button type="button" className="ghost-btn" data-close onClick={onCancel}>
          Cancel
        </button>
      </div>
    </form>
  );
}
