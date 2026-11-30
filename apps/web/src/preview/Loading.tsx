import { t } from '../i18n';
import { bytes } from '../format';

export function Loading({ done, total, label = t('viewer.loading') }: { done?: number; total?: number; label?: string }) {
  const pct = total ? Math.min(100, Math.round(((done ?? 0) / total) * 100)) : null;
  return (
    <div className="viewer-loading">
      <div className="spinner" />
      <span>{label}</span>
      {pct !== null && (
        <>
          <progress value={pct} max={100} />
          <span className="muted small">
            {t('viewer.progress', { done: bytes(done ?? 0), total: bytes(total!) })}
          </span>
        </>
      )}
    </div>
  );
}
