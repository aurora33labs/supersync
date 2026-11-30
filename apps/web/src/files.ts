import { t } from './i18n';
export type PreviewKind = 'image' | 'pdf' | 'docx' | 'sheet' | 'markdown' | 'code' | 'video' | 'audio' | 'model' | 'none';

const EXT: Record<string, PreviewKind> = {};
const add = (kind: PreviewKind, exts: string) => exts.split(' ').forEach((e) => (EXT[e] = kind));
add('image', 'png jpg jpeg gif webp avif bmp svg ico');
add('pdf', 'pdf');
add('docx', 'docx');
add('sheet', 'xlsx xlsm xls ods csv tsv');
add('markdown', 'md markdown mdx');
add(
  'code',
  'txt log json jsonl js mjs cjs ts tsx jsx py rs go java kt c h cpp hpp cs rb php swift gd gdshader shader glsl ' +
    'toml yaml yml ini cfg conf env sh bash zsh fish ps1 sql html htm xml css scss vue svelte lua r dart ' +
    'dockerfile makefile tscn tres godot import csproj gradle properties diff patch srt vtt',
);
add('video', 'mp4 m4v webm ogv mov');
add('audio', 'mp3 m4a ogg oga opus wav flac aac');
add('model', 'glb gltf obj stl');

export function extension(name: string): string {
  const base = name.toLowerCase().split('/').pop() ?? '';
  if (base === 'dockerfile' || base === 'makefile') return base;
  const dot = base.lastIndexOf('.');
  return dot > 0 ? base.slice(dot + 1) : '';
}

/** Which viewer handles a file, by extension first (CLI uploads are often application/octet-stream). */
export function previewKind(name: string, mediaType = ''): PreviewKind {
  const byExt = EXT[extension(name)];
  if (byExt) return byExt;
  const t = mediaType.toLowerCase();
  if (t === 'application/pdf') return 'pdf';
  if (t.startsWith('image/')) return 'image';
  if (t.startsWith('video/')) return 'video';
  if (t.startsWith('audio/')) return 'audio';
  if (t === 'text/markdown') return 'markdown';
  if (t === 'text/csv') return 'sheet';
  if (t.startsWith('text/') || t === 'application/json') return 'code';
  if (t.includes('wordprocessingml')) return 'docx';
  if (t.includes('spreadsheetml') || t.includes('ms-excel')) return 'sheet';
  if (t.startsWith('model/gltf')) return 'model';
  return 'none';
}

/** Viewers that stream from the server need no size gate; the rest load the whole file into memory. */
export function previewLimit(kind: PreviewKind): number {
  switch (kind) {
    case 'markdown':
    case 'code':
      return 20 * 1024 * 1024;
    case 'docx':
    case 'sheet':
    case 'model':
      return 50 * 1024 * 1024;
    default:
      return Infinity;
  }
}

export interface FileVisual {
  label: string;
  tone: string;
}
/** Short label and colour family for file icons and cards. */
export function fileVisual(name: string, mediaType = ''): FileVisual {
  const ext = extension(name);
  const kind = previewKind(name, mediaType);
  const label = ext ? ext.slice(0, 4).toUpperCase() : kind === 'none' ? 'FILE' : kind.slice(0, 4).toUpperCase();
  const tone: Record<PreviewKind, string> = {
    image: 'violet',
    pdf: 'red',
    docx: 'blue',
    sheet: 'green',
    markdown: 'slate',
    code: 'amber',
    video: 'pink',
    audio: 'teal',
    model: 'orange',
    none: 'gray',
  };
  return { label, tone: tone[kind] };
}

export const kindName = (kind: PreviewKind) => t(`previewKind.${kind}`);

/** The server makes thumbnails only for these raster types. */
export const hasThumbnail = (name: string, mediaType: string) =>
  ['image/png', 'image/jpeg', 'image/webp'].includes(mediaType) || ['png', 'jpg', 'jpeg', 'webp'].includes(extension(name));

/** Files to keep when an edit moves onto a newer version: everything the newer version has,
 *  minus what this edit removed from its own base, plus what it kept that the newer one lacks. */
export function rebaseAttachments<T extends { upload_id: string }>(base: T[], kept: T[], latest: T[]): T[] {
  const has = (list: T[], a: T) => list.some((x) => x.upload_id === a.upload_id);
  const removed = base.filter((a) => !has(kept, a));
  return [...latest.filter((a) => !has(removed, a)), ...kept.filter((a) => !has(latest, a))];
}
