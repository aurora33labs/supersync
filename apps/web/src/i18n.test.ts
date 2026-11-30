import { describe, expect, it } from 'vitest';
import { en } from './i18n/en';
import { es } from './i18n/es';
import { setLocale, t, tn } from './i18n';

const params = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

describe('i18n', () => {
  it('has the same placeholders in every language', () => {
    for (const key of Object.keys(en) as (keyof typeof en)[]) {
      expect(params(es[key]), key).toEqual(params(en[key]));
    }
  });
  it('fills parameters and plurals in the current language', () => {
    setLocale('en', false);
    expect(t('project.created', { name: 'Web' })).toBe('Project “Web” created');
    expect(tn('catalog.count', 1)).toBe('1 publication');
    expect(tn('catalog.count', 3)).toBe('3 publications');
    setLocale('es', false);
    expect(tn('catalog.count', 1)).toBe('1 publicación');
    expect(t('nav.settings')).toBe('Ajustes');
    setLocale('en', false);
  });
});
