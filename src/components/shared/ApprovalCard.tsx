import { useState } from 'react';
import { useApprovalStore } from '@/stores/approvalStore';

export default function ApprovalCard() {
  const pending = useApprovalStore((s) => s.pending);
  const busyId = useApprovalStore((s) => s.busyId);
  const error = useApprovalStore((s) => s.error);
  const answer = useApprovalStore((s) => s.answer);
  const dismiss = useApprovalStore((s) => s.dismiss);

  const [askingReasonFor, setAskingReasonFor] = useState<string | null>(null);
  const [reason, setReason] = useState('');
  const [showPathsFor, setShowPathsFor] = useState<string | null>(null);

  const current = pending[0];
  if (!current) return null;

  const busy = busyId === current.action_id;
  const hasAlways = !current.escalated && current.always_allow.length > 0;
  const alwaysLabel =
    current.always_allow.length === 1
      ? `Always allow ${current.always_allow[0].label}`
      : `Always allow ${current.always_allow.length} folders`;
  const showingReason = askingReasonFor === current.action_id;
  const showingPaths = showPathsFor === current.action_id;

  const send = (decision: 'allow' | 'always_allow' | 'reject', msg?: string) => {
    setAskingReasonFor(null);
    setReason('');
    setShowPathsFor(null);
    void answer(current.action_id, decision, msg);
  };

  return (
    <div className="approval-dock" role="region" aria-label="Permission request">
      <div
        className={`approval-card${current.escalated ? ' approval-card-escalated' : ''}`}
        role="alertdialog"
        aria-labelledby="approval-card-title"
        aria-describedby="approval-card-summary"
      >
        <div className="approval-header">
          <div className="approval-title-group">
            <span id="approval-card-title" className="approval-title">
              {current.title}
            </span>
            <span className="approval-origin">{current.origin}</span>
          </div>
          {pending.length > 1 && <span className="badge">1 of {pending.length} waiting</span>}
        </div>

        <p id="approval-card-summary" className="approval-summary">
          {current.summary}
        </p>

        <p className={`approval-detail${current.escalated ? ' approval-detail-warn' : ''}`}>
          {current.detail}
        </p>

        {hasAlways && (
          <div className="approval-rule-box">
            {current.always_allow.map((rule) => (
              <div key={rule.root_path} className="approval-rule-line">
                <strong>Always allow covers:</strong> {rule.explanation}
              </div>
            ))}
            <span className="approval-rule-hint">
              You can remove saved permissions anytime in Settings → Advanced.
            </span>
          </div>
        )}

        {current.paths.length > 0 && (
          <div className="approval-paths-wrap">
            <button
              type="button"
              className="approval-link-btn"
              onClick={() => setShowPathsFor(showingPaths ? null : current.action_id)}
            >
              {showingPaths
                ? 'Hide full path'
                : current.paths.length > 1
                  ? `Show full paths (${current.paths.length})`
                  : 'Show full path'}
            </button>
            {showingPaths && (
              <ul className="approval-paths">
                {current.paths.map((p) => (
                  <li key={p}>{p}</li>
                ))}
              </ul>
            )}
          </div>
        )}

        {showingReason && (
          <form
            className="approval-reason-form"
            onSubmit={(e) => {
              e.preventDefault();
              send('reject', reason);
            }}
          >
            <input
              type="text"
              value={reason}
              onChange={(e) => setReason(e.target.value)}
              placeholder="Optional note for the assistant (e.g. use the note instead)"
              aria-label="Reason for declining"
              autoFocus
            />
            <button type="submit" className="ghost-btn" disabled={busy}>
              Send refusal
            </button>
            <button
              type="button"
              className="approval-link-btn"
              onClick={() => {
                setAskingReasonFor(null);
                setReason('');
              }}
            >
              Cancel
            </button>
          </form>
        )}

        {error && (
          <p className="form-error">
            {error}{' '}
            <button
              type="button"
              className="approval-link-btn"
              onClick={() => dismiss(current.action_id)}
            >
              Dismiss
            </button>
          </p>
        )}

        <div className="approval-actions">
          {hasAlways && (
            <button
              type="button"
              className="primary-btn"
              disabled={busy}
              onClick={() => send('always_allow')}
            >
              {alwaysLabel}
            </button>
          )}
          <button
            type="button"
            className={hasAlways ? 'ghost-btn' : 'primary-btn'}
            disabled={busy}
            onClick={() => send('allow')}
          >
            {current.allow_label}
          </button>
          <button
            type="button"
            className="ghost-btn"
            disabled={busy}
            onClick={() => send('reject')}
          >
            Don’t allow
          </button>
          {!showingReason && (
            <button
              type="button"
              className="approval-link-btn"
              disabled={busy}
              onClick={() => setAskingReasonFor(current.action_id)}
            >
              Tell it why…
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
