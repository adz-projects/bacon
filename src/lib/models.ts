import type { ModelInfo, ModelRef } from './types';

/** A `<select>` value for one model at one provider. */
export function modelKey(m: ModelRef): string {
  return `${m.provider_id}\n${m.model}`;
}

/** The model a `modelKey` names; null for an empty value. */
export function parseModelKey(key: string): ModelRef | null {
  const at = key.indexOf('\n');
  if (at <= 0 || at === key.length - 1) return null;
  return { provider_id: key.slice(0, at), model: key.slice(at + 1) };
}

export function sameModel(a: ModelRef | null | undefined, b: ModelRef | null | undefined) {
  return !!a && !!b && a.provider_id === b.provider_id && a.model === b.model;
}

/** "Claude Sonnet 5 · $$$" — the name and its price band. */
export function modelLabel(m: ModelInfo): string {
  return m.price_tier ? `${m.name} · ${m.price_tier}` : m.name;
}

/** The exact price, for a hint: "$15.00 per million output tokens". */
export function priceHint(m: ModelInfo): string | null {
  if (m.price_out_per_m === null) return null;
  if (m.price_out_per_m === 0) return 'Free';
  return `$${m.price_out_per_m.toFixed(2)} per million output tokens`;
}

/** Models grouped by provider for `<optgroup>`s: groups in the order their
    first model appears (the lists arrive ranked), models keep their rank. */
export function groupByProvider(models: ModelInfo[]): { provider: string; models: ModelInfo[] }[] {
  const groups = new Map<string, { provider: string; models: ModelInfo[] }>();
  for (const m of models) {
    const group = groups.get(m.provider_id) ?? { provider: m.provider_name, models: [] };
    group.models.push(m);
    groups.set(m.provider_id, group);
  }
  return [...groups.values()];
}

/** A model served from a file path shows as its file name. */
export function displayModelName(model: string): string {
  const last = model.split(/[\\/]/).filter(Boolean).pop() ?? model;
  return last.replace(/\.(gguf|litertlm|bin|safetensors)$/i, '');
}
