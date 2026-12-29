export interface DialogRequest {
  title: string;
  message: string;
  confirmText?: string;
  resolve: (confirmed: boolean) => void;
}

/** Only one dialog shows at a time; the next one waits in the queue. */
export const dialogs = $state({ queue: [] as DialogRequest[] });

export function confirmDialog(title: string, message: string, confirmText: string): Promise<boolean> {
  return new Promise((resolve) => dialogs.queue.push({ title, message, confirmText, resolve }));
}

export function showError(title: string, message: string): Promise<boolean> {
  return new Promise((resolve) => dialogs.queue.push({ title, message, resolve }));
}

export function closeDialog(confirmed: boolean) {
  const current = dialogs.queue.shift();
  current?.resolve(confirmed);
}
