import * as Tabs from '@radix-ui/react-tabs';
import { Sparkles, Building2, DatabaseBackup, FolderKanban, FolderOpen, FolderX, UserPen, HardDrive, KeyRound, LayoutDashboard, Mail, MoreHorizontal, ScrollText, Search, Shield, ShieldOff, UserCheck, UserMinus, UserPlus, UserX, Users } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { api } from './api';
import { useApp } from './context';
import { bytes, fullDate, fromSeconds, when } from './format';
import { LOCALES, errorText, t, type Locale } from './i18n';
import { navigate, paths, secretLink, useLocation } from './router';
import { toast } from './store';
import { auditLabel } from './Security';
import type { AdminProject, AdminUser, AuditEntry, CleanupProject, CleanupThresholds, ServerStatus, TokenResult } from './types';
import { Avatar, Button, ConfirmDialog, CopyField, Dialog, EmptyState, ErrorState, Field, IconButton, KofiButton, LinkButton, Menu, PageHeader, Skeleton } from './ui';

const TABS = ['overview', 'users', 'projects', 'audit', 'instance'] as const;
type Tab = (typeof TABS)[number];

export function Admin() {
  const { me } = useApp();
  const { query } = useLocation();
  const requested = query.get('tab') as Tab | null;
  const tab: Tab = requested && TABS.includes(requested) ? requested : 'overview';
  const [link, setLink] = useState<{ title: string; url: string; note: string } | null>(null);

  if (!me.admin)
    return (
      <div className="page narrow">
        <ErrorState error={new Error(t('admin.only'))} />
      </div>
    );

  async function show(title: string, page: 'invite' | 'reset', make: () => Promise<TokenResult>, note: string) {
    try {
      const r = await make();
      setLink({ title, url: secretLink(page, r.token), note: `${note} ${t('admin.expires', { date: fromSeconds(r.expires_at) })}` });
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  const inviteAccount = () => show(t('admin.inviteTitle'), 'invite', api.adminInvite, t('admin.inviteNote'));

  return (
    <div className="page">
      <PageHeader
        title={t('nav.admin')}
        description={t('admin.description')}
        actions={
          <Button variant="primary" icon={UserPlus} onClick={inviteAccount}>
            {t('admin.invite')}
          </Button>
        }
      />
      <Tabs.Root value={tab} onValueChange={(v) => navigate(`${paths.admin}?tab=${v}`, true)}>
        <Tabs.List className="tabs-list" aria-label={t('nav.admin')}>
          <Tabs.Trigger value="overview">
            <LayoutDashboard size={17} /> {t('admin.overview')}
          </Tabs.Trigger>
          <Tabs.Trigger value="users">
            <Users size={17} /> {t('admin.users')}
          </Tabs.Trigger>
          <Tabs.Trigger value="projects">
            <FolderKanban size={17} /> {t('admin.projects')}
          </Tabs.Trigger>
          <Tabs.Trigger value="audit">
            <ScrollText size={17} /> {t('admin.audit')}
          </Tabs.Trigger>
          <Tabs.Trigger value="instance">
            <Building2 size={17} /> {t('admin.instance')}
          </Tabs.Trigger>
        </Tabs.List>
        <Tabs.Content value="overview" className="tabs-content">
          <Overview />
        </Tabs.Content>
        <Tabs.Content value="users" className="tabs-content">
          <UsersPanel onReset={(u) => show(t('admin.resetTitle', { name: u.username }), 'reset', () => api.adminReset(u.id), t('admin.resetNote'))} onInvite={inviteAccount} />
        </Tabs.Content>
        <Tabs.Content value="projects" className="tabs-content">
          <ProjectsPanel />
        </Tabs.Content>
        <Tabs.Content value="audit" className="tabs-content">
          <AuditPanel />
        </Tabs.Content>
        <Tabs.Content value="instance" className="tabs-content">
          <InstancePanel />
        </Tabs.Content>
      </Tabs.Root>

      {link && (
        <Dialog title={link.title} description={link.note} onClose={() => setLink(null)} footer={<Button variant="primary" onClick={() => setLink(null)}>{t('common.done')}</Button>}>
          <CopyField value={link.url} />
        </Dialog>
      )}
    </div>
  );
}

function Overview() {
  const [status, setStatus] = useState<ServerStatus | null>(null);
  const [error, setError] = useState<unknown>(null);
  const load = useCallback(() => api.adminStatus().then(setStatus, setError), []);
  useEffect(() => {
    load();
  }, [load]);
  if (error != null) return <ErrorState error={error} onRetry={load} />;
  if (!status)
    return (
      <div className="stats">
        {Array.from({ length: 4 }, (_, i) => (
          <Skeleton key={i} height={104} style={{ borderRadius: 12 }} />
        ))}
      </div>
    );
  const used = status.reserved_bytes / Math.max(1, status.budget_bytes);
  const backupAge = status.last_backup ? (Date.now() - new Date(status.last_backup.trim()).getTime()) / 86400000 : null;
  return (
    <div className="stack-lg">
      <div className="stats">
        <div className="card stat">
          <span className="stat-label">
            <HardDrive size={16} /> {t('admin.storage')}
          </span>
          <strong>{bytes(status.reserved_bytes)}</strong>
          <span className="muted xsmall">{t('admin.ofBudget', { budget: bytes(status.budget_bytes), percent: Math.round(used * 100) })}</span>
          <div className="meter" role="progressbar" aria-valuenow={Math.round(used * 100)} aria-valuemin={0} aria-valuemax={100} aria-label={t('admin.storage')}>
            <span style={{ width: `${Math.min(100, used * 100)}%` }} className={used > 0.95 ? 'danger' : used > 0.85 ? 'warn' : ''} />
          </div>
        </div>
        <div className="card stat">
          <span className="stat-label">
            <HardDrive size={16} /> {t('admin.freeDisk')}
          </span>
          <strong>{bytes(status.free_bytes)}</strong>
          <span className="muted xsmall">{t('admin.pendingUploads', { count: status.pending_uploads })}</span>
        </div>
        <div className="card stat">
          <span className="stat-label">
            <Users size={16} /> {t('admin.users')}
          </span>
          <strong>{status.users}</strong>
        </div>
        <div className="card stat">
          <span className="stat-label">
            <DatabaseBackup size={16} /> {t('admin.lastBackup')}
          </span>
          <strong>{status.last_backup ? when(status.last_backup.trim()) : t('admin.never')}</strong>
          {status.last_backup && <span className="muted xsmall">{fullDate(status.last_backup.trim())}</span>}
        </div>
      </div>
      {(backupAge === null || backupAge > 2) && (
        <div className="callout callout-warning">
          <DatabaseBackup size={18} />
          <div>
            {t('admin.backupWarning')}{' '}
            <a href="https://github.com/aurora33labs/supersync/blob/main/docs/configuration.md#backups" target="_blank" rel="noopener noreferrer">
              {t('admin.backupDocs')}
            </a>
          </div>
        </div>
      )}
      <CleanupOverview />
      <p className="muted xsmall">{t('admin.version', { version: status.version })}</p>
    </div>
  );
}

/** Projects with cleanup suggestions, most space first. Owners decide; this only shows them. */
function CleanupOverview() {
  const [list, setList] = useState<CleanupProject[] | null>(null);
  useEffect(() => {
    api.adminCleanup().then(setList, () => setList([]));
  }, []);
  if (!list?.length) return null;
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h2>
            <Sparkles size={18} /> {t('cleanup.overview')}
          </h2>
          <p className="muted small">{t('cleanup.overviewHint')}</p>
        </div>
      </div>
      <ul className="list">
        {list.map((p) => (
          <li key={p.project_id} className="list-row">
            <div className="list-row-main">
              <strong>{p.name}</strong>
              <span>{t('cleanup.overviewRow', { trash: p.to_trash, purge: p.to_purge, size: bytes(p.purge_bytes + p.trash_bytes) })}</span>
            </div>
            <LinkButton size="sm" to={paths.cleanup(p.project_id)}>
              {t('admin.openProject')}
            </LinkButton>
          </li>
        ))}
      </ul>
    </section>
  );
}

function CleanupSettings() {
  const { instance, setInstance } = useApp();
  const [days, setDays] = useState(instance.cleanup);
  const [busy, setBusy] = useState(false);
  const changed = (Object.keys(days) as (keyof CleanupThresholds)[]).some((k) => days[k] !== instance.cleanup[k]);
  const valid = Object.values(days).every((d) => Number.isInteger(d) && d >= 1 && d <= 3650);
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      setInstance(await api.updateInstance({ cleanup: days }));
      toast(t('admin.instanceSaved'));
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  const field = (key: keyof CleanupThresholds, label: string) => (
    <Field label={label}>
      {(id) => <input id={id} className="input" type="number" min={1} max={3650} style={{ maxWidth: 140 }} value={days[key]} onChange={(e) => setDays({ ...days, [key]: Number(e.target.value) })} required />}
    </Field>
  );
  return (
    <form className="card" onSubmit={submit}>
      <div className="card-header">
        <div>
          <h2>
            <Sparkles size={18} /> {t('cleanup.settings')}
          </h2>
          <p className="muted small">{t('cleanup.settingsHint')}</p>
        </div>
      </div>
      <div className="card-body">
        {field('stale_days', t('cleanup.staleDays'))}
        {field('idle_days', t('cleanup.idleDays'))}
        {field('purge_days', t('cleanup.purgeDays'))}
      </div>
      <div className="card-footer">
        <Button type="submit" variant="primary" loading={busy} disabled={!changed || !valid}>
          {t('common.save')}
        </Button>
      </div>
    </form>
  );
}

function UsersPanel({ onReset, onInvite }: { onReset: (u: AdminUser) => void; onInvite: () => void }) {
  const { me } = useApp();
  const [users, setUsers] = useState<AdminUser[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [filter, setFilter] = useState('');
  const [closing, setClosing] = useState<AdminUser | null>(null);
  const [editing, setEditing] = useState<AdminUser | null>(null);
  async function update(u: AdminUser, change: { disabled?: boolean; admin?: boolean; two_factor?: boolean }, done: string) {
    try {
      await api.adminUpdateUser(u.id, change);
      toast(done);
      load();
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  const load = useCallback(() => api.adminUsers().then(setUsers, setError), []);
  useEffect(() => {
    load();
  }, [load]);
  const shown = useMemo(() => {
    const f = filter.trim().toLowerCase();
    return users?.filter((u) => !f || u.username.toLowerCase().includes(f) || u.display_name.toLowerCase().includes(f)) ?? null;
  }, [users, filter]);
  if (error != null) return <ErrorState error={error} onRetry={load} />;
  return (
    <div className="stack">
      <div className="row-between">
        <div className="input-group" style={{ width: 'min(320px, 100%)' }}>
          <Search size={18} aria-hidden />
          <input className="input" type="search" placeholder={t('admin.searchUsers')} aria-label={t('admin.searchUsers')} value={filter} onChange={(e) => setFilter(e.target.value)} />
        </div>
      </div>
      {shown?.length === 0 ? (
        <EmptyState icon={Users} title={t('admin.noUsers')} actions={<Button onClick={onInvite}>{t('admin.invite')}</Button>} />
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>{t('admin.colUser')}</th>
                <th className="hide-sm">{t('admin.colProjects')}</th>
                <th className="hide-sm">{t('admin.colJoined')}</th>
                <th className="cell-actions">
                  <span className="sr-only">{t('common.actions')}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {shown === null
                ? Array.from({ length: 3 }, (_, i) => (
                    <tr key={i}>
                      <td colSpan={4}>
                        <Skeleton width="40%" />
                      </td>
                    </tr>
                  ))
                : shown.map((u) => (
                    <tr key={u.id}>
                      <td>
                        <span className="row" style={{ flexWrap: 'nowrap' }}>
                          <Avatar id={u.id} name={u.display_name} size={34} round />
                          <span style={{ display: 'grid', minWidth: 0 }}>
                            <strong className="truncate" style={{ fontWeight: 550 }}>
                              {u.display_name} {u.admin && <span className="badge badge-accent">{t('admin.adminBadge')}</span>} {u.disabled && <span className="badge badge-danger">{t('admin.disabledBadge')}</span>}
                            </strong>
                            <span className="muted xsmall">
                              @{u.username}
                              {u.last_seen ? ` · ${t('admin.lastSeen', { when: when(new Date(u.last_seen * 1000).toISOString()) })}` : ''}
                            </span>
                          </span>
                        </span>
                      </td>
                      <td className="hide-sm">{u.projects}</td>
                      <td className="muted hide-sm">{fullDate(u.created_at)}</td>
                      <td className="cell-actions">
                        {u.id === me.id ? (
                          <span className="badge">{t('members.you')}</span>
                        ) : (
                          <Menu
                            trigger={<IconButton icon={MoreHorizontal} label={t('admin.userActions', { name: u.username })} variant="secondary" size="sm" />}
                            items={[
                              { label: t('admin.editUser'), icon: UserPen, onSelect: () => setEditing(u) },
                              { label: t('admin.resetPassword'), icon: KeyRound, onSelect: () => onReset(u) },
                              u.disabled
                                ? { label: t('admin.enable'), icon: UserCheck, onSelect: () => update(u, { disabled: false }, t('admin.enabled', { name: u.username })) }
                                : { label: t('admin.disable'), icon: UserMinus, onSelect: () => update(u, { disabled: true }, t('admin.disabled', { name: u.username })) },
                              u.admin
                                ? { label: t('admin.removeAdmin'), icon: ShieldOff, onSelect: () => update(u, { admin: false }, t('admin.adminRemoved', { name: u.username })) }
                                : { label: t('admin.makeAdmin'), icon: Shield, onSelect: () => update(u, { admin: true }, t('admin.adminAdded', { name: u.username })) },
                              ...(u.totp ? [{ label: t('admin.totpOff'), icon: ShieldOff, onSelect: () => update(u, { two_factor: false }, t('admin.totpOffDone', { name: u.username })) }] : []),
                              'separator',
                              { label: t('admin.closeAccount'), icon: UserX, danger: true, onSelect: () => setClosing(u) },
                            ]}
                          />
                        )}
                      </td>
                    </tr>
                  ))}
            </tbody>
          </table>
        </div>
      )}
      {editing && (
        <EditUserDialog
          user={editing}
          onClose={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            load();
          }}
        />
      )}
      {closing && (
        <ConfirmDialog
          title={t('admin.closeTitle', { name: closing.username })}
          description={t('admin.closeHint')}
          confirmLabel={t('admin.closeAccount')}
          confirmText={closing.username}
          onConfirm={async () => {
            await api.adminDeleteUser(closing.id);
            toast(t('admin.closed', { name: closing.username }));
            load();
          }}
          onClose={() => setClosing(null)}
        />
      )}
    </div>
  );
}

function EditUserDialog({ user, onClose, onSaved }: { user: AdminUser; onClose: () => void; onSaved: () => void }) {
  const [name, setName] = useState(user.display_name);
  const [username, setUsername] = useState(user.username);
  const [email, setEmail] = useState(user.email ?? '');
  const [busy, setBusy] = useState(false);
  const change = {
    display_name: name.trim() !== user.display_name ? name.trim() : undefined,
    username: username.trim() !== user.username ? username.trim() : undefined,
    email: email.trim() !== (user.email ?? '') ? email.trim() : undefined,
  };
  const changed = Object.values(change).some((v) => v !== undefined);
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      await api.adminUpdateUser(user.id, change);
      toast(t('admin.userSaved', { name: username.trim() }));
      onSaved();
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={t('admin.editTitle', { name: user.username })} description={t('admin.editHint')} onClose={onClose}>
      <form className="stack" onSubmit={submit}>
        <Field label={t('auth.displayName')}>{(id) => <input id={id} className="input" maxLength={200} value={name} onChange={(e) => setName(e.target.value)} required />}</Field>
        <Field label={t('auth.username')} hint={t('auth.usernameHint')}>
          {(id) => <input id={id} className="input" value={username} onChange={(e) => setUsername(e.target.value)} autoCapitalize="none" spellCheck={false} maxLength={64} required />}
        </Field>
        <Field label={t('email.address')} hint={t('admin.userEmailHint')}>
          {(id) => <input id={id} className="input" type="email" value={email} onChange={(e) => setEmail(e.target.value)} maxLength={254} />}
        </Field>
        <div className="row" style={{ justifyContent: 'flex-end' }}>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" loading={busy} disabled={!changed || !name.trim() || !username.trim()}>
            {t('common.save')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function InstancePanel() {
  const { instance, setInstance } = useApp();
  const [name, setName] = useState(instance.name);
  const [language, setLanguage] = useState(instance.language);
  const [support, setSupport] = useState(instance.show_support);
  const [busy, setBusy] = useState(false);
  const changed = name.trim() !== instance.name || language !== instance.language || support !== instance.show_support;
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const updated = await api.updateInstance({ name: name.trim(), language, show_support: support });
      setInstance(updated);
      document.title = updated.name;
      toast(t('admin.instanceSaved'));
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="stack-lg">
      <form className="card" onSubmit={submit}>
        <div className="card-body">
          <Field label={t('setup.instanceName')} hint={t('admin.instanceNameHint')}>
            {(id) => <input id={id} className="input" maxLength={80} value={name} onChange={(e) => setName(e.target.value)} required />}
          </Field>
          <Field label={t('admin.defaultLanguage')} hint={t('admin.defaultLanguageHint')}>
            {(id) => (
              <select id={id} className="select" style={{ maxWidth: 240 }} value={language} onChange={(e) => setLanguage(e.target.value)}>
                {(Object.keys(LOCALES) as Locale[]).map((l) => (
                  <option key={l} value={l}>
                    {LOCALES[l]}
                  </option>
                ))}
              </select>
            )}
          </Field>
          <label className="checkbox">
            <input type="checkbox" checked={support} onChange={(e) => setSupport(e.target.checked)} />
            <span>
              <strong>{t('admin.showSupport')}</strong>
              <br />
              <span className="muted">{t('admin.showSupportHint')}</span>
            </span>
          </label>
        </div>
        <div className="card-footer">
          <Button type="submit" variant="primary" loading={busy} disabled={!changed || !name.trim()}>
            {t('common.save')}
          </Button>
        </div>
      </form>
      <CleanupSettings />
      {instance.email && <TestEmail />}
      <section className="card about">
        <div className="card-body">
          <h2>{t('about.title')}</h2>
          <p className="muted small">{t('about.license')}</p>
          <p className="muted small">{t('about.services')}</p>
          <div className="row">
            <KofiButton />
            <a className="btn" href="https://github.com/aurora33labs/supersync" target="_blank" rel="noopener noreferrer">
              GitHub
            </a>
          </div>
        </div>
      </section>
    </div>
  );
}

function TestEmail() {
  const [busy, setBusy] = useState(false);
  async function send() {
    setBusy(true);
    try {
      const r = await api.adminTestEmail();
      toast(t('admin.emailSent', { to: r.sent_to }));
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="card">
      <div className="list">
        <div className="list-row">
          <Mail size={20} className="muted" />
          <div className="list-row-main">
            <strong>{t('admin.emailTitle')}</strong>
            <span>{t('admin.emailHint')}</span>
          </div>
          <Button loading={busy} onClick={send}>
            {t('admin.emailTest')}
          </Button>
        </div>
      </div>
    </section>
  );
}

const GIB = 1024 ** 3;
/** Every project with its size; administrators set storage limits here. */
function ProjectsPanel() {
  const [projects, setProjects] = useState<AdminProject[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [editing, setEditing] = useState<AdminProject | null>(null);
  const [deleting, setDeleting] = useState<AdminProject | null>(null);
  const { reloadProjects } = useApp();
  const [limit, setLimit] = useState('');
  const load = useCallback(() => api.adminProjects().then(setProjects, setError), []);
  useEffect(() => {
    load();
  }, [load]);
  if (error != null) return <ErrorState error={error} onRetry={load} />;
  return (
    <div className="table-wrap">
      <table className="table">
        <thead>
          <tr>
            <th>{t('project.name')}</th>
            <th className="hide-sm">{t('admin.colOwner')}</th>
            <th className="hide-sm right">{t('admin.colItems')}</th>
            <th>{t('admin.storage')}</th>
            <th className="cell-actions">
              <span className="sr-only">{t('common.actions')}</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {projects === null && (
            <tr>
              <td colSpan={5}>
                <Skeleton width="40%" />
              </td>
            </tr>
          )}
          {projects?.map((p) => {
            const share = p.quota_bytes ? p.used_bytes / Math.max(1, p.quota_bytes) : 0;
            return (
              <tr key={p.id}>
                <td>
                  <span className="row" style={{ flexWrap: 'nowrap' }}>
                    <Avatar id={p.id} name={p.name} size={28} />
                    <strong className="truncate">{p.name}</strong>
                  </span>
                </td>
                <td className="muted hide-sm">{p.owner ?? '—'}</td>
                <td className="muted hide-sm right tabular">{p.items}</td>
                <td className="nowrap">
                  {bytes(p.used_bytes)}
                  {p.quota_bytes !== null && <span className="muted"> / {bytes(p.quota_bytes)}</span>}
                  {p.quota_bytes !== null && (
                    <div className="meter" role="progressbar" aria-label={t('admin.storage')} aria-valuenow={Math.round(share * 100)} aria-valuemin={0} aria-valuemax={100}>
                      <span style={{ width: `${Math.min(100, share * 100)}%` }} className={share > 0.95 ? 'danger' : share > 0.85 ? 'warn' : ''} />
                    </div>
                  )}
                </td>
                <td className="cell-actions">
                  <Menu
                    trigger={<IconButton icon={MoreHorizontal} label={t('admin.projectActions', { name: p.name })} variant="secondary" size="sm" />}
                    items={[
                      { label: t('admin.openProject'), icon: FolderOpen, onSelect: () => navigate(paths.catalog(p.id)) },
                      {
                        label: t('admin.setLimit'),
                        icon: HardDrive,
                        onSelect: () => {
                          setEditing(p);
                          setLimit(p.quota_bytes ? String(+(p.quota_bytes / GIB).toFixed(2)) : '');
                        },
                      },
                      'separator',
                      { label: t('admin.deleteProject'), icon: FolderX, danger: true, onSelect: () => setDeleting(p) },
                    ]}
                  />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {editing && (
        <ConfirmDialog
          danger={false}
          title={t('admin.limitTitle', { name: editing.name })}
          description={t('admin.limitHint', { used: bytes(editing.used_bytes) })}
          confirmLabel={t('common.save')}
          onConfirm={async () => {
            const gib = parseFloat(limit.replace(',', '.'));
            await api.adminSetQuota(editing.id, limit.trim() && gib > 0 ? Math.round(gib * GIB) : null);
            toast(t('admin.limitSaved'));
            load();
          }}
          onClose={() => setEditing(null)}
        >
          <Field label={t('admin.limitField')} hint={t('admin.limitFieldHint')}>
            {(id) => <input id={id} className="input" inputMode="decimal" value={limit} onChange={(e) => setLimit(e.target.value)} placeholder="—" />}
          </Field>
        </ConfirmDialog>
      )}
      {deleting && (
        <ConfirmDialog
          title={t('admin.deleteProjectTitle', { name: deleting.name })}
          description={t('admin.deleteProjectHint', { items: deleting.items, size: bytes(deleting.used_bytes) })}
          confirmLabel={t('admin.deleteProject')}
          confirmText={deleting.name}
          onConfirm={async () => {
            await api.deleteProject(deleting.id);
            toast(t('admin.projectDeleted', { name: deleting.name }));
            load();
            reloadProjects();
          }}
          onClose={() => setDeleting(null)}
        />
      )}
    </div>
  );
}

/** The security log, newest first, filterable by action. */
function AuditPanel() {
  const [entries, setEntries] = useState<AuditEntry[] | null>(null);
  const [cursor, setCursor] = useState<number | null>(null);
  const [action, setAction] = useState('');
  const [error, setError] = useState<unknown>(null);
  const load = useCallback(
    (from?: number | null) =>
      api.adminAudit({ cursor: from, action: action || undefined }).then((page) => {
        setEntries((prev) => (from ? [...(prev ?? []), ...page.items] : page.items));
        setCursor(page.next_cursor);
      }, setError),
    [action],
  );
  useEffect(() => {
    setEntries(null);
    load();
  }, [load]);
  if (error != null) return <ErrorState error={error} onRetry={() => load()} />;
  const actions = ['login', 'login_failed', 'mfa_failed', 'password_changed', 'password_reset', 'token_created', 'token_revoked', 'totp_enabled', 'totp_disabled', 'user_updated', 'account_closed', 'share_created', 'share_revoked', 'project_deleted', 'project_transferred', 'member_set', 'member_removed', 'webhook_created', 'webhook_deleted', 'instance_updated'];
  return (
    <div className="stack">
      <Field label={t('admin.auditFilter')}>
        {(id) => (
          <select id={id} className="select" style={{ maxWidth: 320 }} value={action} onChange={(e) => setAction(e.target.value)}>
            <option value="">{t('admin.auditAll')}</option>
            {actions.map((a) => (
              <option key={a} value={a}>
                {auditLabel(a)}
              </option>
            ))}
          </select>
        )}
      </Field>
      <div className="table-wrap">
        <table className="table">
          <thead>
            <tr>
              <th>{t('admin.colWhen')}</th>
              <th>{t('admin.colAction')}</th>
              <th className="hide-sm">{t('admin.colWho')}</th>
              <th className="hide-sm">{t('admin.colDetail')}</th>
            </tr>
          </thead>
          <tbody>
            {entries === null && (
              <tr>
                <td colSpan={4}>
                  <Skeleton width="40%" />
                </td>
              </tr>
            )}
            {entries?.length === 0 && (
              <tr>
                <td colSpan={4} className="muted">
                  {t('audit.none')}
                </td>
              </tr>
            )}
            {entries?.map((e) => (
              <tr key={e.seq}>
                <td className="nowrap muted" title={fullDate(e.created_at)}>
                  {when(e.created_at)}
                </td>
                <td>{auditLabel(e.action)}</td>
                <td className="hide-sm">
                  {e.actor ? `@${e.actor}` : '—'}
                  {e.target_name && e.target_name !== e.actor && <span className="muted"> → {e.target_name}</span>}
                </td>
                <td className="hide-sm muted small">
                  {[e.ip, e.detail].filter(Boolean).join(' · ')}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {cursor !== null && (
        <div>
          <Button onClick={() => load(cursor)}>{t('admin.auditMore')}</Button>
        </div>
      )}
    </div>
  );
}
