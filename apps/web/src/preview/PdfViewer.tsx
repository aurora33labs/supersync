import { t } from '../i18n';
import 'pdfjs-dist/web/pdf_viewer.css';
import * as pdfjs from 'pdfjs-dist';
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url';
import { EventBus, PDFFindController, PDFLinkService, PDFViewer } from 'pdfjs-dist/web/pdf_viewer.mjs';
import { useEffect, useRef, useState } from 'react';
import { Loading } from './Loading';
import type { ViewerProps } from './types';

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;
// Fonts, CMaps and decoders are copied to /pdfjs by scripts/copy-pdfjs.mjs.
const ASSETS = '/pdfjs/';

const NO_RESULTS = '∅';
export default function PdfViewer({ inline }: ViewerProps) {
  const container = useRef<HTMLDivElement>(null);
  const viewerRef = useRef<PDFViewer | null>(null);
  const busRef = useRef<EventBus | null>(null);
  const [pages, setPages] = useState(0);
  const [page, setPage] = useState(1);
  const [scale, setScale] = useState('page-width');
  const [query, setQuery] = useState('');
  const [found, setFound] = useState('');
  const [progress, setProgress] = useState({ done: 0, total: 0 });
  const [error, setError] = useState<Error | null>(null);
  const [doc, setDoc] = useState<pdfjs.PDFDocumentProxy | null>(null);

  useEffect(() => {
    const eventBus = new EventBus();
    const linkService = new PDFLinkService({ eventBus, externalLinkTarget: 2, externalLinkRel: 'noopener noreferrer' });
    const findController = new PDFFindController({ eventBus, linkService });
    const viewer = new PDFViewer({ container: container.current!, eventBus, linkService, findController, removePageBorders: false });
    linkService.setViewer(viewer);
    viewerRef.current = viewer;
    busRef.current = eventBus;
    eventBus.on('pagesinit', () => {
      viewer.currentScaleValue = 'page-width';
    });
    eventBus.on('pagechanging', (e: { pageNumber: number }) => setPage(e.pageNumber));
    eventBus.on('scalechanging', (e: { presetValue?: string; scale: number }) => setScale(e.presetValue ?? String(e.scale)));
    eventBus.on('updatefindmatchescount', (e: { matchesCount: { current: number; total: number } }) =>
      setFound(e.matchesCount.total ? t('viewer.matchOf', { current: e.matchesCount.current, total: e.matchesCount.total }) : NO_RESULTS),
    );
    eventBus.on('updatefindcontrolstate', (e: { state: number; matchesCount: { current: number; total: number } }) => {
      if (e.state === 1) setFound(NO_RESULTS);
    });

    // Streams with HTTP ranges, so large PDFs open without downloading everything first.
    const task = pdfjs.getDocument({
      url: inline,
      cMapUrl: `${ASSETS}cmaps/`,
      cMapPacked: true,
      standardFontDataUrl: `${ASSETS}standard_fonts/`,
      wasmUrl: `${ASSETS}wasm/`,
      iccUrl: `${ASSETS}iccs/`,
      enableXfa: false,
    });
    task.onProgress = ({ loaded, total }: { loaded: number; total: number }) => setProgress({ done: loaded, total });
    task.promise.then(
      (pdf) => {
        setDoc(pdf);
        setPages(pdf.numPages);
        viewer.setDocument(pdf);
        linkService.setDocument(pdf, null);
      },
      (e) => setError(e instanceof Error ? e : new Error(String(e))),
    );
    return () => {
      // Destroying the worker while the viewer is still initialising pages makes pdf.js log errors,
      // so wait for page setup when it is in flight (the viewer's DOM is already detached).
      const settled = viewer.pagesPromise;
      if (settled) settled.finally(() => task.destroy());
      else task.destroy();
    };
  }, [inline]);

  if (error) throw new Error(t('viewer.pdfFailed', { error: error.message }));
  const viewer = viewerRef.current;
  const find = (again: boolean, previous = false) =>
    busRef.current?.dispatch('find', {
      source: null,
      type: again ? 'again' : '',
      query,
      caseSensitive: false,
      entireWord: false,
      highlightAll: true,
      findPrevious: previous,
      matchDiacritics: false,
    });
  const zoom = (factor: number) => {
    if (viewer) viewer.currentScale = Math.min(8, Math.max(0.25, viewer.currentScale * factor));
  };

  return (
    <div className="pdf-viewer">
      <div className="viewer-toolbar">
        <label className="page-input">
          <input
            type="number"
            min={1}
            max={pages || 1}
            value={page}
            onChange={(e) => {
              const n = Number(e.target.value);
              if (viewer && n >= 1 && n <= pages) viewer.currentPageNumber = n;
              setPage(n);
            }}
            aria-label={t('viewer.page')}
          />
          <span className="muted">/ {pages || '…'}</span>
        </label>
        <span className="toolbar-sep" />
        <button onClick={() => zoom(1 / 1.2)} title={t('viewer.zoomOut')}>−</button>
        <select
          value={['page-width', 'page-fit', 'auto'].includes(scale) ? scale : 'custom'}
          onChange={(e) => {
            if (viewer && e.target.value !== 'custom') viewer.currentScaleValue = e.target.value;
          }}
          aria-label={t('viewer.zoom')}
        >
          <option value="page-width">{t('viewer.pageWidth')}</option>
          <option value="page-fit">{t('viewer.pageFit')}</option>
          <option value="auto">{t('viewer.auto')}</option>
          <option value="custom" disabled>
            {Math.round(Number(scale) * 100) || 100}%
          </option>
        </select>
        <button onClick={() => zoom(1.2)} title={t('viewer.zoomIn')}>+</button>
        <span className="toolbar-sep" />
        <form
          className="find"
          onSubmit={(e) => {
            e.preventDefault();
            find(found !== '' && found !== NO_RESULTS);
          }}
        >
          <input
            type="search"
            placeholder={t('viewer.searchPdf')}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setFound('');
            }}
          />
          {found && <span className="muted small">{found === NO_RESULTS ? t('viewer.noResults') : found}</span>}
          {found && found !== NO_RESULTS && (
            <>
              <button type="button" onClick={() => find(true, true)} title={t('common.previous')}>↑</button>
              <button type="button" onClick={() => find(true)} title={t('common.next')}>↓</button>
            </>
          )}
        </form>
      </div>
      <div className="pdf-body">
        {doc && pages > 1 && <Thumbnails doc={doc} current={page} onSelect={(n) => viewer && (viewer.currentPageNumber = n)} />}
        <div className="pdf-scroll" ref={container}>
          <div className="pdfViewer" />
          {!doc && <Loading {...progress} />}
        </div>
      </div>
    </div>
  );
}

/** Page thumbnails, rendered only when scrolled into view. */
function Thumbnails({ doc, current, onSelect }: { doc: pdfjs.PDFDocumentProxy; current: number; onSelect: (n: number) => void }) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // Scroll only the thumbnail column; scrollIntoView would also move the page when embedded.
    const box = list.current;
    const el = box?.querySelector<HTMLElement>(`[data-page="${current}"]`);
    if (!box || !el) return;
    if (el.offsetTop < box.scrollTop) box.scrollTop = el.offsetTop - 8;
    else if (el.offsetTop + el.offsetHeight > box.scrollTop + box.clientHeight) box.scrollTop = el.offsetTop + el.offsetHeight - box.clientHeight + 8;
  }, [current]);
  return (
    <div className="pdf-thumbs" ref={list} style={{ position: 'relative' }}>
      {Array.from({ length: Math.min(doc.numPages, 500) }, (_, i) => (
        <Thumb key={i} doc={doc} n={i + 1} active={current === i + 1} onSelect={onSelect} />
      ))}
    </div>
  );
}

function Thumb({ doc, n, active, onSelect }: { doc: pdfjs.PDFDocumentProxy; n: number; active: boolean; onSelect: (n: number) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const el = canvas.current!;
    let task: { cancel(): void } | null = null;
    const io = new IntersectionObserver(async ([entry]) => {
      if (!entry.isIntersecting) return;
      io.disconnect();
      const page = await doc.getPage(n);
      const vp = page.getViewport({ scale: 1 });
      const viewport = page.getViewport({ scale: 220 / vp.width });
      el.width = viewport.width;
      el.height = viewport.height;
      const render = page.render({ canvas: el, viewport });
      task = render;
      await render.promise.catch(() => {});
    });
    io.observe(el);
    return () => {
      io.disconnect();
      task?.cancel();
    };
  }, [doc, n]);
  return (
    <button type="button" className={`pdf-thumb ${active ? 'active' : ''}`} data-page={n} onClick={() => onSelect(n)}>
      <canvas ref={canvas} width={110} height={150} />
      <span>{n}</span>
    </button>
  );
}
