import { describe, expect, it } from 'vitest';
import { extension, fileVisual, hasThumbnail, previewKind, previewLimit, rebaseAttachments } from './files';

describe('previewKind', () => {
  it.each([
    ['Informe.PDF', '', 'pdf'],
    ['tabla.xlsx', 'application/octet-stream', 'sheet'],
    ['datos.csv', '', 'sheet'],
    ['carta.docx', '', 'docx'],
    ['README.md', '', 'markdown'],
    ['player.gd', '', 'code'],
    ['Dockerfile', '', 'code'],
    ['logo.svg', 'image/svg+xml', 'image'],
    ['clip.MOV', '', 'video'],
    ['voz.opus', '', 'audio'],
    ['escena.glb', '', 'model'],
    ['sin-extension', 'application/pdf', 'pdf'],
    ['sin-extension', 'text/plain', 'code'],
    ['captura', 'image/png', 'image'],
    ['archivo.bin', 'application/octet-stream', 'none'],
    ['.hidden', '', 'none'],
  ])('%s (%s) → %s', (name, type, kind) => {
    expect(previewKind(name, type)).toBe(kind);
  });

  it('reads extensions case-insensitively and ignores dotfiles', () => {
    expect(extension('A.Tar.GZ')).toBe('gz');
    expect(extension('.bashrc')).toBe('');
  });
});

describe('limits and visuals', () => {
  it('only gates viewers that load files into memory', () => {
    expect(previewLimit('video')).toBe(Infinity);
    expect(previewLimit('pdf')).toBe(Infinity);
    expect(previewLimit('code')).toBe(20 * 1024 * 1024);
    expect(previewLimit('sheet')).toBe(50 * 1024 * 1024);
  });
  it('labels files by extension', () => {
    expect(fileVisual('a.pdf')).toEqual({ label: 'PDF', tone: 'red' });
    expect(fileVisual('x', 'application/octet-stream').label).toBe('FILE');
    expect(fileVisual('x', 'image/png').label).toBe('IMAG');
  });
  it('knows which files have server thumbnails', () => {
    expect(hasThumbnail('a.JPG', 'application/octet-stream')).toBe(true);
    expect(hasThumbnail('a.gif', 'image/gif')).toBe(false);
  });
});

describe('rebaseAttachments', () => {
  const f = (id: string) => ({ upload_id: id });
  it('keeps files added by the newer version and honours removals', () => {
    // Base had a+b; this edit removed b and added c; meanwhile someone saved a+b+d.
    const merged = rebaseAttachments([f('a'), f('b')], [f('a'), f('c')], [f('a'), f('b'), f('d')]);
    expect(merged.map((a) => a.upload_id)).toEqual(['a', 'd', 'c']);
  });
});
