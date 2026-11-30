import { t } from '../i18n';
import hljs from 'highlight.js/lib/core';
import bash from 'highlight.js/lib/languages/bash';
import cpp from 'highlight.js/lib/languages/cpp';
import csharp from 'highlight.js/lib/languages/csharp';
import css from 'highlight.js/lib/languages/css';
import diff from 'highlight.js/lib/languages/diff';
import dockerfile from 'highlight.js/lib/languages/dockerfile';
import go from 'highlight.js/lib/languages/go';
import ini from 'highlight.js/lib/languages/ini';
import java from 'highlight.js/lib/languages/java';
import javascript from 'highlight.js/lib/languages/javascript';
import json from 'highlight.js/lib/languages/json';
import kotlin from 'highlight.js/lib/languages/kotlin';
import lua from 'highlight.js/lib/languages/lua';
import makefile from 'highlight.js/lib/languages/makefile';
import php from 'highlight.js/lib/languages/php';
import powershell from 'highlight.js/lib/languages/powershell';
import python from 'highlight.js/lib/languages/python';
import ruby from 'highlight.js/lib/languages/ruby';
import rust from 'highlight.js/lib/languages/rust';
import scss from 'highlight.js/lib/languages/scss';
import sql from 'highlight.js/lib/languages/sql';
import swift from 'highlight.js/lib/languages/swift';
import typescript from 'highlight.js/lib/languages/typescript';
import xml from 'highlight.js/lib/languages/xml';
import yaml from 'highlight.js/lib/languages/yaml';
import { useMemo, useState } from 'react';
import { extension } from '../files';
import { Loading } from './Loading';
import type { ViewerProps } from './types';
import { decodeText, useFile } from './useFile';

const LANGS = { bash, cpp, csharp, css, diff, dockerfile, go, ini, java, javascript, json, kotlin, lua, makefile, php, powershell, python, ruby, rust, scss, sql, swift, typescript, xml, yaml };
Object.entries(LANGS).forEach(([name, lang]) => hljs.registerLanguage(name, lang));

const BY_EXT: Record<string, string> = {
  js: 'javascript', mjs: 'javascript', cjs: 'javascript', jsx: 'javascript', ts: 'typescript', tsx: 'typescript',
  py: 'python', gd: 'python', rs: 'rust', go: 'go', java: 'java', kt: 'kotlin', c: 'cpp', h: 'cpp', cpp: 'cpp', hpp: 'cpp',
  cs: 'csharp', rb: 'ruby', php: 'php', swift: 'swift', lua: 'lua', json: 'json', jsonl: 'json', toml: 'ini', ini: 'ini',
  cfg: 'ini', conf: 'ini', env: 'ini', properties: 'ini', tscn: 'ini', tres: 'ini', godot: 'ini', import: 'ini',
  yaml: 'yaml', yml: 'yaml', sh: 'bash', bash: 'bash', zsh: 'bash', fish: 'bash', ps1: 'powershell', sql: 'sql',
  html: 'xml', htm: 'xml', xml: 'xml', svg: 'xml', csproj: 'xml', vue: 'xml', svelte: 'xml', css: 'css', scss: 'scss',
  diff: 'diff', patch: 'diff', dockerfile: 'dockerfile', makefile: 'makefile', gdshader: 'cpp', shader: 'cpp', glsl: 'cpp',
};
/** Highlighting very large files freezes the tab; above this, show plain text. */
const HIGHLIGHT_LIMIT = 400_000;

export default function CodeViewer({ url, file }: ViewerProps) {
  const { data, progress } = useFile(url);
  const [wrap, setWrap] = useState(false);
  const [formatted, setFormatted] = useState(true);
  const [copied, setCopied] = useState(false);
  const ext = extension(file.name);
  const raw = useMemo(() => (data ? decodeText(data) : ''), [data]);
  const pretty = useMemo(() => {
    if (ext !== 'json') return null;
    try {
      return JSON.stringify(JSON.parse(raw), null, 2);
    } catch {
      return null;
    }
  }, [raw, ext]);
  const text = pretty && formatted ? pretty : raw;
  const html = useMemo(() => {
    const lang = BY_EXT[ext];
    if (!lang || text.length > HIGHLIGHT_LIMIT) return null;
    // hljs escapes its input, so the result is safe to inject.
    return hljs.highlight(text, { language: lang, ignoreIllegals: true }).value;
  }, [text, ext]);
  if (!data) return <Loading {...progress} />;
  const lines = text.split('\n').length;
  return (
    <div className="code-viewer">
      <div className="viewer-toolbar">
        <span className="muted small">
          {BY_EXT[ext] ?? t('viewer.text')} · {t('viewer.lines', { count: lines.toLocaleString() })}
        </span>
        <span className="spacer" />
        {pretty && (
          <button className={formatted ? 'active' : ''} onClick={() => setFormatted(!formatted)}>
            {formatted ? t('viewer.formatted') : t('viewer.original')}
          </button>
        )}
        <button className={wrap ? 'active' : ''} onClick={() => setWrap(!wrap)}>
          {t('viewer.wrap')}
        </button>
        <button
          onClick={() =>
            navigator.clipboard?.writeText(text).then(() => {
              setCopied(true);
              setTimeout(() => setCopied(false), 1500);
            })
          }
        >
          {copied ? t('common.copied') : t('common.copy')}
        </button>
      </div>
      <div className={`code-scroll ${wrap ? 'wrap' : ''}`}>
        <pre className="gutter" aria-hidden>
          {Array.from({ length: lines }, (_, i) => i + 1).join('\n')}
        </pre>
        {html !== null ? (
          <pre className="hljs code" dangerouslySetInnerHTML={{ __html: html }} />
        ) : (
          <pre className="code">{text}</pre>
        )}
      </div>
    </div>
  );
}
