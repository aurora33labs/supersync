import { useSyncExternalStore } from 'react';
import { observable } from './store';

// Minimal history router: the server falls back to index.html, so deep links reload fine.
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());
window.addEventListener('popstate', notify);

/** Screens with unsaved work register why leaving would lose it; in-app navigation then asks first. */
let guard: string | null = null;
export function setNavigationGuard(reason: string | null) {
  guard = reason;
}
/** A navigation waiting for the person to confirm leaving unsaved work. */
export const pendingNavigation = observable<{ to: string; reason: string } | null>(null);
export function confirmNavigation() {
  const pending = pendingNavigation.get();
  pendingNavigation.set(null);
  guard = null;
  if (pending) navigate(pending.to);
}
export const cancelNavigation = () => pendingNavigation.set(null);

export function navigate(to: string, replace = false) {
  if (to === location.pathname + location.search) return;
  if (guard && !replace) {
    pendingNavigation.set({ to, reason: guard });
    return;
  }
  guard = null;
  // Replacements tweak the current screen (filters, previews); only new screens start at the top.
  if (replace) history.replaceState(null, '', to);
  else {
    history.pushState(null, '', to);
    window.scrollTo(0, 0);
  }
  notify();
}

export function useLocation() {
  const href = useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => location.pathname + location.search,
  );
  const url = new URL(href, location.origin);
  return { path: url.pathname, query: url.searchParams };
}

export type Route =
  | { name: 'home' }
  | { name: 'invite' }
  | { name: 'reset' }
  | { name: 'setup' }
  | { name: 'verify' }
  | { name: 'oauth' }
  | { name: 'share'; token: string }
  | { name: 'settings' }
  | { name: 'admin' }
  | { name: 'members'; project: string }
  | { name: 'project-settings'; project: string }
  | { name: 'catalog'; project: string }
  | { name: 'activity'; project: string }
  | { name: 'cleanup'; project: string }
  | { name: 'new'; project: string }
  | { name: 'item'; project: string; item: string }
  | { name: 'edit'; project: string; item: string };

export function match(path: string): Route {
  const parts = path.split('/').filter(Boolean).map(decodeURIComponent);
  if (parts.length === 1 && ['invite', 'reset', 'setup', 'settings', 'admin', 'verify'].includes(parts[0])) {
    return { name: parts[0] as 'invite' | 'reset' | 'setup' | 'settings' | 'admin' | 'verify' };
  }
  if (parts[0] === 's' && parts[1]) return { name: 'share', token: parts[1] };
  if (parts[0] === 'oauth' && parts[1] === 'authorize') return { name: 'oauth' };
  if (parts[0] !== 'p' || !parts[1]) return { name: 'home' };
  const project = parts[1];
  if (parts.length === 2) return { name: 'catalog', project };
  if (parts[2] === 'activity') return { name: 'activity', project };
  if (parts[2] === 'cleanup') return { name: 'cleanup', project };
  if (parts[2] === 'members') return { name: 'members', project };
  if (parts[2] === 'settings') return { name: 'project-settings', project };
  if (parts[2] === 'new') return { name: 'new', project };
  if (parts[2] === 'i' && parts[3]) {
    return parts[4] === 'edit'
      ? { name: 'edit', project, item: parts[3] }
      : { name: 'item', project, item: parts[3] };
  }
  return { name: 'home' };
}

const enc = encodeURIComponent;
export const paths = {
  catalog: (p: string) => `/p/${enc(p)}`,
  activity: (p: string) => `/p/${enc(p)}/activity`,
  cleanup: (p: string) => `/p/${enc(p)}/cleanup`,
  members: (p: string) => `/p/${enc(p)}/members`,
  projectSettings: (p: string) => `/p/${enc(p)}/settings`,
  settings: '/settings',
  setup: '/setup',
  admin: '/admin',
  create: (p: string) => `/p/${enc(p)}/new`,
  item: (p: string, i: string, version?: number) => `/p/${enc(p)}/i/${enc(i)}${version ? `?v=${version}` : ''}`,
  edit: (p: string, i: string) => `/p/${enc(p)}/i/${enc(i)}/edit`,
  share: (token: string) => `/s/${enc(token)}`,
};

/** Shareable link; the secret goes in the fragment, which browsers never send to the server. */
export const secretLink = (page: 'invite' | 'reset', code: string) => `${location.origin}/${page}#${code}`;

export function Link(props: React.AnchorHTMLAttributes<HTMLAnchorElement> & { to: string; replace?: boolean }) {
  const { to, onClick, replace, ...rest } = props;
  return (
    <a
      {...rest}
      href={to}
      onClick={(e) => {
        onClick?.(e);
        if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        e.preventDefault();
        navigate(to, replace);
      }}
    />
  );
}
