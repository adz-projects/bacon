import { useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { AiDefaults, CardEffort, ProviderProfile, UseDefault } from '@/lib/types';
import { useConfigDraft } from './useConfigDraft';

const USES: { key: keyof AiDefaults; label: string; hint: string }[] = [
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
];

/** "Medium (3 of 5)" — the level and where it sits on the model's ladder. */
function levelLabel(option: CardEffort['options'][number], max: number): string {
  if (option.stars === 0 || max <= 1) return option.name;
  return `${option.name} (${option.stars} of ${max})`;
}

/** Settings → AI models: the model and reasoning effort each interactive use
    starts from. Effort levels are the ones each model actually offers,
    detected the way Kitty does (provider API, OpenRouter's catalog, chat
    templates). Auto-filing and other background work keep to the ranked
    providers. */
export default function AiModelsPanel() {
  const { draft, set, save, saving, error } = useConfigDraft();
  if (!draft) return null;
  const providers = draft.providers;

  const update = (key: keyof AiDefaults, next: UseDefault) =>
    set('ai_defaults', { ...draft.ai_defaults, [key]: next });

  return (
    <>
      <h2>AI models</h2>
      <p className="hint" style={{ maxWidth: '640px' }}>
        Which model each conversation starts with, and how hard it reasons. If that model
        doesn&apos;t answer, the next provider in your ranking takes over at the closest effort it
        offers. Auto-filing, tagging and titles always use the ranking.
      </p>
      {providers.length === 0 ? (
        <p className="hint">Add a provider first (Settings → Providers).</p>
      ) : (
        USES.map((use) => (
          <UseRow
            key={use.key}
            id={use.key}
            label={use.label}
            hint={use.hint}
            providers={providers}
            value={draft.ai_defaults[use.key]}
            onChange={(next) => update(use.key, next)}
          />
        ))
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

function UseRow({
  id,
  label,
  hint,
  providers,
  value,
  onChange,
}: {
  id: string;
  label: string;
  hint: string;
  providers: ProviderProfile[];
  value: UseDefault;
  onChange: (next: UseDefault) => void;
}) {
  // The card this use runs on: the chosen one, else the first-ranked.
  const cardId =
    value.provider_id && providers.some((p) => p.id === value.provider_id)
      ? value.provider_id
      : providers[0].id;
  const [effort, setEffort] = useState<CardEffort | null>(null);
  const [checking, setChecking] = useState(false);

  useEffect(() => {
    let live = true;
    setEffort(null);
    void ipc
      .cardEffortOptions(cardId)
      .then((e) => live && setEffort(e))
      .catch(() => live && setEffort(null));
    return () => {
      live = false;
    };
  }, [cardId]);

  const recheck = async () => {
    setChecking(true);
    try {
      setEffort(await ipc.redetectEffort(cardId));
    } catch {
      // Keep what was shown.
    } finally {
      setChecking(false);
    }
  };

  const max = effort?.options.filter((o) => o.stars > 0).length ?? 0;
  const offered = effort?.options ?? [];
  // A saved level this model does not offer still shows, marked as such.
  const missing = value.effort && !offered.some((o) => o.value === value.effort);
  const defaultName = offered.find((o) => o.value === effort?.default_value)?.name ?? null;

  return (
    <div className="card ai-use">
      <h3 style={{ marginTop: 0 }}>{label}</h3>
      <p className="hint">{hint}</p>
      <div className="ai-use-fields">
        <div className="field">
          <label htmlFor={`${id}-model`}>Model</label>
          <select
            id={`${id}-model`}
            value={value.provider_id ?? ''}
            onChange={(e) =>
              onChange({ provider_id: e.target.value || null, effort: value.effort })
            }
          >
            <option value="">First in your ranking ({providers[0].name})</option>
            {providers.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </div>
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
              value={value.effort ?? ''}
              onChange={(e) =>
                onChange({ provider_id: value.provider_id, effort: e.target.value || null })
              }
            >
              <option value="">
                The model&apos;s default{defaultName ? ` (${defaultName})` : ''}
              </option>
              {offered.map((o) => (
                <option key={o.value} value={o.value}>
                  {levelLabel(o, max)}
                </option>
              ))}
              {missing && (
                <option value={value.effort!}>{value.effort} (not offered; closest is used)</option>
              )}
            </select>
          )}
          <p className="hint">
            {effort?.source_label ? `Levels from ${effort.source_label}. ` : ''}
            <button className="ghost-btn" onClick={() => void recheck()} disabled={checking}>
              {checking ? 'Looking up…' : 'Look up again'}
            </button>
          </p>
        </div>
      </div>
    </div>
  );
}
