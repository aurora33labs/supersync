import { getLocale, t } from './i18n';

const units = ['B', 'KB', 'MB', 'GB', 'TB'];
export function bytes(n: number): string {
  let i = 0;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  const value = n.toLocaleString(getLocale(), { maximumFractionDigits: i === 0 || n >= 10 ? 0 : 1 });
  return `${value} ${units[i]}`;
}

const cache = new Map<string, Intl.RelativeTimeFormat | Intl.DateTimeFormat>();
function formatter<T extends Intl.RelativeTimeFormat | Intl.DateTimeFormat>(kind: string, make: (locale: string) => T): T {
  const key = `${kind}:${getLocale()}`;
  if (!cache.has(key)) cache.set(key, make(getLocale()));
  return cache.get(key) as T;
}
const relative = () => formatter('rel', (l) => new Intl.RelativeTimeFormat(l, { numeric: 'auto' }));
const absolute = () => formatter('abs', (l) => new Intl.DateTimeFormat(l, { dateStyle: 'medium', timeStyle: 'short' }));
const dayFormat = () => formatter('day', (l) => new Intl.DateTimeFormat(l, { weekday: 'long', day: 'numeric', month: 'long' }));

export function when(iso: string): string {
  const seconds = (new Date(iso).getTime() - Date.now()) / 1000;
  const abs = Math.abs(seconds);
  if (abs < 60) return t('time.now');
  if (abs < 3600) return relative().format(Math.round(seconds / 60), 'minute');
  if (abs < 86400) return relative().format(Math.round(seconds / 3600), 'hour');
  if (abs < 7 * 86400) return relative().format(Math.round(seconds / 86400), 'day');
  return absolute().format(new Date(iso));
}
export const fullDate = (iso: string) => absolute().format(new Date(iso));
/** Unix seconds, as the API returns for expiries. */
export const fromSeconds = (seconds: number) => absolute().format(new Date(seconds * 1000));
/** Heading for a day group: "Today", "Yesterday" or the date. */
export function dayLabel(iso: string): string {
  const d = new Date(iso);
  const today = new Date();
  const yesterday = new Date(Date.now() - 86400000);
  const same = (a: Date, b: Date) => a.toDateString() === b.toDateString();
  if (same(d, today)) return t('time.today');
  if (same(d, yesterday)) return t('time.yesterday');
  const label = dayFormat().format(d);
  return label.charAt(0).toUpperCase() + label.slice(1);
}

export const kindLabel = (kind: string) => {
  const key = `kind.${kind}` as const;
  return ['kind.file', 'kind.note', 'kind.paste', 'kind.artifact'].includes(key) ? t(key as 'kind.file') : kind;
};
export const isImage = (mediaType: string) => ['image/png', 'image/jpeg', 'image/webp'].includes(mediaType);
