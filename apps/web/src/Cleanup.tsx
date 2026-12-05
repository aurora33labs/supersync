import { Copy, EyeOff, Hourglass, Sparkles, Trash2, XCircle, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { bytes, fromSeconds } from './format';
import { errorText, t, tn } from './i18n';
import { Link, paths } from './router';
import { toast } from './store';
import type { CleanupSuggestion, CleanupSuggestions, Project } from './types';
import { Button, ConfirmDialog, EmptyState, ErrorState, PageHeader, Skeleton } from './ui';

const REASONS: Record<CleanupSuggestion['reason'], LucideIcon> = { discarded: XCircle, duplicate: Copy, idle: Hourglass, trashed: Trash2 };

/** What the server suggests to free space. Nothing happens until someone chooses it here. */
export function Cleanup({ project }: { project: Project }) {
  const [data, setData] = useState<CleanupSuggestions | null>(null);
  const [error, setError] = useState<unknown>(null);
  const load = useCallback(() => {
    setError(null);
    api.cleanup(project.id).then(setData, setError);
  }, [project.id]);
  useEffect(() => {
    load();
  }, [load]);
  const owner = project.role === 'owner';
  return (
    <div className="page narrow">
      <PageHeader back={{ to: paths.catalog(project.id), label: project.name }} title={t('cleanup.title')} description={t('cleanup.description')} />
      {error != null ? (
        <ErrorState error={error} onRetry={load} />
      ) : data === null ? (
        <Skeleton height={160} />
      ) : data.to_trash.length === 0 && data.to_purge.length === 0 ? (
        <EmptyState icon={Sparkles} title={t('cleanup.emptyTitle')}>
          {t('cleanup.emptyHint')}
        </EmptyState>
      ) : (
        <div className="stack-lg">
          {data.to_trash.length > 0 && <Group project={project} kind="trash" list={data.to_trash} onChange={load} />}
          {data.to_purge.length > 0 && <Group project={project} kind="purge" list={data.to_purge} onChange={load} canAct={owner} />}
        </div>
      )}
    </div>
  );
}

function Group({ project, kind, list, onChange, canAct = true }: { project: Project; kind: 'trash' | 'purge'; list: CleanupSuggestion[]; onChange: () => void; canAct?: boolean }) {
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => setSelected(new Set()), [list]);
  const chosen = list.filter((s) => selected.has(s.item_id));
  const total = chosen.reduce((n, s) => n + s.bytes, 0);
  const toggle = (id: string) => {
    const next = new Set(selected);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setSelected(next);
  };
  async function act() {
    setBusy(true);
    let done = 0;
    try {
      for (const s of chosen) {
        await (kind === 'trash' ? api.trash(s.item_id) : api.purge(s.item_id));
        done++;
      }
      toast(tn(kind === 'trash' ? 'cleanup.trashed' : 'cleanup.purged', done));
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
      onChange();
    }
  }
  async function dismiss(s: CleanupSuggestion) {
    try {
      await api.dismissCleanup(project.id, s.item_id, kind);
      onChange();
    } catch (err) {
      toast(errorText(err), 'error');
    }
  }
  const heading = `cleanup-${kind}`;
  return (
    <section className="card" aria-labelledby={heading}>
      <div className="card-header">
        <div>
          <h2 id={heading}>
            {kind === 'trash' ? <Trash2 size={18} /> : <XCircle size={18} />} {t(kind === 'trash' ? 'cleanup.toTrash' : 'cleanup.toPurge')}
          </h2>
          <p className="muted small">{t(kind === 'trash' ? 'cleanup.toTrashHint' : canAct ? 'cleanup.toPurgeHint' : 'cleanup.toPurgeOwner')}</p>
        </div>
      </div>
      <ul className="list cleanup-list">
        {list.map((s) => {
          const Icon = REASONS[s.reason];
          return (
            <li key={s.item_id} className="list-row">
              {canAct && <input type="checkbox" aria-label={t('catalog.selectItem', { name: s.title })} checked={selected.has(s.item_id)} onChange={() => toggle(s.item_id)} />}
              <Icon size={18} className="muted" aria-hidden />
              <div className="list-row-main">
                {kind === 'trash' ? (
                  <Link to={paths.item(project.id, s.item_id)}>
                    <strong>{s.title}</strong>
                  </Link>
                ) : (
                  <strong>{s.title}</strong>
                )}
                <span>
                  {t(`cleanup.reason.${s.reason}` as const, { detail: s.detail ?? '', date: fromSeconds(s.since) })}
                  {s.bytes > 0 && ` · ${bytes(s.bytes)}`}
                </span>
              </div>
              <Button size="sm" variant="ghost" icon={EyeOff} onClick={() => dismiss(s)}>
                {t('cleanup.dismiss')}
              </Button>
            </li>
          );
        })}
      </ul>
      {canAct && (
        <div className="card-footer">
          <Button size="sm" variant="ghost" onClick={() => setSelected(selected.size === list.length ? new Set() : new Set(list.map((s) => s.item_id)))}>
            {selected.size === list.length ? t('cleanup.selectNone') : t('cleanup.selectAll')}
          </Button>
          <Button variant={kind === 'purge' ? 'danger' : 'primary'} loading={busy} disabled={chosen.length === 0} onClick={() => (kind === 'purge' ? setConfirming(true) : act())}>
            {chosen.length ? tn(kind === 'trash' ? 'cleanup.moveToTrash' : 'cleanup.deleteForGood', chosen.length) : t(kind === 'trash' ? 'cleanup.moveNone' : 'cleanup.deleteNone')}
          </Button>
        </div>
      )}
      {confirming && (
        <ConfirmDialog
          title={tn('cleanup.confirmTitle', chosen.length)}
          description={t('cleanup.confirmHint', { size: bytes(total) })}
          confirmLabel={tn('cleanup.deleteForGood', chosen.length)}
          confirmText={t('catalog.purgeWord')}
          onConfirm={act}
          onClose={() => setConfirming(false)}
        />
      )}
    </section>
  );
}
