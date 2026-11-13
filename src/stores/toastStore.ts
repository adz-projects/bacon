import { create } from 'zustand';

interface ToastAction {
  label: string;
  run: () => void;
}

interface ToastState {
  message: string | null;
  kind: 'info' | 'warn';
  action: ToastAction | null;
  show: (message: string, kind?: 'info' | 'warn', action?: ToastAction) => void;
  clear: () => void;
}

let timer: ReturnType<typeof setTimeout> | null = null;

export const useToastStore = create<ToastState>((set) => ({
  message: null,
  kind: 'info',
  action: null,
  show: (message, kind = 'info', action) => {
    if (timer) clearTimeout(timer);
    set({ message, kind, action: action ?? null });
    timer = setTimeout(() => set({ message: null, action: null }), 8000);
  },
  clear: () => {
    if (timer) clearTimeout(timer);
    set({ message: null, action: null });
  },
}));
