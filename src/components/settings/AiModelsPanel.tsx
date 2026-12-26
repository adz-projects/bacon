import { useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import {
  groupByProvider,
  modelKey,
  modelLabel,
  parseModelKey,
  priceHint,
  sameModel,
} from '@/lib/models';
import type {
  AiDefaults,
  CardEffort,
  ModelInfo,
  ModelRef,
  ModelUse,
  UseDefault,
} from '@/lib/types';
import { useConfigDraft } from './useConfigDraft';

const USES: { key: ModelUse; label: string; hint: string }[] = [
  {
    key: 'comments',
    label: 'Comments',
    hint: 'Replies in comment threads. Quick exchanges: a low effort keeps them fast.',
  },
  {
    key: 'partner',
    label: 'Writing partner',
    hint: 'Where each partner chat starts; a chat can still switch models from its own picker.',
  },
  {
    key: 'ask',
    label: 'Ask everything and folder chat',
    hint: 'Questions over the whole library, or over one folder.',
  },
  {
    key: 'organize',
    label: 'Tagging and organizing',
    hint: 'Filing, tagging and titles, and reading scanned pages and images — so only models that read images are offered.',
  },
];

/** "Medium (3 of 5)" — the level and where it sits on the model's ladder. */
function levelLabel(option: CardEffort['options'][number], max: number): string {
  if (option.stars === 0 || max <= 1) return option.name;
  return `${option.name} (${option.stars} of ${max})`;
}

/** Settings → AI models: the model, reasoning effort and optional fallback
    model of each AI use. Models come from the switched-on models of every
    provider, strongest recent ones first. */
export default function AiModelsPanel() {
  const { draft, set, save, saving, error } = useConfigDraft();
  const [models, setModels] = useState<ModelInfo[] | null>(null);
  const providerKey = JSON.stringify(
    draft?.providers.map((p) => [p.id, p.name, p.models, p.disabled_models, p.vision_models]) ??
      null
  );

  useEffect(() => {
    let live = true;
    void ipc
      .listModels()
      .then((list) => live && setModels(list))
      .catch(() => live && setModels([]));
    return () => {
      live = false;
    };
  }, [providerKey]);

  if (!draft) return null;

  const update = (key: keyof AiDefaults, next: UseDefault) =>
    set('ai_defaults', { ...draft.ai_defaults, [key]: next });

  const timeoutText = String(draft.provider_timeout_secs);
  const setTimeoutText = (text: string) => {
    const secs = Math.round(Number(text));
    if (Number.isFinite(secs)) set('provider_timeout_secs', Math.min(600, Math.max(5, secs)));
  };

  return (
    <>
      <h2>AI models</h2>
      <p className="hint" style={{ maxWidth: '640px' }}>
        Which model each part of Bacon uses, and how hard it reasons. If a model doesn&apos;t
        answer, its fallback (when you add one) takes over; nothing else is tried. Models come from
        the ones switched on in Providers.
      </p>
      {draft.providers.length === 0 ? (
        <p className="hint">Add a provider first (Settings → Providers).</p>
      ) : models === null ? (
        <p className="hint">Loading models…</p>
      ) : (
        <>
          <div className="field">
            <label htmlFor="ai-timeout">
              Seconds a model may stay silent before its fallback takes over
            </label>
            <input
              id="ai-timeout"
              type="number"
              min={5}
              max={600}
              style={{ width: '6rem' }}
              defaultValue={timeoutText}
              key={timeoutText}
              onBlur={(e) => setTimeoutText(e.target.value)}
            />
          </div>
          {USES.map((use) => (
            <UseCard
              key={use.key}
              id={use.key}
              label={use.label}
              hint={use.hint}
              models={use.key === 'organize' ? models.filter((m) => m.vision) : models}
              value={draft.ai_defaults[use.key]}
              onChange={(next) => update(use.key, next)}
            />
          ))}
          <SummaryModelCard
            models={models}
            value={draft.summary_model}
            onChange={(next) => set('summary_model', next)}
          />
        </>
      )}
      {error && <p className="form-error">{error}</p>}
      <div className="form-actions">
        <button className="primary-btn" onClick={() => void save()} disabled={saving}>
          {saving ? 'Saving…' : 'Save'}
        </button>
      </div>
    </>
  );
}

function UseCard({
  id,
  label,
  hint,
  models,
  value,
  onChange,
}: {
  id: string;
  label: string;
  hint: string;
  models: ModelInfo[];
  value: UseDefault;
  onChange: (next: UseDefault) => void;
}) {
  // The fallback row is hidden until asked for (or one is set).
  const [addingFallback, setAddingFallback] = useState(false);
  const showFallback = addingFallback || value.fallback !== null;

  return (
    <div className="card ai-use">
      <h3 style={{ marginTop: 0 }}>{label}</h3>
      <p className="hint">{hint}</p>
      <ModelChoice
        id={id}
        label="Model"
        models={models}
        value={value.model}
        effort={value.effort}
        onChange={(model, effort) => onChange({ ...value, model, effort })}
      />
      {showFallback ? (
        <div className="ai-fallback">
          <ModelChoice
            id={`${id}-fallback`}
            label="Fallback model"
            models={models.filter((m) => !sameModel(m, value.model))}
            value={value.fallback?.model ?? null}
            effort={value.fallback?.effort ?? null}
            onChange={(model, effort) =>
              onChange({ ...value, fallback: model ? { model, effort } : null })
            }
          />
          <button
            className="ghost-btn"
            onClick={() => {
              setAddingFallback(false);
              onChange({ ...value, fallback: null });
            }}
          >
            Remove fallback
          </button>
        </div>
      ) : (
        <button className="ghost-btn" onClick={() => setAddingFallback(true)}>
          + Add fallback model
        </button>
      )}
    </div>
  );
}

/** Which model shortens long chats. No effort or fallback: the engine sets
    its own, and goes back to the automatic order when the model fails. */
function SummaryModelCard({
  models,
  value,
  onChange,
}: {
  models: ModelInfo[];
  value: ModelRef | null;
  onChange: (next: ModelRef | null) => void;
}) {
  const chosen = models.find((m) => sameModel(m, value)) ?? null;
  const hint = chosen ? priceHint(chosen) : null;
  return (
    <div className="card ai-use">
      <h3 style={{ marginTop: 0 }}>Summarizing long chats</h3>
      <p className="hint">
        When a chat grows long, its older part is replaced by a summary. A small, cheap model does
        this well.
      </p>
      <div className="field">
        <label htmlFor="summary-model">Model</label>
        <select
          id="summary-model"
          value={value ? modelKey(value) : ''}
          onChange={(e) => onChange(parseModelKey(e.target.value))}
        >
          <option value="">Automatic</option>
          {value && !chosen && (
            <option value={modelKey(value)}>{value.model} (not available)</option>
          )}
          {groupByProvider(models).map((g) => (
            <optgroup key={g.provider} label={g.provider}>
              {g.models.map((m) => (
                <option key={modelKey(m)} value={modelKey(m)}>
                  {modelLabel(m)}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
        <p className="hint">
          {hint ??
            'Automatic uses a small model on this computer when Kitty has one loaded, and otherwise the chat’s own model.'}
        </p>
      </div>
    </div>
  );
}

/** A model picker (grouped by provider, ranked) and its reasoning effort. */
function ModelChoice({
  id,
  label,
  models,
  value,
  effort,
  onChange,
}: {
  id: string;
  label: string;
  models: ModelInfo[];
  value: ModelRef | null;
  effort: string | null;
  onChange: (model: ModelRef | null, effort: string | null) => void;
}) {
  const chosen = models.find((m) => sameModel(m, value)) ?? null;
  const hint = chosen ? priceHint(chosen) : null;
  return (
    <div className="ai-use-fields">
      <div className="field">
        <label htmlFor={`${id}-model`}>{label}</label>
        <select
          id={`${id}-model`}
          value={value ? modelKey(value) : ''}
          onChange={(e) => onChange(parseModelKey(e.target.value), effort)}
        >
          <option value="">{models.length ? 'Choose a model…' : 'No model can do this'}</option>
          {value && !chosen && (
            <option value={modelKey(value)}>{value.model} (not available)</option>
          )}
          {groupByProvider(models).map((g) => (
            <optgroup key={g.provider} label={g.provider}>
              {g.models.map((m) => (
                <option key={modelKey(m)} value={modelKey(m)}>
                  {modelLabel(m)}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
        {hint && <p className="hint">{hint}</p>}
      </div>
      {value && chosen ? (
        <EffortField id={id} model={value} effort={effort} onChange={(e) => onChange(value, e)} />
      ) : (
        <div className="field" />
      )}
    </div>
  );
}

function EffortField({
  id,
  model,
  effort: value,
  onChange,
}: {
  id: string;
  model: ModelRef;
  effort: string | null;
  onChange: (effort: string | null) => void;
}) {
  const [effort, setEffort] = useState<CardEffort | null>(null);
  const [checking, setChecking] = useState(false);
  const key = modelKey(model);

  useEffect(() => {
    let live = true;
    setEffort(null);
    const m = parseModelKey(key);
    if (!m) return;
    void ipc
      .cardEffortOptions(m)
      .then((e) => live && setEffort(e))
      .catch(() => live && setEffort(null));
    return () => {
      live = false;
    };
  }, [key]);

  const recheck = async () => {
    setChecking(true);
    try {
      setEffort(await ipc.redetectEffort(model));
    } catch {
      // Keep what was shown.
    } finally {
      setChecking(false);
    }
  };

  const max = effort?.options.filter((o) => o.stars > 0).length ?? 0;
  const offered = effort?.options ?? [];
  // A saved level this model does not offer still shows, marked as such.
  const missing = value && !offered.some((o) => o.value === value);
  const defaultName = offered.find((o) => o.value === effort?.default_value)?.name ?? null;

  return (
    <div className="field">
      <label htmlFor={`${id}-effort`}>Reasoning effort</label>
      {effort === null ? (
        <p className="hint">Looking up this model&apos;s levels…</p>
      ) : offered.length === 0 ? (
        <p className="hint">
          {effort.detected
            ? 'This model has no reasoning setting.'
            : 'This model’s reasoning levels could not be found; it uses its own default.'}
        </p>
      ) : (
        <select
          id={`${id}-effort`}
          value={value ?? ''}
          onChange={(e) => onChange(e.target.value || null)}
        >
          <option value="">The model&apos;s default{defaultName ? ` (${defaultName})` : ''}</option>
          {offered.map((o) => (
            <option key={o.value} value={o.value}>
              {levelLabel(o, max)}
            </option>
          ))}
          {missing && <option value={value!}>{value} (not offered; closest is used)</option>}
        </select>
      )}
      <p className="hint">
        {effort?.source_label ? `Levels from ${effort.source_label}. ` : ''}
        <button className="ghost-btn" onClick={() => void recheck()} disabled={checking}>
          {checking ? 'Looking up…' : 'Look up again'}
        </button>
      </p>
    </div>
  );
}
