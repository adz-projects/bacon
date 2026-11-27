interface SendButtonProps {
  /** A reply is on its way: the button stops it instead of sending. */
  busy: boolean;
  onStop: () => void;
  disabled?: boolean;
  label?: string;
  className?: string;
  /** Send is the form's submit button; Stop never submits. */
  type?: 'submit' | 'button';
  onClick?: () => void;
  title?: string;
}

function StopIcon() {
  return (
    <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
      <rect x="1" y="1" width="8" height="8" rx="1.5" fill="currentColor" />
    </svg>
  );
}

/** Send, which becomes Stop while the model answers. What the model wrote
    before the stop stays in the conversation. */
export default function SendButton({
  busy,
  onStop,
  disabled = false,
  label = 'Send',
  className = 'primary-btn',
  type = 'submit',
  onClick,
  title,
}: SendButtonProps) {
  if (busy) {
    return (
      <button
        type="button"
        className={`${className} stop-btn`}
        onClick={onStop}
        aria-label="Stop the reply"
        title="Stop the reply (what came so far is kept)"
      >
        <StopIcon /> Stop
      </button>
    );
  }
  return (
    <button type={type} className={className} disabled={disabled} onClick={onClick} title={title}>
      {label}
    </button>
  );
}
