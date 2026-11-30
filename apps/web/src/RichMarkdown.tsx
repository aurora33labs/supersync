import { t } from './i18n';
import 'katex/dist/katex.min.css';
import { Children, isValidElement, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import ReactMarkdown from 'react-markdown';
import rehypeHighlight from 'rehype-highlight';
import rehypeKatex from 'rehype-katex';
import remarkGfm from 'remark-gfm';
import remarkMath from 'remark-math';

// Notes and .md files come from other users and agents: no raw HTML (react-markdown's default),
// only http(s)/mailto/anchor links, and no remote images (the CSP would block them anyway).
const safeUrl = (url: string) => (/^(https?:|mailto:|#)/i.test(url) ? url : '');

export interface Heading {
  level: number;
  text: string;
  id: string;
}

export const slug = (text: string) =>
  text
    .toLowerCase()
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .replace(/[^\w\s-]/g, '')
    .trim()
    .replace(/\s+/g, '-')
    .slice(0, 80) || 'seccion';

/** Headings outside code fences, for the side table of contents. */
export function headings(markdown: string): Heading[] {
  const out: Heading[] = [];
  let fenced = false;
  const seen = new Map<string, number>();
  for (const line of markdown.split('\n')) {
    if (/^\s*(```|~~~)/.test(line)) fenced = !fenced;
    const m = !fenced && /^(#{1,3})\s+(.+?)\s*#*\s*$/.exec(line);
    if (!m) continue;
    const text = m[2].replace(/[*_`[\]]/g, '');
    const base = slug(text);
    const n = seen.get(base) ?? 0;
    seen.set(base, n + 1);
    out.push({ level: m[1].length, text, id: n ? `${base}-${n}` : base });
  }
  return out;
}

const textOf = (node: ReactNode): string =>
  Children.toArray(node)
    .map((c) => (typeof c === 'string' || typeof c === 'number' ? String(c) : isValidElement(c) ? textOf((c.props as { children?: ReactNode }).children) : ''))
    .join('');

export default function RichMarkdown({ text, toc = false }: { text: string; toc?: boolean }) {
  // Heading ids must match headings(): count duplicates in document order.
  const counts = new Map<string, number>();
  const heading = (Tag: 'h1' | 'h2' | 'h3' | 'h4') =>
    function Heading({ children }: { children?: ReactNode }) {
      const base = slug(textOf(children));
      const n = counts.get(base) ?? 0;
      counts.set(base, n + 1);
      return <Tag id={n ? `${base}-${n}` : base}>{children}</Tag>;
    };
  const items = toc ? headings(text) : [];
  const body = (
    <div className="markdown">
      <ReactMarkdown
        remarkPlugins={[remarkGfm, remarkMath]}
        rehypePlugins={[[rehypeKatex, { throwOnError: false, strict: 'ignore' }], [rehypeHighlight, { detect: false, ignoreMissing: true }]]}
        urlTransform={safeUrl}
        components={{
          a: ({ node: _node, href, ...props }) =>
            href?.startsWith('#') ? <a href={href} {...props} /> : <a href={href} {...props} target="_blank" rel="noopener noreferrer" />,
          img: ({ alt }) => <span className="blocked-image">[{t('viewer.externalImage')}{alt ? `: ${alt}` : ''}]</span>,
          // GFM task checkboxes are read-only and have no label of their own.
          input: ({ node: _node, ...props }) =>
            props.type === 'checkbox' ? <input {...props} aria-label={t(props.checked ? 'viewer.taskDone' : 'viewer.taskOpen')} /> : <input {...props} />,
          h1: heading('h1'),
          h2: heading('h2'),
          h3: heading('h3'),
          pre: ({ children }) => {
            const code = Children.toArray(children)[0];
            const props = isValidElement(code) ? (code.props as { className?: string; children?: ReactNode }) : {};
            if (props.className?.includes('language-mermaid')) return <Mermaid code={textOf(props.children)} />;
            return <CodeBlock text={textOf(props.children)}>{children}</CodeBlock>;
          },
        }}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
  if (items.length < 3) return body;
  return (
    <div className="markdown-with-toc">
      {body}
      <nav className="toc" aria-label={t('viewer.toc')}>
        <span className="toc-title">{t('viewer.toc')}</span>
        {items.map((h) => (
          <a key={h.id} href={`#${h.id}`} className={`toc-l${h.level}`} onClick={(e) => {
            e.preventDefault();
            document.getElementById(h.id)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
          }}>
            {h.text}
          </a>
        ))}
      </nav>
    </div>
  );
}

function CodeBlock({ text, children }: { text: string; children: ReactNode }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="code-block">
      <button
        type="button"
        className="copy"
        onClick={() => navigator.clipboard?.writeText(text).then(() => {
          setCopied(true);
          setTimeout(() => setCopied(false), 1500);
        })}
      >
        {copied ? t('common.copied') : t('common.copy')}
      </button>
      <pre>{children}</pre>
    </div>
  );
}

let mermaidReady: Promise<typeof import('mermaid').default> | null = null;
function loadMermaid() {
  mermaidReady ??= import('mermaid').then(({ default: mermaid }) => {
    const dark = document.documentElement.dataset.theme === 'dark';
    // strict: no HTML labels or click handlers; output is sanitised by DOMPurify.
    mermaid.initialize({ startOnLoad: false, securityLevel: 'strict', theme: dark ? 'dark' : 'default' });
    return mermaid;
  });
  return mermaidReady;
}

function Mermaid({ code }: { code: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const id = useId().replace(/[^a-zA-Z0-9]/g, '');
  const [error, setError] = useState('');
  useEffect(() => {
    let cancelled = false;
    loadMermaid()
      .then((m) => m.render(`mermaid-${id}`, code))
      .then(({ svg }) => {
        if (!cancelled && ref.current) ref.current.innerHTML = svg;
      })
      .catch((e) => !cancelled && setError(String(e?.message ?? e)));
    return () => {
      cancelled = true;
    };
  }, [code, id]);
  if (error)
    return (
      <div className="code-block">
        <pre>
          <code>{code}</code>
        </pre>
        <p className="error small">{t('viewer.badDiagram', { error: error.split('\n')[0] })}</p>
      </div>
    );
  return <div className="mermaid" ref={ref} aria-label={t('viewer.diagram')} />;
}
