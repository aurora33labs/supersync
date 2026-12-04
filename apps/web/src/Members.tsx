import { Link2, Trash2, UserPlus, Users } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useState } from 'react';
import { ApiError, api } from './api';
import { useApp } from './context';
import { fromSeconds } from './format';
import { errorText, t } from './i18n';
import { paths, secretLink } from './router';
import { toast } from './store';
import type { Member, Project, TokenResult, UserMatch } from './types';
import { Avatar, Button, ConfirmDialog, CopyField, EmptyState, ErrorState, Field, IconButton, PageHeader, Skeleton } from './ui';

type Role = 'editor' | 'reader';

export function Members({ project }: { project: Project }) {
  const { me } = useApp();
  const [members, setMembers] = useState<Member[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [removing, setRemoving] = useState<Member | null>(null);
  const [changing, setChanging] = useState<{ member: Member; role: Role } | null>(null);
  const owner = project.role === 'owner' && me.scope === 'session';

  const load = useCallback(() => api.members(project.id).then(setMembers, setError), [project.id]);
  useEffect(() => {
    setMembers(null);
    load();
  }, [load]);

  async function changeRole(m: Member, role: Role) {
    try {
      await api.setMember(project.id, m.username, role);
      toast(t('members.roleChanged', { name: m.display_name, role: t(`role.${role}`).toLowerCase() }));
      load();
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }

  return (
    <div className="page medium">
      <PageHeader back={{ to: paths.catalog(project.id), label: project.name }} title={t('nav.members')} description={t('members.description', { name: project.name })} />
      <div className={owner ? 'members-layout' : ''}>
        <section className="card">
          <div className="card-header">
            <h2>
              <Users size={18} /> {members ? t('members.count', { count: members.length }) : t('nav.members')}
            </h2>
          </div>
          <div className="list" style={{ marginTop: 12 }}>
            {error != null && <ErrorState error={error} onRetry={load} />}
            {members === null &&
              error == null &&
              Array.from({ length: 3 }, (_, i) => (
                <div key={i} className="list-row">
                  <Skeleton width={32} height={32} />
                  <Skeleton width="40%" />
                </div>
              ))}
            {members?.length === 0 && <EmptyState plain icon={Users} title={t('members.empty')} />}
            {members?.map((m) => (
              <div key={m.id} className="list-row">
                <Avatar id={m.id} name={m.display_name} size={40} round />
                <div className="list-row-main">
                  <strong>
                    {m.display_name}
                    {m.id === me.id && <span className="badge" style={{ marginLeft: 8 }}>{t('members.you')}</span>}
                  </strong>
                  <span>@{m.username}</span>
                </div>
                {owner && m.role !== 'owner' ? (
                  <div className="row">
                    <select className="select input-sm" style={{ width: 'auto' }} aria-label={t('members.roleOf', { name: m.username })} value={m.role} onChange={(e) => setChanging({ member: m, role: e.target.value as Role })}>
                      <option value="editor">{t('role.editor')}</option>
                      <option value="reader">{t('role.reader')}</option>
                    </select>
                    <IconButton size="sm" icon={Trash2} variant="danger-ghost" label={t('members.remove', { name: m.username })} onClick={() => setRemoving(m)} />
                  </div>
                ) : (
                  <span className={`badge ${m.role === 'owner' ? 'badge-accent' : ''}`}>{t(`role.${m.role}`)}</span>
                )}
              </div>
            ))}
          </div>
        </section>
        {owner && (
          <div className="stack">
            <InvitePanel project={project} />
            <AddExisting project={project} members={members ?? []} onAdded={load} />
          </div>
        )}
      </div>

      {changing && (
        <ConfirmDialog
          danger={false}
          title={t('members.changeRoleTitle', { name: changing.member.display_name, role: t(`role.${changing.role}`).toLowerCase() })}
          description={t(`members.roleHint.${changing.role}`)}
          confirmLabel={t('members.changeRole')}
          onConfirm={() => changeRole(changing.member, changing.role)}
          onClose={() => setChanging(null)}
        />
      )}
      {removing && (
        <ConfirmDialog
          title={t('members.removeTitle')}
          description={t('members.removeHint', { name: removing.display_name, project: project.name })}
          confirmLabel={t('members.removeConfirm')}
          onConfirm={async () => {
            await api.removeMember(project.id, removing.id);
            toast(t('members.removed', { name: removing.display_name }));
            load();
          }}
          onClose={() => setRemoving(null)}
        />
      )}
    </div>
  );
}

function RolePicker({ value, onChange }: { value: Role; onChange: (r: Role) => void }) {
  return (
    <div className="role-picker" role="radiogroup" aria-label={t('members.role')}>
      {(['editor', 'reader'] as Role[]).map((r) => (
        <button key={r} type="button" role="radio" aria-checked={value === r} onClick={() => onChange(r)}>
          <strong>{t(`role.${r}`)}</strong>
          <span>{t(`members.roleHint.${r}`)}</span>
        </button>
      ))}
    </div>
  );
}

function InvitePanel({ project }: { project: Project }) {
  const [role, setRole] = useState<Role>('editor');
  const [invite, setInvite] = useState<TokenResult | null>(null);
  const [busy, setBusy] = useState(false);
  async function create() {
    setBusy(true);
    try {
      setInvite(await api.invite(project.id, role));
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h3>
            <Link2 size={18} /> {t('members.inviteTitle')}
          </h3>
          <p className="muted small">{t('members.inviteHint')}</p>
        </div>
      </div>
      <div className="card-body">
        <RolePicker
          value={role}
          onChange={(r) => {
            setRole(r);
            setInvite(null);
          }}
        />
        {invite ? (
          <>
            <CopyField value={secretLink('invite', invite.token)} />
            <p className="muted xsmall">{t('members.inviteNote', { date: fromSeconds(invite.expires_at) })}</p>
            <Button onClick={() => setInvite(null)}>{t('members.anotherLink')}</Button>
          </>
        ) : (
          <Button variant="primary" loading={busy} onClick={create} icon={Link2}>
            {t('members.createLink')}
          </Button>
        )}
      </div>
    </section>
  );
}

/** Username field that suggests people on the server as you type their username or name. */
function PersonPicker({ id, value, onChange, exclude }: { id: string; value: string; onChange: (username: string) => void; exclude: string[] }) {
  const [matches, setMatches] = useState<UserMatch[]>([]);
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const list = useId();
  const query = value.trim().replace(/^@/, '');
  useEffect(() => {
    if (!query) return setMatches([]);
    const abort = new AbortController();
    const timer = setTimeout(() => {
      api
        .searchUsers(query, abort.signal)
        .then((found) => {
          setMatches(found.filter((u) => !exclude.includes(u.username)));
          setActive(0);
        })
        .catch(() => {});
    }, 200);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [query, exclude]);
  const shown = open && matches.length > 0 && !(matches.length === 1 && matches[0].username === query);
  const pick = (u: UserMatch) => {
    onChange(u.username);
    setOpen(false);
  };
  return (
    <div className="combobox">
      <input
        id={id}
        className="input"
        role="combobox"
        aria-expanded={shown}
        aria-controls={list}
        aria-autocomplete="list"
        aria-activedescendant={shown ? `${list}-${active}` : undefined}
        placeholder={t('members.usernamePlaceholder')}
        autoCapitalize="none"
        autoComplete="off"
        spellCheck={false}
        value={value}
        onChange={(e) => {
          onChange(e.target.value);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onBlur={() => setTimeout(() => setOpen(false), 120)}
        onKeyDown={(e) => {
          if (!shown) return;
          if (e.key === 'ArrowDown') setActive((a) => (a + 1) % matches.length);
          else if (e.key === 'ArrowUp') setActive((a) => (a - 1 + matches.length) % matches.length);
          else if (e.key === 'Enter') pick(matches[active]);
          else if (e.key === 'Escape') setOpen(false);
          else return;
          e.preventDefault();
        }}
        required
      />
      {shown && (
        <ul className="combobox-list" id={list} role="listbox" aria-label={t('members.suggestions')}>
          {matches.map((u, i) => (
            <li
              key={u.id}
              id={`${list}-${i}`}
              role="option"
              aria-selected={i === active}
              className={i === active ? 'active' : ''}
              onMouseDown={(e) => {
                e.preventDefault();
                pick(u);
              }}
              onMouseEnter={() => setActive(i)}
            >
              <Avatar id={u.id} name={u.display_name || u.username} round size={24} />
              <span className="truncate">
                <strong>{u.display_name || u.username}</strong> <span className="muted">@{u.username}</span>
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function AddExisting({ project, members, onAdded }: { project: Project; members: Member[]; onAdded: () => void }) {
  const exclude = useMemo(() => members.map((m) => m.username), [members]);
  const [username, setUsername] = useState('');
  const [role, setRole] = useState<Role>('editor');
  const [busy, setBusy] = useState(false);
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      await api.setMember(project.id, username.trim().replace(/^@/, ''), role);
      toast(t('members.added', { name: username.trim().replace(/^@/, ''), role: t(`role.${role}`).toLowerCase() }));
      setUsername('');
      onAdded();
    } catch (err) {
      toast(err instanceof ApiError && err.status === 404 ? t('members.noSuchUser') : errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <form className="card" onSubmit={submit}>
      <div className="card-header">
        <div>
          <h3>
            <UserPlus size={18} /> {t('members.addExisting')}
          </h3>
          <p className="muted small">{t('members.addExistingHint')}</p>
        </div>
      </div>
      <div className="card-body">
        <Field label={t('auth.username')}>
          {(id) => <PersonPicker id={id} value={username} onChange={setUsername} exclude={exclude} />}
        </Field>
        <div className="row">
          <select className="select" style={{ flex: 1 }} aria-label={t('members.role')} value={role} onChange={(e) => setRole(e.target.value as Role)}>
            <option value="editor">{t('role.editor')}</option>
            <option value="reader">{t('role.reader')}</option>
          </select>
          <Button type="submit" loading={busy} disabled={!username.trim()}>
            {t('members.add')}
          </Button>
        </div>
      </div>
    </form>
  );
}
