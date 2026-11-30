import { prefs } from './store';

export type ThemePreference = 'system' | 'light' | 'dark';
// matchMedia is missing in some test environments.
const media = typeof window.matchMedia === 'function' ? window.matchMedia('(prefers-color-scheme: dark)') : null;

export function themePreference(): ThemePreference {
  const saved = prefs.get('theme');
  return saved === 'light' || saved === 'dark' ? saved : 'system';
}
/** Resolve the preference to `data-theme` on <html>; CSS only ever looks at that attribute. */
export function applyTheme(preference = themePreference()) {
  const dark = preference === 'dark' || (preference === 'system' && !!media?.matches);
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', dark ? '#050505' : '#f4f4f5');
}
export function setTheme(preference: ThemePreference) {
  if (preference === 'system') prefs.remove('theme');
  else prefs.set('theme', preference);
  applyTheme(preference);
}
media?.addEventListener('change', () => themePreference() === 'system' && applyTheme());
export const isDark = () => document.documentElement.dataset.theme === 'dark';
