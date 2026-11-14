import { useCallback, useEffect, useRef, useState } from 'react';
import { ipc, onConfigChanged } from '@/lib/ipc';
import type { Config } from '@/lib/types';

export function configDiff(base: Config, draft: Config): Record<string, unknown> {
  const patch: Record<string, unknown> = {};
  const baseRecord = base as unknown as Record<string, unknown>;
  const draftRecord = draft as unknown as Record<string, unknown>;
  for (const key of Object.keys(draftRecord)) {
    if (JSON.stringify(baseRecord[key]) !== JSON.stringify(draftRecord[key])) {
      patch[key] = draftRecord[key];
    }
  }
  return patch;
}

/** Load config, keep a draft, save only the changed top-level fields. A
    concurrent write (config://changed) rebases unsaved edits on top of the
    new base instead of being clobbered or clobbering it. */
export function useConfigDraft() {
  const [config, setConfig] = useState<Config | null>(null);
  const [draft, setDraft] = useState<Config | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const baseRef = useRef<Config | null>(null);
  const dirtyKeys = useRef<Set<string>>(new Set());

  const load = useCallback(async () => {
    const cfg = await ipc.getConfig();
    baseRef.current = cfg;
    setConfig(cfg);
    setDraft((prev) => {
      if (!prev) return cfg;
      const rebased = { ...cfg } as unknown as Record<string, unknown>;
      const prevRecord = prev as unknown as Record<string, unknown>;
      for (const key of dirtyKeys.current) rebased[key] = prevRecord[key];
      return rebased as unknown as Config;
    });
  }, []);

  useEffect(() => {
    void load();
    const unlisten = onConfigChanged(() => void load());
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [load]);

  const set = useCallback(<K extends keyof Config>(key: K, value: Config[K]) => {
    dirtyKeys.current.add(key);
    setDraft((prev) => (prev ? { ...prev, [key]: value } : prev));
  }, []);

  const save = useCallback(async () => {
    if (!draft || !baseRef.current) return;
    setSaving(true);
    setError(null);
    try {
      const sent = draft as unknown as Record<string, unknown>;
      const patch = configDiff(baseRef.current, draft);
      const next = await ipc.patchConfig(patch);
      baseRef.current = next;
      setConfig(next);
      // A field edited while the save was in flight stays dirty and keeps its
      // newer value; everything that was saved as-is is now clean.
      setDraft((prev) => {
        if (!prev) return next;
        const prevRecord = prev as unknown as Record<string, unknown>;
        const rebased = { ...next } as unknown as Record<string, unknown>;
        for (const key of [...dirtyKeys.current]) {
          if (JSON.stringify(prevRecord[key]) === JSON.stringify(sent[key])) {
            dirtyKeys.current.delete(key);
          } else {
            rebased[key] = prevRecord[key];
          }
        }
        return rebased as unknown as Config;
      });
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }, [draft]);

  return { config, draft, set, save, saving, error, reload: load };
}
