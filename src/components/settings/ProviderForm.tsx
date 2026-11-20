import { useEffect, useMemo, useState } from 'react';
import { ipc } from '@/lib/ipc';
import { priceHint } from '@/lib/models';
import type { ModelInfo, ProviderProfile, ProviderView } from '@/lib/types';

const TYPES = [
  { id: 'openai', label: 'OpenAI', base: 'https://api.openai.com/v1' },
  { id: 'anthropic', label: 'Anthropic', base: 'https://api.anthropic.com' },
  { id: 'openrouter', label: 'OpenRouter', base: 'https://openrouter.ai/api/v1' },
  { id: 'ollama', label: 'Ollama (self-hosted)', base: 'http://localhost:11434' },
  { id: 'fireworks', label: 'Fireworks', base: 'https://api.fireworks.ai/inference/v1' },
  { id: 'deepinfra', label: 'DeepInfra', base: 'https://api.deepinfra.com/v1/openai' },
  { id: 'custom_openai', label: 'Custom OpenAI-compatible', base: '' },
];

/** The service's own name, offered as the provider's name. */
function typeName(typeId: string): string {
  const label = TYPES.find((t) => t.id === typeId)?.label ?? '';
  return typeId === 'ollama' ? 'Ollama' : typeId === 'custom_openai' ? '' : label;
}

function emptyProfile(): ProviderProfile {
  return {
    id: '',
    name: 'OpenAI',
    provider_type: 'openai',
    base_url: 'https://api.openai.com/v1',
    models: [],
    disabled_models: [],
    vision_models: [],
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
    created_at: '',
  };
}

/** A ticked box: switch every listed model on. */
function CheckAllIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <rect x="2" y="2" width="12" height="12" rx="2" stroke="currentColor" strokeWidth="1.4" />
      <path
        d="M5 8.2l2 2 4-4.4"
        stroke="currentColor"
        strokeWidth="1.6"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

/** An empty box: switch every listed model off. */
function UncheckAllIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <rect x="2" y="2" width="12" height="12" rx="2" stroke="currentColor" strokeWidth="1.4" />
    </svg>
  );
}

interface ProviderFormProps {
  initial?: ProviderView;
  onSaved: () => void;
  onCancel: () => void;
}

/** Add or edit a provider: where it is, its key, and which of its models
    Bacon may use (Settings → AI models offers only the switched-on ones). */
export default function ProviderForm({ initial, onSaved, onCancel }: ProviderFormProps) {
  // A `ProviderView`'s display-only fields ride along; the backend ignores them.
  const [profile, setProfile] = useState<ProviderProfile>(() =>
    initial ? { ...initial } : emptyProfile()
  );
  const [secret, setSecret] = useState('');
  const [described, setDescribed] = useState<ModelInfo[]>([]);
  const [filter, setFilter] = useState('');
  const [fetching, setFetching] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<{ ok: boolean; text: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const set = <K extends keyof ProviderProfile>(key: K, value: ProviderProfile[K]) =>
    setProfile((p) => ({ ...p, [key]: value }));

  // Describe (and rank) the listed models whenever the list changes. Marks
  // are left out so `vision` below is what the catalog says on its own.
  const modelList = profile.models.join('\n');
  useEffect(() => {
    let live = true;
    if (profile.models.length === 0) {
      setDescribed([]);
      return;
    }
    void ipc
      .describeProviderModels({ ...profile, disabled_models: [], vision_models: [] })
      .then((list) => live && setDescribed(list))
      .catch(() => live && setDescribed([]));
    return () => {
      live = false;
    };
    // Only a new list (or provider type) changes the descriptions.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [modelList, profile.provider_type, profile.base_url]);

  const changeType = (typeId: string) => {
    const type = TYPES.find((t) => t.id === typeId);
    setProfile((p) => ({
      ...p,
      provider_type: typeId,
      base_url: type?.base ?? p.base_url,
      // A name the user has not changed follows the service.
      name: p.name === '' || p.name === typeName(p.provider_type) ? typeName(typeId) : p.name,
      models: [],
      disabled_models: [],
      vision_models: [],
    }));
  };

  const fetchModels = async () => {
    setError(null);
    setFetching(true);
    try {
      const list = await ipc.discoverProviderModels(
        profile.provider_type,
        profile.base_url,
        profile.id || null,
        secret || null
      );
      if (list.length === 0) setError('The provider listed no models.');
      // New models start switched on; marks on models still listed stay.
      setProfile((p) => ({
        ...p,
        models: list,
        disabled_models: p.disabled_models.filter((m) => list.includes(m)),
        vision_models: p.vision_models.filter((m) => list.includes(m)),
      }));
    } catch (e) {
      setError(String(e));
    } finally {
      setFetching(false);
    }
  };

  const test = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const text = await ipc.testProviderDraft(profile, secret || null);
      setTestResult({ ok: true, text });
    } catch (e) {
      setTestResult({ ok: false, text: String(e) });
    } finally {
      setTesting(false);
    }
  };

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      await ipc.upsertProvider(profile, secret === '' ? null : secret);
      onSaved();
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  };

  const shown = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return described;
    return described.filter(
      (m) => m.name.toLowerCase().includes(q) || m.model.toLowerCase().includes(q)
    );
  }, [described, filter]);

  const isOn = (model: string) => !profile.disabled_models.includes(model);
  const toggle = (model: string, on: boolean) =>
    set(
      'disabled_models',
      on ? profile.disabled_models.filter((m) => m !== model) : [...profile.disabled_models, model]
    );
  // Check / uncheck every model the filter shows (all of them when empty).
  const setAll = (on: boolean) => {
    const ids = new Set(shown.map((m) => m.model));
    const rest = profile.disabled_models.filter((m) => !ids.has(m));
    set('disabled_models', on ? rest : [...rest, ...ids]);
  };
  const markVision = (model: string, on: boolean) =>
    set(
      'vision_models',
      on ? [...profile.vision_models, model] : profile.vision_models.filter((m) => m !== model)
    );

  const enabledCount = profile.models.filter(isOn).length;
  const requiresKey = !['ollama', 'custom_openai'].includes(profile.provider_type);

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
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
        <div className="model-list-head">
          <span className="model-list-title">
            Models
            {profile.models.length > 0 && (
              <span className="hint">
                {' '}
                — {enabledCount} of {profile.models.length} on
              </span>
            )}
          </span>
          <button
            type="button"
            className="ghost-btn"
            onClick={() => void fetchModels()}
            disabled={fetching}
          >
            {fetching ? 'Fetching…' : profile.models.length ? 'Fetch again' : 'Fetch models'}
          </button>
        </div>
        {profile.models.length === 0 ? (
          <p className="hint">
            Fetch the provider&apos;s models, then switch off any Bacon should never use.
          </p>
        ) : (
          <>
            <div className="field-row model-list-tools">
              <input
                type="search"
                aria-label="Filter models"
                placeholder="Filter models"
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
                style={{ flex: 1 }}
              />
              <button
                type="button"
                className="icon-btn"
                onClick={() => setAll(true)}
                aria-label={filter.trim() ? 'Check all shown models' : 'Check all models'}
                title={filter.trim() ? 'Check all shown models' : 'Check all models'}
              >
                <CheckAllIcon />
              </button>
              <button
                type="button"
                className="icon-btn"
                onClick={() => setAll(false)}
                aria-label={filter.trim() ? 'Uncheck all shown models' : 'Uncheck all models'}
                title={filter.trim() ? 'Uncheck all shown models' : 'Uncheck all models'}
              >
                <UncheckAllIcon />
              </button>
            </div>
            <ul className="model-checklist" aria-label="Models Bacon may use">
              {shown.map((m) => {
                const id = `prov-model-${m.model}`;
                const marked = profile.vision_models.includes(m.model);
                return (
                  <li key={m.model}>
                    <input
                      id={id}
                      type="checkbox"
                      checked={isOn(m.model)}
                      onChange={(e) => toggle(m.model, e.target.checked)}
                    />
                    <label htmlFor={id} className="model-name" title={m.model}>
                      {m.name}
                      {m.name !== m.model && <span className="model-id">{m.model}</span>}
                    </label>
                    {m.price_tier && (
                      <span className="price-tier" title={priceHint(m) ?? undefined}>
                        {m.price_tier}
                      </span>
                    )}
                    {m.vision ? (
                      <span className="badge" title="This model reads images">
                        vision
                      </span>
                    ) : (
                      <label className="vision-mark" title="Mark if this model reads images">
                        <input
                          type="checkbox"
                          checked={marked}
                          onChange={(e) => markVision(m.model, e.target.checked)}
                        />{' '}
                        vision
                      </label>
                    )}
                  </li>
                );
              })}
              {shown.length === 0 && <li className="hint">No model matches the filter.</li>}
            </ul>
            <p className="hint">
              Ordered by intelligence and how recent each model is. $ is up to $3 per million output
              tokens, $$ up to $8, $$$ more.
            </p>
          </>
        )}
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
            These models can call tools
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
