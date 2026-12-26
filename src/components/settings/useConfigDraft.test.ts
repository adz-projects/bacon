import { describe, expect, it } from 'vitest';
import { configDiff } from './useConfigDraft';
import type { Config } from '@/lib/types';

const base: Config = {
  schema: 2,
  providers: [],
  active_provider_id: null,
  needs_default_provider: true,
  provider_timeout_secs: 45,
  vault_autolock_minutes: 15,
  theme: 'dark',
  theme_style: 'classic',
  zoom: 1,
  spellcheck_enabled: true,
  spellcheck_locale: 'en-US',
  ask_shortcut: 'Ctrl+K',
  citation_style: 'apa',
  ai_defaults: {
    comments: { model: null, effort: 'low', fallback: null },
    partner: { model: null, effort: null, fallback: null },
    ask: { model: null, effort: null, fallback: null },
    organize: { model: null, effort: null, fallback: null },
  },
  summary_model: null,
  hotkeys: {},
  ribbon_position: 'bottom',
  decision_model: { enabled: false, dialect: 'systemone', url: '', model: null },
  bigtiny_command: null,
  bigtiny_args: null,
  setup_completed: false,
  kitty_tools_enabled: true,
  web_tools_enabled: true,
  library_tools_enabled: true,
  partner_mcp_servers: [],
  grant_mentioned_paths: true,
  author_context_tag: 'author-context',
  style_sheet_note_id: null,
  style_sheet_built_at: null,
  smart_quotes: true,
  smart_ellipses: true,
  smart_dashes: true,
  filing: { confidence_threshold: 0.7, max_new_tags: 3 },
};

describe('configDiff', () => {
  it('sends only changed top-level fields', () => {
    const draft = { ...base, theme: 'light' };
    expect(configDiff(base, draft)).toEqual({ theme: 'light' });
  });

  it('sends nothing when unchanged', () => {
    expect(configDiff(base, { ...base })).toEqual({});
  });

  it('detects nested changes', () => {
    const draft = { ...base, filing: { ...base.filing, max_new_tags: 5 } };
    expect(configDiff(base, draft)).toEqual({
      filing: { confidence_threshold: 0.7, max_new_tags: 5 },
    });
  });

  it('treats null as a change worth sending', () => {
    const withProvider = { ...base, active_provider_id: 'p1' };
    expect(configDiff(withProvider, base)).toEqual({ active_provider_id: null });
  });
});
