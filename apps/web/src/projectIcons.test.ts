import { describe, expect, it } from 'vitest';
import { PROJECT_COLORS } from './ui/projectIcons';

function luminance(hex: string) {
  const channel = (i: number) => {
    const c = parseInt(hex.slice(1 + i * 2, 3 + i * 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(0) + 0.7152 * channel(1) + 0.0722 * channel(2);
}

describe('project looks', () => {
  it('keeps white initials readable on every preset colour', () => {
    // 3:1 is the WCAG minimum for icons and large text.
    for (const color of PROJECT_COLORS) expect(1.05 / (luminance(color) + 0.05), color).toBeGreaterThanOrEqual(3);
  });
});
