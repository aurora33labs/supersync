import { t } from '../i18n';
import { useEffect, useMemo, useRef, useState } from 'react';
import * as XLSX from 'xlsx';
import { extension } from '../files';
import { Loading } from './Loading';
import type { ViewerProps } from './types';
import { useFile } from './useFile';

const ROW_HEIGHT = 28;
const OVERSCAN = 20;

export default function SheetViewer({ url, file }: ViewerProps) {
  const { data, progress } = useFile(url);
  const workbook = useMemo(() => {
    if (!data) return null;
    const ext = extension(file.name);
    // CSV/TSV are text; decode as UTF-8 so accents survive (SheetJS would assume a codepage otherwise).
    if (ext === 'csv' || ext === 'tsv') {
      const text = new TextDecoder('utf-8').decode(data).replace(/^﻿/, '');
      return XLSX.read(text, { type: 'string', FS: ext === 'tsv' ? '\t' : undefined, dense: true, raw: false });
    }
    return XLSX.read(data, { type: 'array', dense: true, cellDates: true });
  }, [data, file.name]);
  const [sheet, setSheet] = useState(0);
  if (!workbook) return <Loading {...progress} />;
  const names = workbook.SheetNames;
  const ws = workbook.Sheets[names[Math.min(sheet, names.length - 1)]];
  return (
    <div className="sheet-viewer">
      <Grid key={sheet} ws={ws} />
      {names.length > 1 && (
        <div className="sheet-tabs" role="tablist">
          {names.map((n, i) => (
            <button key={n} role="tab" aria-selected={i === sheet} className={i === sheet ? 'active' : ''} onClick={() => setSheet(i)}>
              {n}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** Virtualised grid with sticky column letters and row numbers. */
function Grid({ ws }: { ws: XLSX.WorkSheet }) {
  const rows = useMemo(
    () => XLSX.utils.sheet_to_json<string[]>(ws, { header: 1, raw: false, defval: '', blankrows: true }),
    [ws],
  );
  const columns = useMemo(() => {
    const count = Math.max(1, ...rows.slice(0, 2000).map((r) => r.length));
    const sample = rows.slice(0, 200);
    return Array.from({ length: Math.min(count, 500) }, (_, c) => {
      const longest = Math.max(3, ...sample.map((r) => String(r[c] ?? '').length));
      return { name: XLSX.utils.encode_col(c), width: Math.min(360, 24 + longest * 7.5) };
    });
  }, [rows]);
  const scroller = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState({ start: 0, end: 60 });
  useEffect(() => {
    const el = scroller.current!;
    const update = () => {
      const start = Math.max(0, Math.floor(el.scrollTop / ROW_HEIGHT) - OVERSCAN);
      setRange({ start, end: start + Math.ceil(el.clientHeight / ROW_HEIGHT) + OVERSCAN * 2 });
    };
    update();
    el.addEventListener('scroll', update, { passive: true });
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => {
      el.removeEventListener('scroll', update);
      ro.disconnect();
    };
  }, []);
  if (!rows.length) return <p className="muted pad-lg">{t('viewer.emptySheet')}</p>;
  const template = `52px ${columns.map((c) => `${c.width}px`).join(' ')}`;
  const visible = rows.slice(range.start, range.end);
  return (
    <div className="sheet-scroll" ref={scroller}>
      <div className="sheet-grid" style={{ gridTemplateColumns: template }}>
        <div className="sheet-head corner" />
        {columns.map((c) => (
          <div key={c.name} className="sheet-head">
            {c.name}
          </div>
        ))}
      </div>
      <div style={{ height: rows.length * ROW_HEIGHT, position: 'relative' }}>
        <div className="sheet-rows" style={{ transform: `translateY(${range.start * ROW_HEIGHT}px)` }}>
          {visible.map((row, i) => (
            <div key={range.start + i} className="sheet-grid sheet-row" style={{ gridTemplateColumns: template, height: ROW_HEIGHT }}>
              <div className="sheet-num">{range.start + i + 1}</div>
              {columns.map((_, c) => {
                const v = row[c] ?? '';
                return (
                  <div key={c} className={`sheet-cell ${/^-?[\d.,%$€\s]+$/.test(v) && v.trim() ? 'num' : ''}`} title={v.length > 40 ? v : undefined}>
                    {v}
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      </div>
      <div className="sheet-status muted small">
        {rows.length.toLocaleString('es')} filas · {columns.length} columnas
      </div>
    </div>
  );
}
