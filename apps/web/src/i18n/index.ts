import { useSyncExternalStore } from 'react';
import { ApiError } from '../api';
import { prefs } from '../store';
import { en } from './en';
import { es } from './es';

export type Locale = 'en' | 'es';
export type MessageKey = keyof typeof en;
/** Keys with `.one`/`.other` variants, used through `tn()`. */
export type PluralKey = MessageKey extends infer K ? (K extends `${infer B}.other` ? B : never) : never;
type Params = Record<string, string | number>;

export const LOCALES: Record<Locale, string> = { en: 'English', es: 'Español' };
const dictionaries: Record<Locale, Record<MessageKey, string>> = { en, es };

const isLocale = (v: unknown): v is Locale => v === 'en' || v === 'es';
/** The browser's language, unless the person picked one; the instance default comes later. */
/** A supported language from the browser settings, if any. */
function browserLocale(): Locale | null {
  for (const tag of navigator.languages ?? [navigator.language]) {
    const base = tag?.toLowerCase().split('-')[0];
    if (isLocale(base)) return base;
  }
  return null;
}
function initial(): Locale {
  const saved = prefs.get('locale');
  if (isLocale(saved)) return saved;
  return browserLocale() ?? 'en';
}

let current: Locale = initial();
const listeners = new Set<() => void>();
document.documentElement.lang = current;

export function getLocale() {
  return current;
}
export function setLocale(locale: Locale, remember = true) {
  if (remember) prefs.set('locale', locale);
  if (locale === current) return;
  current = locale;
  document.documentElement.lang = locale;
  listeners.forEach((l) => l());
}
/** The instance default applies only when neither the person nor their browser picked a supported language. */
export function applyInstanceLocale(locale: string) {
  if (!prefs.get('locale') && !browserLocale() && isLocale(locale)) setLocale(locale, false);
}
export function useLocale(): Locale {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => current,
  );
}

const fill = (text: string, params?: Params) => (params ? text.replace(/\{(\w+)\}/g, (m, k) => (k in params ? String(params[k]) : m)) : text);

export function t(key: MessageKey, params?: Params): string {
  return fill(dictionaries[current][key] ?? en[key] ?? key, params);
}
export function tn(key: PluralKey, count: number, params?: Params): string {
  const rule = new Intl.PluralRules(current).select(count) === 'one' ? 'one' : 'other';
  return t(`${key}.${rule}` as MessageKey, { count: count.toLocaleString(current), ...params });
}
export function has(key: string): key is MessageKey {
  return key in en;
}

/** Readable message for any thrown error; API errors are translated by their stable code. */
export function errorText(e: unknown): string {
  if (e instanceof ApiError) {
    const key = `error.${e.code}`;
    if (has(key)) return t(key);
    if (e.status === 401) return t('error.unauthorized');
    if (e.status === 403) return t('error.forbidden');
    if (e.status === 404) return t('error.not_found');
    if (e.status === 429) return t('error.rate_limited');
    if (e.status >= 500) return t('error.server');
    return e.message;
  }
  if (e instanceof TypeError) return t('error.network');
  return e instanceof Error ? e.message : String(e);
}
