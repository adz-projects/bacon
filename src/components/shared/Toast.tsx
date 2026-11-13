import { useToastStore } from '@/stores/toastStore';

export default function Toast() {
  const message = useToastStore((s) => s.message);
  const action = useToastStore((s) => s.action);
  const clear = useToastStore((s) => s.clear);
  if (!message) return null;
  return (
    <div className="toast" role="status">
      {message}{' '}
      {action && (
        <button
          style={{ textDecoration: 'underline', padding: '0 0.3rem' }}
          onClick={() => {
            action.run();
            clear();
          }}
        >
          {action.label}
        </button>
      )}
      <button onClick={clear} aria-label="Dismiss">
        ✕
      </button>
    </div>
  );
}
