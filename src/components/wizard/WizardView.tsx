import { useState } from 'react';
import { ipc } from '@/lib/ipc';
import { useRouteStore } from '@/stores/routeStore';
import { useNotesStore } from '@/stores/notesStore';
import ProviderForm from '@/components/settings/ProviderForm';

export default function WizardView() {
  const goto = useRouteStore((s) => s.goto);
  const refreshLists = useNotesStore((s) => s.refreshLists);
  const [step, setStep] = useState<1 | 2>(1);
  const [topicsInput, setTopicsInput] = useState('');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const finish = async (seedNames: string[] = []) => {
    setSaving(true);
    setError(null);
    try {
      if (seedNames.length > 0) {
        await ipc.seedSubjects(seedNames);
        await refreshLists();
      }
      await ipc.patchConfig({ setup_completed: true });
      goto('notes');
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  };

  if (step === 2) {
    const parsed = topicsInput
      .split(/[\n,]+/)
      .map((s) => s.trim())
      .filter((s) => s.length > 0);
    return (
      <div className="wizard">
        <div className="wizard-card card">
          <h1>What are you working on?</h1>
          <p className="subtitle">
            Optionally list a few subjects or projects you write about (comma- or line-separated).
            Bacon will use them as starting anchors when sorting your notes — or skip and let Bacon
            discover subjects naturally as you write.
          </p>
          <textarea
            rows={4}
            value={topicsInput}
            onChange={(e) => setTopicsInput(e.target.value)}
            placeholder="e.g. Climate Policy, Distributed Systems, Kitchen Renovation"
            aria-label="Starting subjects"
            style={{ width: '100%', marginBottom: '0.75rem' }}
          />
          {error && <p className="form-error">{error}</p>}
          <div className="form-actions">
            <button className="ghost-btn" disabled={saving} onClick={() => void finish([])}>
              Skip for now
            </button>
            <button
              className="primary-btn"
              disabled={saving || parsed.length === 0}
              onClick={() => void finish(parsed)}
            >
              {saving ? 'Starting…' : `Start with ${parsed.length || 0} subjects`}
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="wizard">
      <div className="wizard-card card">
        <h1>Welcome to Bacon</h1>
        <p className="subtitle">
          Bacon is a notebook that can think. Connect a model provider to switch on automatic Genre
          &amp; Subject sorting, search answers, and comments — or skip and just take notes. Your
          notes never depend on the engine being up.
        </p>
        <ProviderForm onSaved={() => setStep(2)} onCancel={() => setStep(2)} />
        {error && <p className="form-error">{error}</p>}
        <div className="form-actions">
          <button className="ghost-btn" onClick={() => setStep(2)}>
            Skip for now
          </button>
        </div>
      </div>
    </div>
  );
}
