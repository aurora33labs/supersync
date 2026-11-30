import { t } from '../i18n';
import { useEffect, useRef, useState } from 'react';
import { extension } from '../files';
import { Loading } from './Loading';
import type { ViewerProps } from './types';
import { useFile } from './useFile';

export default function ImageViewer(props: ViewerProps) {
  // SVG is never served inline (it can carry scripts); as an <img> from a blob it renders but cannot run.
  return extension(props.file.name) === 'svg' || props.file.media_type === 'image/svg+xml' ? <SvgImage {...props} /> : <ZoomImage src={props.inline} alt={props.file.name} />;
}

function SvgImage({ url, file }: ViewerProps) {
  const { data, progress } = useFile(url);
  const [src, setSrc] = useState('');
  useEffect(() => {
    if (!data) return;
    const u = URL.createObjectURL(new Blob([data], { type: 'image/svg+xml' }));
    setSrc(u);
    return () => URL.revokeObjectURL(u);
  }, [data]);
  if (!src) return <Loading {...progress} />;
  return <ZoomImage src={src} alt={file.name} />;
}

/** Pan and zoom: wheel or pinch to zoom around the pointer, drag to pan, double click to toggle fit/100%. */
function ZoomImage({ src, alt }: { src: string; alt: string }) {
  const box = useRef<HTMLDivElement>(null);
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(null);
  const [view, setView] = useState({ scale: 1, x: 0, y: 0 });
  const [error, setError] = useState(false);
  const pointers = useRef(new Map<number, { x: number; y: number }>());
  const pinch = useRef<{ dist: number; scale: number } | null>(null);

  const fit = () => {
    if (!natural || !box.current) return;
    const { clientWidth: w, clientHeight: h } = box.current;
    const scale = Math.min(1, (w - 32) / natural.w, (h - 32) / natural.h);
    setView({ scale, x: (w - natural.w * scale) / 2, y: (h - natural.h * scale) / 2 });
  };
  const zoomAt = (factor: number, cx?: number, cy?: number) =>
    setView((v) => {
      const rect = box.current!.getBoundingClientRect();
      const px = cx ?? rect.width / 2;
      const py = cy ?? rect.height / 2;
      const scale = Math.min(32, Math.max(0.02, v.scale * factor));
      const k = scale / v.scale;
      return { scale, x: px - (px - v.x) * k, y: py - (py - v.y) * k };
    });
  const actual = () => {
    if (!natural || !box.current) return;
    const { clientWidth: w, clientHeight: h } = box.current;
    setView({ scale: 1, x: (w - natural.w) / 2, y: (h - natural.h) / 2 });
  };

  useEffect(fit, [natural]);
  useEffect(() => {
    const el = box.current!;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      zoomAt(Math.exp(-e.deltaY * 0.0015), e.clientX - rect.left, e.clientY - rect.top);
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    const ro = new ResizeObserver(() => fit());
    ro.observe(el);
    return () => {
      el.removeEventListener('wheel', onWheel);
      ro.disconnect();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [natural]);

  if (error) throw new Error(t('viewer.imageFailed'));
  return (
    <div className="image-viewer">
      <div
        ref={box}
        className="image-stage checker"
        onDoubleClick={() => (view.scale === 1 ? fit() : actual())}
        onPointerDown={(e) => {
          (e.target as Element).setPointerCapture?.(e.pointerId);
          pointers.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
        }}
        onPointerMove={(e) => {
          const prev = pointers.current.get(e.pointerId);
          if (!prev) return;
          pointers.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
          const pts = [...pointers.current.values()];
          if (pts.length === 2) {
            const dist = Math.hypot(pts[0].x - pts[1].x, pts[0].y - pts[1].y);
            pinch.current ??= { dist, scale: view.scale };
            const rect = box.current!.getBoundingClientRect();
            zoomAt(pinch.current.scale * (dist / pinch.current.dist) / view.scale, (pts[0].x + pts[1].x) / 2 - rect.left, (pts[0].y + pts[1].y) / 2 - rect.top);
          } else {
            setView((v) => ({ ...v, x: v.x + e.clientX - prev.x, y: v.y + e.clientY - prev.y }));
          }
        }}
        onPointerUp={(e) => {
          pointers.current.delete(e.pointerId);
          if (pointers.current.size < 2) pinch.current = null;
        }}
        onPointerCancel={(e) => pointers.current.delete(e.pointerId)}
      >
        <img
          src={src}
          alt={alt}
          draggable={false}
          onLoad={(e) => setNatural({ w: e.currentTarget.naturalWidth || 800, h: e.currentTarget.naturalHeight || 600 })}
          onError={() => setError(true)}
          style={{
            width: natural ? natural.w : undefined,
            transform: `translate(${view.x}px, ${view.y}px) scale(${view.scale})`,
            visibility: natural ? 'visible' : 'hidden',
          }}
        />
        {!natural && <Loading />}
      </div>
      <div className="viewer-toolbar floating">
        <button onClick={() => zoomAt(1 / 1.25)} title={t('viewer.zoomOut')}>−</button>
        <span className="zoom-value">{Math.round(view.scale * 100)}%</span>
        <button onClick={() => zoomAt(1.25)} title={t('viewer.zoomIn')}>+</button>
        <button onClick={fit}>{t('viewer.fit')}</button>
        <button onClick={actual}>100%</button>
        {natural && (
          <span className="muted small">
            {natural.w}×{natural.h}
          </span>
        )}
      </div>
    </div>
  );
}
