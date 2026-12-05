import { Activity as ActivityIcon, ArchiveRestore, Bot, FileArchive, LayoutGrid, List, MoreHorizontal, Plus, RefreshCw, Search, Settings2, SlidersHorizontal, Sparkles, Star, Tags, Trash2, Upload, Users, X } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api } from './api';
import { canWrite, useApp } from './context';
import { errorText, t, tn } from './i18n';
import { ItemGrid, ItemTable, SkeletonGrid, type Sort } from './ItemViews';
import { Preview } from './preview/Preview';
import type { PreviewFile } from './preview/types';
import { navigate, paths, useLocation } from './router';
import { mergeFirstPage, settleAll } from './paging';
import { handoff, pinned, prefs, toast, togglePin } from './store';
import type { ItemSummary, Member, Project } from './types';
import { Button, ConfirmDialog, Dialog, EmptyState, ErrorState, Field, IconButton, LinkButton, Menu, PageHeader, Segmented, TagInput } from './ui';
import { AutoWorkflowNotice, BulkStatusMenu, StatusFilter, useWorkflow } from './Workflow';

const REFRESH_MS = 30_000;
type View = 'grid' | 'list';
const KINDS = ['', 'file', 'note', 'artifact', 'paste'] as const;

export function Catalog({ project }: { project: Project }) {
  const { query } = useLocation();
  const q = query.get('q') ?? '';
  const kind = query.get('kind') ?? '';
  const tag = query.get('tag') ?? '';
  const author = query.get('author') ?? '';
  const from = query.get('from') ?? '';
  const to = query.get('to') ?? '';
  const status = query.get('status') ?? '';
  const stage = query.get('stage') ?? '';
  const { workflow, reload: reloadWorkflow } = useWorkflow(project.id);
  const statuses = workflow?.statuses ?? [];
  const [showFilters, setShowFilters] = useState(!!(author || from || to));
  const [members, setMembers] = useState<Member[]>([]);
  useEffect(() => {
    if (showFilters && !members.length) api.members(project.id).then(setMembers, () => {});
  }, [showFilters, members.length, project.id]);
  const trash = query.get('trash') === '1';
  const sortKey = (['title', 'updated', 'size'] as const).find((k) => k === query.get('sort'));
  const sort: Sort = sortKey ? { key: sortKey, dir: query.get('dir') === 'asc' ? 'asc' : 'desc' } : { key: 'created', dir: 'desc' };
  const previewItem = query.get('preview');
  const [view, setViewState] = useState<View>(() => ((query.get('view') ?? prefs.get('view')) === 'list' ? 'list' : 'grid'));
  const [search, setSearch] = useState(q);
  const [items, setItems] = useState<ItemSummary[] | null>(null);
  const [cursor, setCursor] = useState<number | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [purging, setPurging] = useState<ItemSummary[] | null>(null);
  const [tagging, setTagging] = useState<ItemSummary[] | null>(null);
  const searchBox = useRef<HTMLInputElement>(null);
  const sentinel = useRef<HTMLDivElement>(null);
  const pins = pinned.use();
  const writable = canWrite(project);
  const isPinned = pins.includes(project.id);

  const setView = (v: View) => {
    setViewState(v);
    prefs.set('view', v);
  };

  const setParams = useCallback(
    (next: Record<string, string | null>) => {
      const params = new URLSearchParams(location.search);
      for (const [k, v] of Object.entries(next)) {
        if (v) params.set(k, v);
        else params.delete(k);
      }
      navigate(paths.catalog(project.id) + (params.size ? `?${params}` : ''), true);
    },
    [project.id],
  );

  // Each listing gets a number; answers to an older search or filter are ignored.
  const request = useRef(0);
  const listing = `${project.id}|${q}|${kind}|${tag}|${author}|${from}|${to}|${status}|${stage}|${trash}|${sort.key}|${sort.dir}`;
  // "To" is inclusive for people: everything saved that day too.
  const toExclusive = to ? new Date(new Date(to).getTime() + 86400000).toISOString().slice(0, 10) : '';
  const filters = useMemo(
    () => ({ q, kind, tag, author, from, to: toExclusive, status, stage, trash, ...(sort.key === 'created' ? {} : { sort: sort.key, dir: sort.dir }) }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [listing],
  );
  const shown = useRef(listing);
  shown.current = listing;
  const itemsRef = useRef<ItemSummary[] | null>(null);
  itemsRef.current = items;
  const cursorRef = useRef<number | null>(null);
  cursorRef.current = cursor;

  /** Loads the first page; with `merge`, keeps the pages already loaded below it. */
  const refresh = useCallback(
    async (merge = false) => {
      const id = ++request.current;
      try {
        const page = await api.items(project.id, { ...filters, limit: 60 });
        if (id !== request.current) return;
        const next = merge && itemsRef.current ? mergeFirstPage(itemsRef.current, cursorRef.current, page) : { items: page.items, cursor: page.next_cursor };
        setItems(next.items);
        setCursor(next.cursor);
        setError(null);
        if (merge) reloadWorkflow();
      } catch (e) {
        if (id === request.current) setError(e);
      }
    },
    [project.id, filters, reloadWorkflow],
  );

  useEffect(() => {
    setItems(null);
    setCursor(null);
    setSelected(new Set());
    refresh();
    const tick = () => document.visibilityState === 'visible' && refresh(true);
    const timer = setInterval(tick, REFRESH_MS);
    document.addEventListener('visibilitychange', tick);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', tick);
    };
  }, [refresh]);
  useEffect(() => setSearch(q), [q]);

  // Search as you type, without flooding the server.
  useEffect(() => {
    if (search.trim() === q) return;
    const timer = setTimeout(() => setParams({ q: search.trim() || null }), 250);
    return () => clearTimeout(timer);
  }, [search, q, setParams]);

  const more = useCallback(async () => {
    if (cursor === null || loadingMore) return;
    const started = listing;
    setLoadingMore(true);
    try {
      const page = await api.items(project.id, { ...filters, cursor });
      if (shown.current !== started) return;
      setItems((prev) => [...(prev ?? []), ...page.items.filter((i) => !prev?.some((p) => p.id === i.id))]);
      setCursor(page.next_cursor);
    } catch (e) {
      if (shown.current === started) setError(e);
    } finally {
      setLoadingMore(false);
    }
  }, [cursor, loadingMore, listing, project.id, filters]);

  // Infinite scroll: load the next page when the end of the list comes into view.
  useEffect(() => {
    const el = sentinel.current;
    if (!el || cursor === null) return;
    const io = new IntersectionObserver(([e]) => e.isIntersecting && more(), { rootMargin: '400px' });
    io.observe(el);
    return () => io.disconnect();
  }, [cursor, more]);

  // Shortcuts: "/" search, "n" new, "g" grid, "l" list.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || previewItem) return;
      if ((e.target as HTMLElement).closest('input, textarea, select, [contenteditable], [role="dialog"], [role="menu"]')) return;
      // preventDefault keeps the key from also landing in the field that gets focus next.
      if (e.key === '/') {
        e.preventDefault();
        searchBox.current?.focus();
      } else if (e.key === 'g') setView('grid');
      else if (e.key === 'l') setView('list');
      else if (e.key === 'n' && writable && !trash) {
        e.preventDefault();
        navigate(paths.create(project.id));
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [previewItem, writable, trash, project.id]);

  const sorted = items;
  const setSort = (next: Sort) => setParams(next.key === 'created' ? { sort: null, dir: null } : { sort: next.key, dir: next.dir });

  const dropFiles = (files: File[]) => {
    if (!writable) return toast(t('catalog.noPermission'), 'error');
    handoff.put(files);
    navigate(paths.create(project.id));
  };

  const chosen = items?.filter((i) => selected.has(i.id)) ?? [];

  /** Toast for a bulk action: how many worked, and why the rest did not. */
  function report(result: { done: unknown[]; failed: unknown[]; error: unknown }, key: 'catalog.trashed' | 'catalog.restored' | 'catalog.purged', action?: { label: string; run: () => void }) {
    if (result.done.length) toast(tn(key, result.done.length), 'ok', action);
    if (result.failed.length) toast(`${tn('catalog.failed', result.failed.length)} ${errorText(result.error)}`, 'error');
  }
  async function trashItems(list: ItemSummary[]) {
    const result = await settleAll(list, (i) => api.trash(i.id));
    setSelected(new Set());
    await refresh(true);
    report(result, 'catalog.trashed', {
      label: t('common.undo'),
      run: async () => {
        const undone = await settleAll(result.done, (i) => api.untrash(i.id));
        if (undone.failed.length) toast(`${tn('catalog.failed', undone.failed.length)} ${errorText(undone.error)}`, 'error');
        refresh(true);
      },
    });
  }
  async function restoreItems(list: ItemSummary[]) {
    const result = await settleAll(list, (i) => api.untrash(i.id));
    setSelected(new Set());
    report(result, 'catalog.restored');
    refresh(true);
  }
  async function purgeItems(list: ItemSummary[]) {
    const result = await settleAll(list, (i) => api.purge(i.id));
    setSelected(new Set());
    report(result, 'catalog.purged');
    refresh(true);
  }

  const count = items ? (cursor !== null ? t('catalog.countMore', { count: items.length }) : tn('catalog.count', items.length)) : ' ';
  const filtered = !!(q || kind || tag || author || from || to || status || stage);

  return (
    <div
      className={`page catalog ${dragging ? 'dragging' : ''}`}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes('Files') && !trash) {
          e.preventDefault();
          setDragging(true);
        }
      }}
      onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node) && setDragging(false)}
      onDrop={(e) => {
        e.preventDefault();
        setDragging(false);
        if (e.dataTransfer.files.length && !trash) dropFiles(Array.from(e.dataTransfer.files));
      }}
    >
      <PageHeader
        title={trash ? t('catalog.trashTitle', { name: project.name }) : project.name}
        description={trash ? t('catalog.trashHint') : count}
        actions={
          <>
            {trash ? (
              <Button icon={X} onClick={() => setParams({ trash: null })}>
                {t('catalog.closeTrash')}
              </Button>
            ) : (
              <>
                <LinkButton to={paths.members(project.id)} variant="ghost" icon={Users} className="hide-sm">
                  {t('nav.members')}
                </LinkButton>
                <LinkButton to={paths.activity(project.id)} variant="ghost" icon={ActivityIcon} className="hide-sm">
                  {t('nav.activity')}
                </LinkButton>
                <Menu
                  trigger={<IconButton icon={MoreHorizontal} label={t('common.more')} variant="secondary" />}
                  items={[
                    { label: t('nav.members'), icon: Users, to: paths.members(project.id) },
                    { label: t('nav.activity'), icon: ActivityIcon, to: paths.activity(project.id) },
                    { label: t('nav.projectSettings'), icon: Settings2, to: paths.projectSettings(project.id) },
                    'separator',
                    { label: isPinned ? t('project.unpin') : t('project.pin'), icon: Star, onSelect: () => togglePin(project.id) },
                    { label: t('catalog.openTrash'), icon: Trash2, onSelect: () => setParams({ trash: '1', kind: null, status: null, stage: null }) },
                    ...(writable ? [{ label: t('cleanup.title'), icon: Sparkles, to: paths.cleanup(project.id) }] : []),
                  ]}
                />
                {writable && (
                  <LinkButton to={paths.create(project.id)} variant="primary" icon={Plus}>
                    {t('catalog.publish')}
                  </LinkButton>
                )}
              </>
            )}
          </>
        }
      />

      <div className="catalog-toolbar">
        <div className="input-group catalog-search">
          <Search size={18} aria-hidden />
          <input ref={searchBox} className="input" type="search" aria-label={t('catalog.search')} placeholder={t('catalog.search')} value={search} onChange={(e) => setSearch(e.target.value)} />
          {!search && (
            <span className="input-suffix">
              <kbd className="kbd">/</kbd>
            </span>
          )}
        </div>
        {tag && (
          <button className="chip tag-filter" aria-label={t('catalog.removeTagFilter', { tag })} onClick={() => setParams({ tag: null })}>
            #{tag} <X size={14} aria-hidden />
          </button>
        )}
        {!trash && (
          <div className="chips" role="radiogroup" aria-label={t('catalog.kind')}>
            {KINDS.map((value) => (
              <button key={value} role="radio" aria-checked={kind === value} className="chip" onClick={() => setParams({ kind: value || null })}>
                {value ? t(`kind.${value}.plural`) : t('catalog.all')}
              </button>
            ))}
          </div>
        )}
        <span className="spacer" />
        <Button variant={showFilters || author || from || to ? 'secondary' : 'ghost'} icon={SlidersHorizontal} aria-label={t('catalog.filters')} aria-expanded={showFilters} onClick={() => setShowFilters(!showFilters)}>
          <span className="hide-sm">{t('catalog.filters')}</span>
        </Button>
        <IconButton icon={RefreshCw} label={t('catalog.refresh')} onClick={() => refresh()} />
        <Segmented
          label={t('catalog.view')}
          value={view}
          onChange={setView}
          options={[
            { value: 'grid', label: <span className="hide-sm">{t('catalog.grid')}</span>, icon: LayoutGrid, title: `${t('catalog.grid')} (g)` },
            { value: 'list', label: <span className="hide-sm">{t('catalog.list')}</span>, icon: List, title: `${t('catalog.list')} (l)` },
          ]}
        />
      </div>

      {!trash && workflow && <AutoWorkflowNotice project={project} workflow={workflow} onDone={reloadWorkflow} />}
      {!trash && statuses.length > 0 && workflow && <StatusFilter workflow={workflow} status={status} stage={stage} onChange={setParams} />}
      {showFilters && (
        <div className="catalog-filters" role="group" aria-label={t('catalog.filters')}>
          <Field label={t('catalog.colAuthor')}>
            {(id) => (
              <select id={id} className="select" value={author} onChange={(e) => setParams({ author: e.target.value || null })}>
                <option value="">{t('catalog.anyone')}</option>
                {members.map((m) => (
                  <option key={m.id} value={m.username}>
                    {m.display_name}
                  </option>
                ))}
              </select>
            )}
          </Field>
          <Field label={t('catalog.updatedFrom')}>
            {(id) => <input id={id} className="input" type="date" value={from} max={to || undefined} onChange={(e) => setParams({ from: e.target.value || null })} />}
          </Field>
          <Field label={t('catalog.updatedTo')}>
            {(id) => <input id={id} className="input" type="date" value={to} min={from || undefined} onChange={(e) => setParams({ to: e.target.value || null })} />}
          </Field>
          {(author || from || to) && (
            <Button variant="ghost" onClick={() => setParams({ author: null, from: null, to: null })}>
              {t('common.clear')}
            </Button>
          )}
        </div>
      )}
      {chosen.length > 0 && (
        <div className="bulk-bar" role="region" aria-label={t('catalog.selection')}>
          <strong>{tn('catalog.selected', chosen.length)}</strong>
          <span className="spacer" />
          {trash ? (
            <>
              <Button size="sm" icon={ArchiveRestore} onClick={() => restoreItems(chosen)}>
                {t('catalog.restore')}
              </Button>
              {project.role === 'owner' && (
                <Button size="sm" variant="danger" icon={Trash2} onClick={() => setPurging(chosen)}>
                  {t('catalog.purge')}
                </Button>
              )}
            </>
          ) : (
            <>
              <a className="btn btn-sm" href={api.projectZipUrl(project.id, chosen.map((i) => i.id))}>
                <FileArchive size={16} aria-hidden /> {t('catalog.zip')}
              </a>
              {writable && statuses.length > 0 && (
                <BulkStatusMenu
                  project={project.id}
                  statuses={statuses}
                  items={chosen.map((i) => i.id)}
                  onDone={() => {
                    setSelected(new Set());
                    refresh(true);
                  }}
                />
              )}
              {writable && (
                <Button size="sm" icon={Tags} onClick={() => setTagging(chosen)}>
                  {t('catalog.tags')}
                </Button>
              )}
              {writable && (
                <Button size="sm" variant="danger-ghost" icon={Trash2} onClick={() => trashItems(chosen)}>
                  {t('catalog.moveToTrash')}
                </Button>
              )}
            </>
          )}
          <Button size="sm" variant="ghost" onClick={() => setSelected(new Set())}>
            {t('common.clear')}
          </Button>
        </div>
      )}

      {error != null && <ErrorState error={error} onRetry={() => refresh()} />}
      {items === null && error == null && <SkeletonGrid view={view} />}
      {items?.length === 0 &&
        (trash ? (
          <EmptyState icon={Trash2} title={t('catalog.trashEmpty')}>
            {t('catalog.trashEmptyHint')}
          </EmptyState>
        ) : filtered ? (
          <EmptyState icon={Search} title={t('catalog.noMatches')} actions={<Button onClick={() => (setSearch(''), setParams({ q: null, kind: null, tag: null, author: null, from: null, to: null, status: null, stage: null }))}>{t('catalog.clearFilters')}</Button>}>
            {t('catalog.noMatchesHint')}
          </EmptyState>
        ) : (
          <EmptyState
            icon={Upload}
            title={t('catalog.empty')}
            actions={
              writable && (
                <>
                  <LinkButton to={paths.create(project.id)} variant="primary" icon={Plus}>
                    {t('catalog.publishFirst')}
                  </LinkButton>
                  <LinkButton to={`${paths.settings}?tab=agents`} icon={Bot}>
                    {t('catalog.connectAgent')}
                  </LinkButton>
                </>
              )
            }
          >
            {writable ? t('catalog.emptyHint') : t('catalog.emptyReader')}
          </EmptyState>
        ))}
      {sorted && sorted.length > 0 &&
        (view === 'grid' ? (
          <ItemGrid project={project.id} items={sorted} onPreview={(i) => setParams({ preview: i.id })} selected={selected} onSelect={writable || trash ? setSelected : undefined} />
        ) : (
          <ItemTable
            project={project.id}
            items={sorted}
            onPreview={(i) => setParams({ preview: i.id })}
            sort={sort}
            onSort={setSort}
            selected={selected}
            onSelect={writable || trash ? setSelected : undefined}
            trash={trash}
            onRestore={(i) => restoreItems([i])}
            onTrash={writable && !trash ? (i) => trashItems([i]) : undefined}
          />
        ))}
      <div ref={sentinel} className="sentinel">
        {loadingMore && <span className="spinner" />}
      </div>
      {dragging && (
        <div className="drop-overlay">
          <Upload size={36} />
          <strong>{t('catalog.dropToPublish', { name: project.name })}</strong>
        </div>
      )}
      {previewItem && <QuickPreview itemId={previewItem} onClose={() => setParams({ preview: null, file: null })} />}
      {tagging && (
        <TagsDialog
          project={project.id}
          items={tagging}
          onDone={() => {
            setTagging(null);
            setSelected(new Set());
            refresh(true);
          }}
          onClose={() => setTagging(null)}
        />
      )}
      {purging && (
        <ConfirmDialog
          title={tn('catalog.purgeTitle', purging.length)}
          description={t('catalog.purgeHint')}
          confirmLabel={t('catalog.purge')}
          confirmText={t('catalog.purgeWord')}
          onConfirm={() => purgeItems(purging)}
          onClose={() => setPurging(null)}
        />
      )}
    </div>
  );
}

/** Opens an item's files in the overlay viewer without leaving the catalog. */
function QuickPreview({ itemId, onClose }: { itemId: string; onClose: () => void }) {
  const { query } = useLocation();
  const [files, setFiles] = useState<PreviewFile[] | null>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    api.item(itemId).then(
      (r) => {
        if (!r.attachments.length) return close.current();
        setFiles(r.attachments.map((a) => ({ item: r.item_id, version: r.version, id: a.id, name: a.name, size: a.size, media_type: a.media_type, sha256: a.sha256 })));
      },
      (e) => {
        toast(errorText(e), 'error');
        close.current();
      },
    );
  }, [itemId]);
  const { me } = useApp();
  if (!files || !me) return null;
  const index = Math.max(0, files.findIndex((f) => f.id === query.get('file')));
  return (
    <Preview
      files={files}
      index={index}
      onClose={onClose}
      onIndex={(i) => {
        const params = new URLSearchParams(location.search);
        params.set('file', files[i].id);
        navigate(`${location.pathname}?${params}`, true);
      }}
    />
  );
}

/** Adds and removes tags on the selected publications (each one that changes gets a new version). */
function TagsDialog({ project, items, onDone, onClose }: { project: string; items: ItemSummary[]; onDone: () => void; onClose: () => void }) {
  const [add, setAdd] = useState<string[]>([]);
  const [remove, setRemove] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const existing = [...new Set(items.flatMap((i) => i.tags))].sort();
  async function apply() {
    setBusy(true);
    try {
      const r = await api.retag(project, items.map((i) => i.id), add, remove);
      toast(tn('catalog.retagged', r.changed));
      onDone();
    } catch (e) {
      toast(errorText(e), 'error');
      setBusy(false);
    }
  }
  return (
    <Dialog
      title={tn('catalog.tagsTitle', items.length)}
      description={t('catalog.tagsHint')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" loading={busy} disabled={!add.length && !remove.length} onClick={apply}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <div className="form">
        <Field label={t('catalog.tagsAdd')}>{(id) => <TagInput id={id} value={add} onChange={setAdd} placeholder={t('composer.tagsPlaceholder')} />}</Field>
        {existing.length > 0 && (
          <Field label={t('catalog.tagsRemove')}>
            {() => (
              <div className="chips" role="group" aria-label={t('catalog.tagsRemove')}>
                {existing.map((tag) => (
                  <button key={tag} type="button" className="chip" aria-pressed={remove.includes(tag)} onClick={() => setRemove(remove.includes(tag) ? remove.filter((x) => x !== tag) : [...remove, tag])}>
                    {tag}
                  </button>
                ))}
              </div>
            )}
          </Field>
        )}
      </div>
    </Dialog>
  );
}
