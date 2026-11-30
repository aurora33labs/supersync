import { Suspense, lazy } from 'react';

// The full renderer (GFM, highlighting, KaTeX, Mermaid) is a separate chunk loaded on first use.
const RichMarkdown = lazy(() => import('./RichMarkdown'));

export function Markdown({ text, toc }: { text: string; toc?: boolean }) {
  return (
    <Suspense fallback={<pre className="markdown-fallback">{text}</pre>}>
      <RichMarkdown text={text} toc={toc} />
    </Suspense>
  );
}
