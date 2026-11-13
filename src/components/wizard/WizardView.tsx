import { useState } from 'react';
import { ipc } from '@/lib/ipc';
import { useRouteStore } from '@/stores/routeStore';
import ProviderForm from '@/components/settings/ProviderForm';

export default function WizardView() {
  const goto = useRouteStore((s) => s.goto);
  const [error, setError] = useState<string | null>(null);

  const finish = async () => {
    await ipc.patchConfig({ setup_completed: true });
    goto('notes');
  };

  return (
    <div className="wizard">
      <div className="wizard-card card">
        <h1>Welcome to Bacon</h1>
        <p className="subtitle">
          Bacon is a notebook that can think. Connect a model provider to switch on tagging, filing,
          search answers and comments — or skip and just take notes. Your notes never depend on the
          engine being up.
        </p>
        <ProviderForm onSaved={() => void finish()} onCancel={() => void finish()} />
        {error && <p className="form-error">{error}</p>}
        <div className="form-actions">
          <button
            className="ghost-btn"
            onClick={() => {
              setError(null);
              void finish().catch((e) => setError(String(e)));
            }}
          >
            Skip for now
          </button>
        </div>
      </div>
    </div>
  );
}
