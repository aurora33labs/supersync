import { describe, expect, it } from 'vitest';
import css from './styles/tokens.css?raw';
import content from './styles/content.css?raw';

// Guards the WCAG 2.2 AA contrast of the design tokens, so a palette tweak can't silently break it.

function block(selector: string) {
  const start = css.indexOf(`${selector} {`);
  const body = css.slice(start, css.indexOf('\n}', start));
  return Object.fromEntries([...body.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})\s*;/gi)].map((m) => [m[1], m[2]]));
}
const light = block(':root');
const dark = { ...light, ...block(":root[data-theme='dark']") };

function luminance(hex: string) {
  const channel = (i: number) => {
    const c = parseInt(hex.slice(1 + i * 2, 3 + i * 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(0) + 0.7152 * channel(1) + 0.0722 * channel(2);
}
function ratio(a: string, b: string) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

// [foreground, background, minimum]: 4.5 for text, 3 for control borders and focus indicators.
const pairs: [string, string, number][] = [
  ...['bg', 'surface', 'surface-2', 'surface-3', 'sidebar-bg'].flatMap((bg): [string, string, number][] => [
    ['text', bg, 4.5],
    ['muted', bg, 4.5],
    ['accent-fg', bg, 4.5],
  ]),
  ...['bg', 'surface', 'surface-2'].map((bg): [string, string, number] => ['subtle', bg, 4.5]),
  ...['surface', 'surface-2'].flatMap((bg): [string, string, number][] => [
    ['danger', bg, 4.5],
    ['ok', bg, 4.5],
    ['warning', bg, 4.5],
    ['info', bg, 4.5],
  ]),
  ['accent-text', 'accent', 4.5],
  ['accent-text', 'accent-hover', 4.5],
  ['danger-text', 'danger', 4.5],
  ['highlight-text', 'highlight', 4.5],
  ['input-border', 'surface', 3],
  ['accent-fg', 'surface', 3],
];

describe.each([
  ['light', light],
  ['dark', dark],
])('%s theme', (_, tokens: Record<string, string>) => {
  it.each(pairs)('%s on %s', (fg, bg, min) => {
    expect(tokens[fg], fg).toBeDefined();
    expect(tokens[bg], bg).toBeDefined();
    expect(ratio(tokens[fg], tokens[bg])).toBeGreaterThanOrEqual(min);
  });
  it('light soft backgrounds keep status text readable', () => {
    if (tokens === dark) return; // dark soft tones are translucent; checked visually and by axe in e2e
    for (const [fg, bg] of [['accent-fg', 'accent-soft'], ['danger', 'danger-soft'], ['ok', 'ok-soft'], ['warning', 'warning-soft'], ['info', 'info-soft']])
      expect(ratio(tokens[fg], tokens[bg]), `${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
  });
});

describe('file icon tones', () => {
  it.each([...content.matchAll(/\.tone-([\w-]+) \{ --tone: (#[0-9a-f]{6}); \}/gi)].map((m) => [m[1], m[2]]))('white label on %s', (_, tone) => {
    expect(ratio('#ffffff', tone)).toBeGreaterThanOrEqual(4.5);
  });
});
