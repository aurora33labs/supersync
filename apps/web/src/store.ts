import { useSyncExternalStore } from 'react';

/** localStorage wrapper that never throws (private mode, blocked storage). */
export const prefs = {
  get(key: string): string | null {
    try {
      return localStorage.getItem(`supersync.${key}`);
    } catch {
      return null;
    }
  },
  set(key: string, value: string) {
    try {
      localStorage.setItem(`supersync.${key}`, value);
    } catch {
      // Preference is just not remembered.
    }
  },
  remove(key: string) {
    try {
      localStorage.removeItem(`supersync.${key}`);
    } catch {
      // Nothing to forget.
    }
  },
};

/** Files dropped on the catalog, handed to the composer on the next screen. */
let dropped: File[] = [];
export const handoff = {
  put(files: File[]) {
    dropped = files;
  },
  take(): File[] {
    const f = dropped;
    dropped = [];
    return f;
  },
};

/** Tiny observable value for app-wide state shared outside the React tree. */
export function observable<T>(initial: T) {
  let value = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => value,
    set(next: T) {
      value = next;
      listeners.forEach((l) => l());
    },
    use(): T {
      return useSyncExternalStore(
        (l) => {
          listeners.add(l);
          return () => listeners.delete(l);
        },
        () => value,
      );
    },
  };
}

export interface Toast {
  id: number;
  text: string;
  tone: 'ok' | 'error';
  action?: { label: string; run: () => void };
}
const toasts = observable<Toast[]>([]);
let next = 1;
/** Time left for each visible toast; hovering or focusing the stack stops the clocks. */
const timers = new Map<number, { left: number; since: number; handle: ReturnType<typeof setTimeout> | null }>();
let held = false;
export function dismissToast(id: number) {
  const timer = timers.get(id);
  if (timer?.handle) clearTimeout(timer.handle);
  timers.delete(id);
  toasts.set(toasts.get().filter((t) => t.id !== id));
}
function arm(id: number) {
  const timer = timers.get(id);
  if (!timer || held) return;
  timer.since = Date.now();
  timer.handle = setTimeout(() => dismissToast(id), timer.left);
}
/** Pause (true) or resume (false) every toast's countdown, so there is time to read or undo. */
export function holdToasts(hold: boolean) {
  if (hold === held) return;
  held = hold;
  for (const [id, timer] of timers) {
    if (hold) {
      if (timer.handle) clearTimeout(timer.handle);
      timer.handle = null;
      timer.left = Math.max(1500, timer.left - (Date.now() - timer.since));
    } else arm(id);
  }
}
export function toast(text: string, tone: Toast['tone'] = 'ok', action?: Toast['action']) {
  const t = { id: next++, text, tone, action };
  // Keep the stack short; the newest message matters most.
  const kept = toasts.get().slice(-2);
  toasts.get().filter((x) => !kept.includes(x)).forEach((x) => dismissToast(x.id));
  toasts.set([...kept, t]);
  timers.set(t.id, { left: action ? 10000 : tone === 'error' ? 7000 : 4000, since: Date.now(), handle: null });
  arm(t.id);
}
export const useToasts = toasts.use;

function readPins(): string[] {
  try {
    const value = JSON.parse(prefs.get('pinned') ?? '[]');
    return Array.isArray(value) ? value.filter((v) => typeof v === 'string') : [];
  } catch {
    return [];
  }
}
/** Projects pinned to the top of the sidebar, remembered per browser. */
export const pinned = observable<string[]>(readPins());
export function togglePin(project: string) {
  const next = pinned.get().includes(project) ? pinned.get().filter((p) => p !== project) : [...pinned.get(), project];
  prefs.set('pinned', JSON.stringify(next));
  pinned.set(next);
}
