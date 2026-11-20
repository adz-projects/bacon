import { describe, expect, it } from 'vitest';
import type { ModelInfo } from './types';
import {
  groupByProvider,
  modelKey,
  modelLabel,
  parseModelKey,
  priceHint,
  sameModel,
} from './models';

function info(provider_id: string, model: string, price: number | null): ModelInfo {
  const tier =
    price === null ? null : price === 0 ? 'free' : price <= 3 ? '$' : price <= 8 ? '$$' : '$$$';
  return {
    provider_id,
    provider_name: provider_id.toUpperCase(),
    provider_type: 'openrouter',
    model,
    name: model,
    enabled: true,
    vision: false,
    in_catalog: price !== null,
    created: null,
    price_out_per_m: price,
    price_tier: tier,
    intelligence: null,
  };
}

describe('model keys', () => {
  it('round-trip a provider and a model with slashes and colons', () => {
    const m = { provider_id: 'prof_1', model: 'x/y:free' };
    expect(parseModelKey(modelKey(m))).toEqual(m);
    expect(parseModelKey('')).toBeNull();
    expect(sameModel(m, { ...m })).toBe(true);
    expect(sameModel(m, null)).toBe(false);
  });
});

describe('labels', () => {
  it('show the price band beside the name, and the exact price as a hint', () => {
    expect(modelLabel(info('a', 'big', 15))).toBe('big · $$$');
    expect(modelLabel(info('a', 'local', null))).toBe('local');
    expect(priceHint(info('a', 'big', 15))).toBe('$15.00 per million output tokens');
    expect(priceHint(info('a', 'gift', 0))).toBe('Free');
  });
});

describe('groupByProvider', () => {
  it('keeps the ranked order inside each provider', () => {
    const groups = groupByProvider([info('b', 'b1', 1), info('a', 'a1', 1), info('b', 'b2', 1)]);
    expect(groups.map((g) => [g.provider, g.models.map((m) => m.model)])).toEqual([
      ['B', ['b1', 'b2']],
      ['A', ['a1']],
    ]);
  });
});
