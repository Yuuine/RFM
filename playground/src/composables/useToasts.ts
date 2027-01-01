import { ref } from 'vue';

export type ToastLevel = 'info' | 'success' | 'warning' | 'error';

export interface ToastItem {
  id: number;
  text: string;
  level: ToastLevel;
  closable: boolean;
}

/** 对齐原生 overlays.rs：信息/成功 3.5s，警告/错误 6s；仅错误可手动关闭。 */
export const TOAST_DURATIONS: Record<ToastLevel, number> = {
  info: 3500,
  success: 3500,
  warning: 6000,
  error: 6000,
};

export function createToasts(max = 4) {
  const items = ref<ToastItem[]>([]);
  const timers = new Map<number, ReturnType<typeof setTimeout>>();
  let nextId = 0;

  function clearTimer(id: number): void {
    const timer = timers.get(id);
    if (timer !== undefined) {
      clearTimeout(timer);
      timers.delete(id);
    }
  }

  function dismiss(id: number): void {
    clearTimer(id);
    const index = items.value.findIndex((item) => item.id === id);
    if (index >= 0) items.value.splice(index, 1);
  }

  function push(text: string, level: ToastLevel = 'info'): number {
    const id = ++nextId;
    const item: ToastItem = { id, text, level, closable: level === 'error' };
    items.value.push(item);
    while (items.value.length > max) {
      const dropped = items.value.shift();
      if (dropped) clearTimer(dropped.id);
    }
    timers.set(
      id,
      setTimeout(() => {
        dismiss(id);
      }, TOAST_DURATIONS[level]),
    );
    return id;
  }

  function clear(): void {
    for (const id of [...timers.keys()]) clearTimer(id);
    items.value.splice(0, items.value.length);
  }

  return { items, push, dismiss, clear };
}

export type Toasts = ReturnType<typeof createToasts>;
