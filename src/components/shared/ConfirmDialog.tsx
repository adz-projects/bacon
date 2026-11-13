import Dialog from './Dialog';

interface ConfirmDialogProps {
  title: string;
  message: string;
  confirmLabel: string;
  danger?: boolean;
  onConfirm: () => void;
  onClose: () => void;
}

export default function ConfirmDialog({
  title,
  message,
  confirmLabel,
  danger,
  onConfirm,
  onClose,
}: ConfirmDialogProps) {
  return (
    <Dialog title={title} onClose={onClose}>
      <p style={{ fontSize: '0.9rem', marginTop: 0 }}>{message}</p>
      <div className="form-actions">
        <button
          className={danger ? 'danger-btn' : 'primary-btn'}
          onClick={() => {
            onConfirm();
            onClose();
          }}
        >
          {confirmLabel}
        </button>
        <button className="ghost-btn" data-close onClick={onClose}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
