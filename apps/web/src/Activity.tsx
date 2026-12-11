import { ActivityIcon, ArchiveRestore, Bot, CircleDot, Crown, DoorOpen, FilePlus2, FileText, History, Pencil, PenLine, Trash2, UserMinus, UserPlus, Users, Workflow, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api } from './api';
import { dayLabel, fullDate, when } from './format';
import { has, t } from './i18n';
import { Link, paths } from './router';
import type { Activity as Event, Project } from './types';
import { Avatar, EmptyState, ErrorState, PageHeader, Segmented, Skeleton } from './ui';

const ICONS: Record<string, LucideIcon> = {
  published: FilePlus2,
  revised: Pencil,
  restored: History,
  trashed: Trash2,
  untrashed: ArchiveRestore,
  purged: Trash2,
  member_updated: Users,
  member_removed: UserMinus,
  member_joined: UserPlus,
  member_left: DoorOpen,
  ownership_transferred: Crown,
  project_renamed: PenLine,
  status_changed: CircleDot,
  workflow_changed: Workflow,
};
const MEMBER_ACTIONS = ['member_updated', 'member_removed', 'member_joined', 'member_left', 'ownership_transferred', 'project_renamed'];
type Filter = 'all' | 'content' | 'members';

export function Activity({ project }: { project: Project }) {
  const [events, setEvents] = useState<Event[] | null>(null);
  const [titles, setTitles] = useState<Record<string, string>>({});
  const [error, setError] = useState<unknown>(null);
  const [filter, setFilter] = useState<Filter>('all');

  // Switching projects (or retrying) can leave an older answer in flight; only the latest one counts.
  const request = useRef(0);
  const load = useCallback(() => {
    const current = ++request.current;
    setEvents(null);
    setError(null);
    // Best effort: name publications instead of a generic link, older ones looked up one by one.
    Promise.all([api.events(project.id), api.items(project.id, { limit: 100 }).catch(() => null)]).then(
      ([list, page]) => {
        if (current !== request.current) return;
        setEvents(list);
        const known: Record<string, string> = Object.fromEntries((page?.items ?? []).map((i) => [i.id, i.title]));
        setTitles(known);
        const missing = [...new Set(list.map((e) => e.item_id).filter((id): id is string => !!id && !(id in known)))].slice(0, 40);
        Promise.all(missing.map((id) => api.item(id).then((r) => [id, r.title] as const, () => null))).then((found) => {
          if (current === request.current) setTitles((t) => ({ ...t, ...Object.fromEntries(found.filter((f) => f !== null)) }));
        });
      },
      (e) => {
        if (current === request.current) setError(e);
      },
    );
  }, [project.id]);
  useEffect(() => {
    load();
    // Unmounting ends whatever is still in flight.
    return () => {
      request.current++;
    };
  }, [load]);

  const groups = useMemo(() => {
    const shown = (events ?? []).filter((e) => filter === 'all' || (filter === 'members') === MEMBER_ACTIONS.includes(e.action));
    const out: [string, Event[]][] = [];
    for (const e of shown) {
      const label = dayLabel(e.created_at);
      if (out.at(-1)?.[0] === label) out.at(-1)![1].push(e);
      else out.push([label, [e]]);
    }
    return out;
  }, [events, filter]);

  return (
    <div className="page medium">
      <PageHeader
        back={{ to: paths.catalog(project.id), label: project.name }}
        title={t('nav.activity')}
        description={t('activity.description')}
        actions={
          <Segmented
            label={t('activity.filter')}
            value={filter}
            onChange={setFilter}
            options={[
              { value: 'all', label: t('activity.all') },
              { value: 'content', label: t('activity.content') },
              { value: 'members', label: t('activity.members') },
            ]}
          />
        }
      />
      {error != null && <ErrorState error={error} onRetry={load} />}
      {events === null && error == null && (
        <div className="stack">
          {Array.from({ length: 6 }, (_, i) => (
            <Skeleton key={i} height={40} />
          ))}
        </div>
      )}
      {events && groups.length === 0 && (
        <EmptyState icon={ActivityIcon} title={t('activity.empty')}>
          {t('activity.emptyHint')}
        </EmptyState>
      )}
      {groups.map(([label, list]) => (
        <section key={label} className="timeline-group">
          <h2 className="section-title">{label}</h2>
          <ol className="timeline">
            {list.map((e) => {
              const Icon = ICONS[e.action] ?? FileText;
              const action = `activity.action.${e.action}`;
              return (
                <li key={e.seq}>
                  <span className="timeline-icon">
                    <Icon size={16} aria-hidden />
                  </span>
                  <Avatar id={e.author} name={e.author} size={28} round />
                  <span className="timeline-text">
                    <strong>{e.author}</strong>{' '}
                    {e.via && (
                      <span className="badge via" title={t('activity.viaHint')}>
                        <Bot size={13} aria-hidden /> {t('activity.via', { name: e.via })}
                      </span>
                    )}{' '}
                    {has(action) ? t(action) : e.action}{' '}
                    {e.item_id && (
                      <Link to={paths.item(project.id, e.item_id)} className="timeline-link">
                        {titles[e.item_id] ?? t('activity.aPublication')}
                      </Link>
                    )}
                    {e.action === 'status_changed' && e.detail?.to && (
                      <span className="muted">
                        {' '}
                        {e.detail.from ? `${e.detail.from} → ` : '→ '}
                        <strong>{e.detail.to}</strong>
                      </span>
                    )}
                  </span>
                  <time className="muted xsmall nowrap" dateTime={e.created_at} title={fullDate(e.created_at)}>
                    {when(e.created_at)}
                  </time>
                </li>
              );
            })}
          </ol>
        </section>
      ))}
    </div>
  );
}
