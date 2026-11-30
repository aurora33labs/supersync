import { describe, expect, it } from 'vitest';
import { match, paths } from './router';

describe('match', () => {
  it('routes the account pages', () => {
    expect(match('/invite')).toEqual({ name: 'invite' });
    expect(match('/reset')).toEqual({ name: 'reset' });
    expect(match(paths.settings)).toEqual({ name: 'settings' });
    expect(match(paths.admin)).toEqual({ name: 'admin' });
    expect(match(paths.members('a b'))).toEqual({ name: 'members', project: 'a b' });
    expect(match(paths.projectSettings('a b'))).toEqual({ name: 'project-settings', project: 'a b' });
  });
  it('keeps unknown and nested paths on home', () => {
    expect(match('/invite/extra')).toEqual({ name: 'home' });
    expect(match('/nope')).toEqual({ name: 'home' });
  });
});
