export interface ConfirmOptions {
  title: string;
  message: string;
  details?: string[];
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

export interface ConfirmRequest extends ConfirmOptions {
  resolve: (confirmed: boolean) => void;
}

type ConfirmListener = (request: ConfirmRequest | null) => void;

let current: ConfirmRequest | null = null;
const listeners = new Set<ConfirmListener>();

function emit(): void {
  for (const listener of listeners) {
    listener(current);
  }
}

export function subscribeConfirm(listener: ConfirmListener): () => void {
  listeners.add(listener);
  listener(current);
  return () => {
    listeners.delete(listener);
  };
}

/** Opens the shared confirmation dialog and resolves with the user's choice. */
export function confirmDialog(options: ConfirmOptions): Promise<boolean> {
  if (current) {
    current.resolve(false);
  }
  return new Promise((resolve) => {
    current = { ...options, resolve };
    emit();
  });
}

export function resolveConfirm(confirmed: boolean): void {
  const request = current;
  current = null;
  emit();
  request?.resolve(confirmed);
}
