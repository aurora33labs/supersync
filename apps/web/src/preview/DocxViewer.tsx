import { t } from '../i18n';
import { renderAsync } from 'docx-preview';
import { useEffect, useRef, useState } from 'react';
import { Loading } from './Loading';
import type { ViewerProps } from './types';
import { useFile } from './useFile';

// Page look inside the frame; the app's stylesheets don't reach it.
const FRAME_CSS = `
  html, body { margin: 0; background: transparent; }
  .docx-wrapper { background: transparent !important; padding: 1.5rem !important; }
  .docx-wrapper > section.docx { box-shadow: 0 2px 10px rgb(0 0 0 / 0.18) !important; margin-bottom: 1.5rem !important; color: #111; }
`;

/**
 * Word documents become HTML, so they render inside a sandboxed frame without script permission:
 * nothing in a document can run in the app's origin, even if the converter let it through.
 */
export default function DocxViewer({ url }: ViewerProps) {
  const { data, progress } = useFile(url);
  const frame = useRef<HTMLIFrameElement>(null);
  const [frameReady, setFrameReady] = useState(false);
  const [rendered, setRendered] = useState(false);
  const [error, setError] = useState<Error | null>(null);
  useEffect(() => {
    const doc = frame.current?.contentDocument;
    if (!data || !frameReady || !doc) return;
    setRendered(false);
    renderAsync(data, doc.body, doc.head, {
      className: 'docx',
      inWrapper: true,
      breakPages: true,
      ignoreLastRenderedPageBreak: true,
      useBase64URL: false,
      renderHeaders: true,
      renderFooters: true,
      renderFootnotes: true,
      experimental: false,
    }).then(
      () => {
        // The converter replaces the head's contents, so the page look goes in afterwards.
        const style = doc.createElement('style');
        style.textContent = FRAME_CSS;
        doc.head.append(style);
        // External links open in a new tab; anything else (javascript:, file:) is neutralised.
        doc.querySelectorAll('a[href]').forEach((a) => {
          const href = a.getAttribute('href') ?? '';
          if (/^https?:|^mailto:/i.test(href)) {
            a.setAttribute('target', '_blank');
            a.setAttribute('rel', 'noopener noreferrer');
          } else if (!href.startsWith('#')) a.removeAttribute('href');
        });
        setRendered(true);
      },
      (e) => setError(e instanceof Error ? e : new Error(String(e))),
    );
  }, [data, frameReady]);
  if (error) throw new Error(t('viewer.docxFailed', { error: error.message }));
  return (
    <div className="docx-viewer">
      {(!data || !rendered) && <Loading {...progress} label={data ? t('viewer.layingOut') : undefined} />}
      <iframe
        ref={frame}
        className="docx-frame"
        title={t('viewer.document')}
        sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
        srcDoc="<!doctype html><html><head></head><body></body></html>"
        onLoad={() => setFrameReady(true)}
      />
    </div>
  );
}
