import { Clock, FileArchive, FolderInput, GitCompare, Globe, History, Link2, MoreHorizontal, Pencil, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, api, fileUrl, thumbnailUrl } from './api';
import { Comments } from './Comments';
import { canWrite, useApp } from './context';
import { FileIcon } from './FileIcon';
import { hasThumbnail } from './files';
import { bytes, fullDate, kindLabel, when } from './format';
import { errorText, t, tn } from './i18n';
import { Diff, Later } from './lazy';
import { Markdown } from './Markdown';
import { ShareDialog } from './Share';
import { Preview } from './preview/Preview';
import type { PreviewFile } from './preview/types';
import { Link, navigate, paths, useLocation } from './router';
import { toast } from './store';
import type { HistoryEntry, Project, Revision } from './types';
import { Button, Callout, ConfirmDialog, Dialog, ErrorState, Field, IconButton, LinkButton, Menu, Skeleton } from './ui';
import { StatusPicker, useWorkflow } from './Workflow';
import type { WorkflowStatus } from './types';

export function Detail({ project, itemId }: { project: Project; itemId: string }) {
  const { me } = useApp();
  const { query } = useLocation();
  const requested = Number(query.get('v')) || null;
  const expanded = query.get('file');
  const compareWith = Number(query.get('compare')) || null;
  const [rev, setRev] = useState<Revision | null>(null);
  const [latest, setLatest] = useState<Revision | null>(null);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [base, setBase] = useState<Revision | null>(null);
  const [selected, setSelected] = useState(0);
  const [error, setError] = useState<unknown>(null);
  const [confirmRestore, setConfirmRestore] = useState(false);
  const [compareError, setCompareError] = useState<unknown>(null);
  const [sharing, setSharing] = useState(false);
  const [moving, setMoving] = useState(false);
  const { workflow } = useWorkflow(project.id);
  // Switching versions quickly must not let an older answer replace the newer one.
  const request = useRef(0);

  const load = useCallback(async () => {
    const id = ++request.current;
    setError(null);
    try {
      const current = await api.item(itemId);
      const shown = requested && requested !== current.version ? await api.revision(itemId, requested) : current;
      const entries = await api.history(itemId);
      if (id !== request.current) return;
      setLatest(current);
      setRev(shown);
      setHistory(entries.reverse());
      setSelected(0);
    } catch (e) {
      if (id === request.current) setError(e);
    }
  }, [itemId, requested]);
  useEffect(() => {
    load();
  }, [load]);

  useEffect(() => {
    setBase(null);
    setCompareError(null);
    if (!compareWith || !rev || compareWith === rev.version) return;
    let live = true;
    api.revision(itemId, compareWith).then(
      (r) => live && setBase(r),
      (e) => live && setCompareError(e),
    );
    return () => {
      live = false;
    };
  }, [compareWith, rev, itemId]);

  // Shortcuts: e edit, j/k older/newer version, c compare with the previous one, d download.
  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const setQuery = (next: Record<string, string | null>) => {
    const params = new URLSearchParams(location.search);
    for (const [k, v] of Object.entries(next)) {
      if (v) params.set(k, v);
      else params.delete(k);
    }
    navigate(`${location.pathname}${params.size ? `?${params}` : ''}`, true);
  };

  if (error != null)
    return (
      <div className="page narrow">
        <ErrorState error={error} onRetry={load} />
      </div>
    );
  if (!rev || !latest) return <DetailSkeleton />;

  const isLatest = rev.version === latest.version;
  const writable = canWrite(project);
  const trashed = latest.trashed;
  const files: PreviewFile[] = rev.attachments.map((a) => ({ item: rev.item_id, version: rev.version, id: a.id, name: a.name, size: a.size, media_type: a.media_type, sha256: a.sha256 }));
  const current = Math.min(selected, Math.max(0, files.length - 1));
  const overlayIndex = expanded ? files.findIndex((f) => f.id === expanded) : -1;
  const hasBody = rev.body.trim().length > 0;
  const total = files.reduce((n, f) => n + f.size, 0);

  keys.current = (e: KeyboardEvent) => {
    if (e.metaKey || e.ctrlKey || e.altKey || expanded) return;
    if ((e.target as HTMLElement).closest('input, textarea, select, [contenteditable], [role="dialog"], [role="menu"]')) return;
    const at = history.findIndex((h) => h.version === rev.version);
    const go = (version: number | undefined) => version && navigate(paths.item(project.id, itemId, version === latest.version ? undefined : version), true);
    if (e.key === 'e' && writable && isLatest && !trashed) {
      e.preventDefault();
      navigate(paths.edit(project.id, itemId));
    } else if (e.key === 'j') go(history[at + 1]?.version);
    else if (e.key === 'k') go(history[at - 1]?.version);
    else if (e.key === 'c' && rev.version > 1) setQuery({ compare: compareWith ? null : String(rev.version - 1) });
    else if (e.key === 'd' && files[current]) {
      const a = document.createElement('a');
      a.href = fileUrl(files[current].item, files[current].version, files[current].id);
      a.download = files[current].name;
      a.click();
    }
  };

  async function copyLink() {
    try {
      await navigator.clipboard.writeText(location.origin + paths.item(project.id, itemId));
      toast(t('item.linkCopied'));
    } catch {
      toast(t('common.copyFailed'), 'error');
    }
  }
  async function moveToTrash() {
    try {
      await api.trash(itemId);
      toast(t('item.trashed'), 'ok', {
        label: t('common.undo'),
        run: () =>
          api.untrash(itemId).then(
            () => navigate(paths.item(project.id, itemId)),
            (e) => toast(errorText(e), 'error'),
          ),
      });
      navigate(paths.catalog(project.id));
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  async function restoreVersion() {
    try {
      const result = await api.restore(itemId, rev!.version, latest!.version);
      toast(t('item.restored', { from: rev!.version, version: result.version }));
      navigate(paths.item(project.id, itemId), true);
    } catch (e) {
      // Someone saved meanwhile: show the newer history so the choice can be made again.
      if (e instanceof ApiError && e.status === 409) {
        toast(t('item.restoreConflict'), 'error');
        load();
        return;
      }
      throw e;
    }
  }
  async function changeStatus(to: WorkflowStatus) {
    try {
      await api.setStatus(itemId, to.id);
      const status = { id: to.id, name: to.name, color: to.color, category: to.category, at: new Date().toISOString(), by: me.display_name };
      setLatest((l) => l && { ...l, status });
      toast(t('workflow.changed', { name: to.name }));
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  function downloadZip() {
    const a = document.createElement('a');
    a.href = api.zipUrl(itemId, rev!.version);
    a.click();
  }

  return (
    <div className="page detail-page">
      <div className="detail">
        <div className="detail-main">
          <header className="detail-head">
            <div className="detail-title">
              <h1>{rev.title}</h1>
              <p className="detail-meta">
                {latest.status && <StatusPicker status={latest.status} statuses={workflow?.statuses} onChange={writable && !trashed ? changeStatus : undefined} />}
                <span className={`kind kind-${rev.kind}`}>{kindLabel(rev.kind)}</span>
                <span>v{rev.version}</span>
                <span>{rev.author}</span>
                <span title={fullDate(rev.created_at)}>{when(rev.created_at)}</span>
              </p>
            </div>
            <div className="page-actions">
              {writable && isLatest && (
                <LinkButton to={paths.edit(project.id, itemId)} variant="primary" icon={Pencil}>
                  {t('common.edit')}
                </LinkButton>
              )}
              <Menu
                trigger={<IconButton icon={MoreHorizontal} label={t('common.more')} variant="secondary" />}
                items={[
                  { label: t('item.copyLink'), icon: Link2, onSelect: copyLink },
                  ...(writable && me.scope === 'session' && !trashed ? [{ label: t('share.button'), icon: Globe, onSelect: () => setSharing(true) }] : []),
                  ...(files.length > 1 || (files.length > 0 && hasBody) ? [{ label: t('item.downloadZip'), icon: FileArchive, onSelect: downloadZip }] : []),
                  ...(writable && !trashed ? [{ label: t('move.button'), icon: FolderInput, onSelect: () => setMoving(true) }] : []),
                  ...(rev.version > 1 ? [{ label: t('item.comparePrevious'), icon: GitCompare, onSelect: () => setQuery({ compare: String(rev.version - 1) }) }] : []),
                  ...(writable && !trashed ? ['separator' as const, { label: t('catalog.moveToTrash'), icon: Trash2, danger: true, onSelect: moveToTrash }] : []),
                ]}
              />
            </div>
          </header>

          {trashed && <Callout tone="warning">{t('item.inTrash')}</Callout>}
          {!isLatest && (
            <Callout tone="info">
              <span>
                {t('item.viewingOld', { version: rev.version, latest: latest.version })} <Link to={paths.item(project.id, itemId)}>{t('item.goLatest')}</Link>
              </span>
              {writable && !trashed && (
                <div style={{ marginTop: 8 }}>
                  <Button size="sm" icon={History} onClick={() => setConfirmRestore(true)}>
                    {t('item.restoreThis')}
                  </Button>
                </div>
              )}
            </Callout>
          )}

          {compareError != null && (
            <Callout tone="danger">
              <span className="row-between">
                <span>{errorText(compareError)}</span>
                <Button size="sm" variant="ghost" onClick={() => setQuery({ compare: null })}>
                  {t('common.close')}
                </Button>
              </span>
            </Callout>
          )}
          {base && (
            <Later>
              <Diff before={base.version < rev.version ? base : rev} after={base.version < rev.version ? rev : base} onClose={() => setQuery({ compare: null })} />
            </Later>
          )}

          {files.length > 0 && (
            <>
              <Preview files={files} index={current} onIndex={setSelected} onExpand={() => setQuery({ file: files[current].id })} />
              {files.length > 1 && (
                <ul className="file-strip" aria-label={t('item.files.other', { count: files.length })}>
                  {files.map((f, i) => (
                    <li key={f.id}>
                      <button className={`file-tile ${i === current ? 'active' : ''}`} onClick={() => setSelected(i)} title={f.name} aria-pressed={i === current}>
                        {hasThumbnail(f.name, f.media_type) ? <img src={thumbnailUrl(f.item, f.version, f.id)} alt="" loading="lazy" /> : <FileIcon name={f.name} mediaType={f.media_type} size="md" />}
                        <span className="tile-name">{f.name}</span>
                        <span className="muted xsmall">{bytes(f.size)}</span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </>
          )}

          {hasBody && (
            <section className={`card note-body ${files.length ? '' : 'reading-card'}`}>
              <Markdown text={rev.body} toc={!files.length} />
            </section>
          )}
          {!hasBody && files.length === 0 && <p className="muted">{t('item.emptyBody')}</p>}
        </div>

        <aside className="detail-side">
          <section className="card side-card">
            <h3 className="section-title">{t('item.details')}</h3>
            <dl className="meta">
              <dt>{t('item.version')}</dt>
              <dd>
                v{rev.version}
                {isLatest ? ` · ${t('item.current')}` : ` / ${latest.version}`}
              </dd>
              <dt>{t('item.author')}</dt>
              <dd>{rev.author}</dd>
              <dt>{t('item.date')}</dt>
              <dd>{fullDate(rev.created_at)}</dd>
              {rev.origin && (
                <>
                  <dt>{t('item.origin')}</dt>
                  <dd>{rev.origin === 'web' ? t('item.originWeb') : rev.origin}</dd>
                </>
              )}
              {files.length > 0 && (
                <>
                  <dt>{t('item.filesLabel')}</dt>
                  <dd>
                    {files.length} · {bytes(total)}
                  </dd>
                </>
              )}
            </dl>
            {rev.tags.length > 0 && (
              <div className="tags">
                {rev.tags.map((tag) => (
                  <Link key={tag} className="tag" to={`${paths.catalog(project.id)}?tag=${encodeURIComponent(tag)}`}>
                    {tag}
                  </Link>
                ))}
              </div>
            )}
          </section>

          <section className="card side-card">
            <h3 className="section-title row">
              <Clock size={15} aria-hidden /> {tn('item.versions', history.length)}
            </h3>
            <ol className="versions">
              {history.map((h) => (
                <li key={h.version} className={h.version === rev.version ? 'active' : ''}>
                  <Link to={paths.item(project.id, itemId, h.version === latest.version ? undefined : h.version)} replace>
                    <span className="v">v{h.version}</span>
                    <span className="versions-text">
                      <span>{h.title}</span>
                      <span className="muted xsmall">
                        {h.author} · {when(h.created_at)}
                      </span>
                    </span>
                  </Link>
                  {h.version !== rev.version && (
                    <IconButton size="sm" icon={GitCompare} label={t('item.compareWith', { version: h.version })} onClick={() => setQuery({ compare: String(h.version) })} />
                  )}
                </li>
              ))}
            </ol>
          </section>
          <Comments project={project} itemId={itemId} trashed={trashed} />
        </aside>
      </div>
      {sharing && <ShareDialog item={latest} version={rev.version} onClose={() => setSharing(false)} />}
      {moving && <MoveDialog project={project} itemId={itemId} title={rev.title} onClose={() => setMoving(false)} />}

      {overlayIndex >= 0 && <Preview files={files} index={overlayIndex} onIndex={(i) => setQuery({ file: files[i].id })} onClose={() => setQuery({ file: null })} />}
      {confirmRestore && (
        <ConfirmDialog
          danger={false}
          title={t('item.restoreTitle', { version: rev.version })}
          description={t('item.restoreHint', { version: rev.version })}
          confirmLabel={t('item.restoreThis')}
          onConfirm={restoreVersion}
          onClose={() => setConfirmRestore(false)}
        />
      )}
    </div>
  );
}

function DetailSkeleton() {
  return (
    <div className="page detail-page" aria-busy="true">
      <div className="detail">
        <div className="detail-main">
          <Skeleton width="40%" height={28} />
          <Skeleton width="25%" height={12} />
          <Skeleton height="56vh" style={{ borderRadius: 12 }} />
        </div>
        <aside className="detail-side">
          <Skeleton height={220} style={{ borderRadius: 12 }} />
        </aside>
      </div>
    </div>
  );
}

/** Moves the publication, with its history and files, to another project the person can write to. */
function MoveDialog({ project, itemId, title, onClose }: { project: Project; itemId: string; title: string; onClose: () => void }) {
  const { projects, reloadProjects } = useApp();
  const targets = (projects ?? []).filter((p) => p.id !== project.id && canWrite(p));
  const [target, setTarget] = useState(targets[0]?.id ?? '');
  const [busy, setBusy] = useState(false);
  async function move() {
    setBusy(true);
    try {
      await api.moveItem(itemId, target);
      await reloadProjects();
      toast(t('move.done', { project: targets.find((p) => p.id === target)?.name ?? '' }));
      navigate(paths.item(target, itemId));
    } catch (e) {
      toast(errorText(e), 'error');
      setBusy(false);
    }
  }
  return (
    <Dialog
      title={t('move.title', { title })}
      description={t('move.hint')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" loading={busy} disabled={!target} onClick={move}>
            {t('move.confirm')}
          </Button>
        </>
      }
    >
      {targets.length === 0 ? (
        <p className="muted">{t('move.nowhere')}</p>
      ) : (
        <Field label={t('move.to')}>
          {(id) => (
            <select id={id} className="select" value={target} onChange={(e) => setTarget(e.target.value)}>
              {targets.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          )}
        </Field>
      )}
    </Dialog>
  );
}
