import { ArchiveRestore, ArrowDown, ArrowUp, Download, Eye, Layers, StickyNote, Trash2 } from 'lucide-react';
import { fileUrl, thumbnailUrl } from './api';
import { FileIcon } from './FileIcon';
import { hasThumbnail } from './files';
import { bytes, kindLabel, when, fullDate } from './format';
import { t, tn } from './i18n';
import { Link, paths } from './router';
import type { ItemSummary } from './types';
import { IconButton, Skeleton } from './ui';
import { StatusBadge } from './Workflow';

/** `created` is the server's natural order (newest first); the others are sorted by the server too. */
export interface Sort {
  key: 'created' | 'title' | 'updated' | 'size';
  dir: 'asc' | 'desc';
}

/** Strip Markdown syntax for short card excerpts. */
const plain = (md: string) =>
  md
    .replace(/```[\s\S]*?(```|$)/g, ' ')
    .replace(/[#>*_`~[\]()!|-]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();

export function ItemGrid({
  project,
  items,
  onPreview,
  selected,
  onSelect,
}: {
  project: string;
  items: ItemSummary[];
  onPreview: (item: ItemSummary) => void;
  selected: Set<string>;
  onSelect?: (s: Set<string>) => void;
}) {
  const toggle = (id: string) => {
    const next = new Set(selected);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    onSelect?.(next);
  };
  return (
    <ul className={`item-grid ${selected.size ? 'selecting' : ''}`}>
      {items.map((item) => (
        <li key={item.id} className={`item-card ${selected.has(item.id) ? 'is-selected' : ''}`}>
          {onSelect && (
            <input type="checkbox" className="card-check" aria-label={t('catalog.selectItem', { name: item.title })} checked={selected.has(item.id)} onChange={() => toggle(item.id)} />
          )}
          <Link to={paths.item(project, item.id)} className="item-card-link">
            <span className="item-cover">
              <Cover item={item} />
            </span>
            <span className="item-info">
              <span className="item-title truncate" title={item.title}>
                {item.title}
              </span>
              <span className="item-meta">
                <span className={`kind kind-${item.kind}`}>{kindLabel(item.kind)}</span>
                <span className="truncate">{item.author}</span>
                <span className="dot" aria-hidden>
                  ·
                </span>
                <span className="nowrap" title={fullDate(item.updated_at)}>
                  {when(item.updated_at)}
                </span>
              </span>
              {item.status && (
                <span className="item-status">
                  <StatusBadge status={item.status} />
                </span>
              )}
            </span>
          </Link>
          <span className="item-badges">
            {item.files > 1 && (
              <span className="badge">
                <Layers size={13} /> {item.files}
              </span>
            )}
            {item.version > 1 && <span className="badge">v{item.version}</span>}
          </span>
          {item.cover && (
            <span className="item-hover-actions">
              <IconButton size="sm" variant="secondary" icon={Eye} label={t('item.quickPreview')} onClick={() => onPreview(item)} />
              <a className="btn btn-sm btn-icon" href={fileUrl(item.id, item.version, item.cover.file_id)} download={item.cover.name} aria-label={t('common.download')}>
                <Download size={17} />
              </a>
            </span>
          )}
        </li>
      ))}
    </ul>
  );
}

function Cover({ item }: { item: ItemSummary }) {
  const c = item.cover;
  if (c && hasThumbnail(c.name, c.media_type)) return <img src={thumbnailUrl(item.id, item.version, c.file_id)} alt="" loading="lazy" decoding="async" />;
  if (c)
    return (
      <span className="cover-file">
        <FileIcon name={c.name} mediaType={c.media_type} size="lg" />
        <span className="cover-name truncate">{c.name}</span>
      </span>
    );
  return <span className="cover-note">{plain(item.excerpt) || item.title}</span>;
}

export function ItemTable({
  project,
  items,
  onPreview,
  sort,
  onSort,
  selected,
  onSelect,
  trash,
  onRestore,
  onTrash,
}: {
  project: string;
  items: ItemSummary[];
  onPreview: (item: ItemSummary) => void;
  sort: Sort;
  onSort: (s: Sort) => void;
  selected: Set<string>;
  onSelect?: (s: Set<string>) => void;
  trash?: boolean;
  onRestore: (item: ItemSummary) => void;
  onTrash?: (item: ItemSummary) => void;
}) {
  const all = items.length > 0 && items.every((i) => selected.has(i.id));
  const withStatus = items.some((i) => i.status);
  const toggle = (id: string) => {
    const next = new Set(selected);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    onSelect?.(next);
  };
  const header = (key: Sort['key'], label: string, className = '') => {
    const active = sort.key === key;
    return (
      <th className={className} aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : undefined}>
        <button className="sort" onClick={() => onSort(active && sort.dir === 'asc' ? { key: 'created', dir: 'desc' } : { key, dir: active ? 'asc' : key === 'title' ? 'asc' : 'desc' })}>
          {label}
          {active && (sort.dir === 'asc' ? <ArrowUp size={14} /> : <ArrowDown size={14} />)}
        </button>
      </th>
    );
  };
  return (
    <div className="table-wrap">
      <table className="table item-table">
        <thead>
          <tr>
            {onSelect && (
              <th className="cell-check">
                <input type="checkbox" aria-label={t('catalog.selectAll')} checked={all} onChange={() => onSelect(all ? new Set() : new Set(items.map((i) => i.id)))} />
              </th>
            )}
            {header('title', t('catalog.colName'))}
            {withStatus && <th>{t('workflow.status')}</th>}
            <th className="hide-sm">{t('catalog.colKind')}</th>
            <th className="hide-sm">{t('catalog.colAuthor')}</th>
            {header('updated', t('catalog.colUpdated'), 'hide-sm')}
            {header('size', t('catalog.colSize'), 'hide-sm right')}
            <th className="cell-actions">
              <span className="sr-only">{t('common.actions')}</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {items.map((item) => (
            <tr key={item.id} className={selected.has(item.id) ? 'is-selected' : ''}>
              {onSelect && (
                <td className="cell-check">
                  <input type="checkbox" aria-label={t('catalog.selectItem', { name: item.title })} checked={selected.has(item.id)} onChange={() => toggle(item.id)} />
                </td>
              )}
              <td>
                <Link to={paths.item(project, item.id)} className="name-cell">
                  {item.cover ? <FileIcon name={item.cover.name} mediaType={item.cover.media_type} size="sm" /> : <span className="note-icon"><StickyNote size={17} /></span>}
                  <span className="name-text">
                    <span className="item-title truncate">{item.title}</span>
                    <span className="name-sub">
                        <span className="show-sm">{when(item.updated_at)}</span>
                        {item.version > 1 && <span>v{item.version}</span>}
                        {item.files > 1 && <span>{tn('item.files', item.files)}</span>}
                        {item.tags.slice(0, 3).map((tag) => (
                          <span key={tag} className="tag">
                            {tag}
                          </span>
                        ))}
                    </span>
                  </span>
                </Link>
              </td>
              {withStatus && <td className="cell-status">{item.status && <StatusBadge status={item.status} />}</td>}
              <td className="hide-sm">
                <span className={`kind kind-${item.kind}`}>{kindLabel(item.kind)}</span>
              </td>
              <td className="muted hide-sm">{item.author}</td>
              <td className="muted nowrap hide-sm" title={fullDate(item.updated_at)}>
                {when(item.updated_at)}
              </td>
              <td className="muted right hide-sm tabular">{item.size > 0 ? bytes(item.size) : '—'}</td>
              <td className="cell-actions">
                <span className="row-actions">
                  {item.cover && !trash && <IconButton size="sm" icon={Eye} label={t('item.quickPreview')} onClick={() => onPreview(item)} />}
                  {trash && <IconButton size="sm" icon={ArchiveRestore} label={t('catalog.restore')} onClick={() => onRestore(item)} />}
                  {onTrash && <IconButton size="sm" icon={Trash2} label={t('catalog.moveToTrash')} onClick={() => onTrash(item)} />}
                </span>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function SkeletonGrid({ view }: { view: 'grid' | 'list' }) {
  return view === 'grid' ? (
    <ul className="item-grid" aria-busy="true">
      {Array.from({ length: 8 }, (_, i) => (
        <li key={i} className="item-card">
          <span className="item-cover skeleton" />
          <span className="item-info">
            <Skeleton width="75%" />
            <Skeleton width="45%" height={10} />
          </span>
        </li>
      ))}
    </ul>
  ) : (
    <div className="table-wrap" aria-busy="true">
      {Array.from({ length: 8 }, (_, i) => (
        <div key={i} style={{ padding: '16px 12px', borderBottom: '1px solid var(--border)' }}>
          <Skeleton width={`${50 + ((i * 13) % 40)}%`} />
        </div>
      ))}
    </div>
  );
}
