import { Component, Suspense, lazy, useEffect, useState, type ComponentType, type ReactNode } from 'react';
import { fileUrl, inlineUrl } from '../api';
import { FileIcon } from '../FileIcon';
import { ChevronLeft, ChevronRight, Download, Maximize2, X } from 'lucide-react';
import { t } from '../i18n';
import { Button, IconButton } from '../ui';
import { kindName, previewKind, previewLimit, type PreviewKind } from '../files';
import { bytes } from '../format';
import { Loading } from './Loading';
import type { PreviewFile, ViewerProps } from './types';

// Each viewer (and its library) is a separate chunk, fetched the first time that file type is opened.
const VIEWERS: Partial<Record<PreviewKind, ComponentType<ViewerProps>>> = {
  image: lazy(() => import('./ImageViewer')),
  pdf: lazy(() => import('./PdfViewer')),
  docx: lazy(() => import('./DocxViewer')),
  sheet: lazy(() => import('./SheetViewer')),
  markdown: lazy(() => import('./MarkdownViewer')),
  code: lazy(() => import('./CodeViewer')),
  video: lazy(() => import('./MediaViewer').then((m) => ({ default: m.VideoViewer }))),
  audio: lazy(() => import('./MediaViewer').then((m) => ({ default: m.AudioViewer }))),
  model: lazy(() => import('./ModelViewer')),
};

interface Props {
  files: PreviewFile[];
  index: number;
  onIndex: (i: number) => void;
  /** Overlay mode when set; otherwise the preview is embedded in the page. */
  onClose?: () => void;
  onExpand?: () => void;
}

export function Preview({ files, index, onIndex, onClose, onExpand }: Props) {
  const file = files[Math.min(index, files.length - 1)];
  const overlay = !!onClose;
  const hasPrev = index > 0;
  const hasNext = index < files.length - 1;

  useEffect(() => {
    if (!overlay) return;
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement;
      if (target.closest('input, textarea, select, [contenteditable]')) return;
      if (e.key === 'Escape') onClose!();
      else if (e.key === 'ArrowLeft' && hasPrev) onIndex(index - 1);
      else if (e.key === 'ArrowRight' && hasNext) onIndex(index + 1);
    };
    window.addEventListener('keydown', onKey);
    const overflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => {
      window.removeEventListener('keydown', onKey);
      document.body.style.overflow = overflow;
    };
  }, [overlay, index, hasPrev, hasNext, onClose, onIndex]);

  if (!file) return null;
  const kind = previewKind(file.name, file.media_type);
  const download = file.urls?.download ?? fileUrl(file.item, file.version, file.id);

  const body = (
    <div className={`preview ${overlay ? 'preview-overlay' : 'preview-inline'}`} role={overlay ? 'dialog' : undefined} aria-modal={overlay || undefined} aria-label={t('viewer.previewOf', { name: file.name })}>
      <header className="preview-bar">
        <FileIcon name={file.name} mediaType={file.media_type} size="sm" />
        <div className="preview-title">
          <strong title={file.name}>{file.name}</strong>
          <span className="muted small">
            {kindName(kind)} · {bytes(file.size)}
            {files.length > 1 && ` · ${t('viewer.position', { index: index + 1, total: files.length })}`}
          </span>
        </div>
        <span className="spacer" />
        {files.length > 1 && (
          <span className="preview-nav">
            <IconButton icon={ChevronLeft} disabled={!hasPrev} onClick={() => onIndex(index - 1)} label={t('common.previous')} shortcut="←" />
            <IconButton icon={ChevronRight} disabled={!hasNext} onClick={() => onIndex(index + 1)} label={t('common.next')} shortcut="→" />
          </span>
        )}
        {onExpand && (
          <Button size="sm" variant="ghost" icon={Maximize2} onClick={onExpand} title={t('viewer.fullscreen')}>
            <span className="hide-sm">{t('viewer.expand')}</span>
          </Button>
        )}
        <a className="btn btn-sm btn-ghost" href={download} download={file.name}>
          <Download size={16} /> <span className="hide-sm">{t('common.download')}</span>
        </a>
        {overlay && (
          <IconButton icon={X} onClick={onClose} label={t('common.close')} shortcut="Esc" />
        )}
      </header>
      <div className="preview-body">
        <Viewer key={`${file.item}:${file.version}:${file.id}`} file={file} kind={kind} download={download} />
      </div>
    </div>
  );
  return overlay ? (
    <div className="preview-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose!()}>
      {body}
    </div>
  ) : (
    body
  );
}

function Viewer({ file, kind, download }: { file: PreviewFile; kind: PreviewKind; download: string }) {
  const [confirmed, setConfirmed] = useState(false);
  const View = VIEWERS[kind];
  if (!View) return <Fallback file={file} download={download} reason={t('viewer.noPreview')} />;
  if (file.size > previewLimit(kind) && !confirmed)
    return (
      <Fallback file={file} download={download} reason={t('viewer.large', { size: bytes(file.size) })}>
        <Button variant="primary" onClick={() => setConfirmed(true)}>
          {t('viewer.loadPreview')}
        </Button>
      </Fallback>
    );
  const props: ViewerProps = { file, url: download, inline: file.urls?.inline ?? inlineUrl(file.item, file.version, file.id) };
  return (
    <Boundary fallback={(error) => <Fallback file={file} download={download} reason={error.message} />}>
      <Suspense fallback={<Loading label={t('viewer.opening')} />}>
        <View {...props} />
      </Suspense>
    </Boundary>
  );
}

export function Fallback({ file, download, reason, children }: { file: PreviewFile; download: string; reason: string; children?: ReactNode }) {
  return (
    <div className="preview-fallback">
      <FileIcon name={file.name} mediaType={file.media_type} size="lg" />
      <strong>{file.name}</strong>
      <span className="muted">
        {bytes(file.size)}
        {file.media_type && file.media_type !== 'application/octet-stream' && ` · ${file.media_type}`}
      </span>
      {file.sha256 && <code className="muted small hash">SHA-256 {file.sha256}</code>}
      <p className="muted">{reason}</p>
      <div className="row" style={{ justifyContent: 'center' }}>
        {children}
        <a className={`btn ${children ? '' : 'btn-primary'}`} href={download} download={file.name}>
          <Download size={18} /> {t('common.download')}
        </a>
      </div>
    </div>
  );
}

class Boundary extends Component<{ fallback: (e: Error) => ReactNode; children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  render() {
    return this.state.error ? this.props.fallback(this.state.error) : this.props.children;
  }
}
