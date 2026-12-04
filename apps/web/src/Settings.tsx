import * as Tabs from '@radix-ui/react-tabs';
import { Bot, History, KeyRound, Laptop, Monitor, Moon, Palette, Pencil, Smartphone, Sun, Terminal, UserRound, UserX } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { useApp } from './context';
import { fromSeconds, fullDate, when } from './format';
import { LOCALES, errorText, has, setLocale, t, tn, useLocale, type Locale } from './i18n';
import { Link, navigate, paths, useLocation } from './router';
import { ConnectedApps } from './OAuth';
import { EmailCard, SecurityLogCard, SsoCard, TwoStepCard } from './Security';
import { toast } from './store';
import { setTheme, themePreference, type ThemePreference } from './theme';
import type { TokenEvent, TokenInfo } from './types';
import { Avatar, Button, Callout, ConfirmDialog, CopyField, Dialog, EmptyState, ErrorState, Field, IconButton, PageHeader, PasswordInput, Segmented, Skeleton, usePasswordPair } from './ui';

const TABS = ['profile', 'security', 'agents', 'appearance'] as const;
type Tab = (typeof TABS)[number];

export function Settings() {
  const { me } = useApp();
  const { query } = useLocation();
  const requested = query.get('tab') as Tab | null;
  const tab: Tab = requested && TABS.includes(requested) ? requested : me.scope === 'session' ? 'profile' : 'appearance';
  const setTab = (next: string) => navigate(`${paths.settings}?tab=${next}`, true);

  return (
    <div className="page narrow">
      <PageHeader title={t('nav.settings')} description={t('settings.description')} />
      <Tabs.Root value={tab} onValueChange={setTab}>
        <Tabs.List className="tabs-list" aria-label={t('nav.settings')}>
          {me.scope === 'session' && (
            <>
              <Tabs.Trigger value="profile">
                <UserRound size={17} /> {t('settings.profile')}
              </Tabs.Trigger>
              <Tabs.Trigger value="security">
                <KeyRound size={17} /> {t('settings.security')}
              </Tabs.Trigger>
              <Tabs.Trigger value="agents">
                <Bot size={17} /> {t('settings.agents')}
              </Tabs.Trigger>
            </>
          )}
          <Tabs.Trigger value="appearance">
            <Palette size={17} /> {t('settings.appearance')}
          </Tabs.Trigger>
        </Tabs.List>
        <Tabs.Content value="profile" className="tabs-content stack-lg">
          <ProfileCard />
          <EmailCard />
        </Tabs.Content>
        <Tabs.Content value="security" className="tabs-content stack-lg">
          <PasswordCard />
          <TwoStepCard />
          <SsoCard />
          <SessionsCard />
          <SecurityLogCard />
          <CloseAccountCard />
        </Tabs.Content>
        <Tabs.Content value="agents" className="tabs-content stack-lg">
          <ConnectedApps />
          <AgentsCard />
        </Tabs.Content>
        <Tabs.Content value="appearance" className="tabs-content">
          <AppearanceCard />
        </Tabs.Content>
      </Tabs.Root>
    </div>
  );
}

function ProfileCard() {
  const { me, reloadMe } = useApp();
  const [name, setName] = useState(me.display_name);
  const [username, setUsername] = useState(me.username);
  const [busy, setBusy] = useState(false);
  const changed = name.trim() !== me.display_name || username.trim() !== me.username;
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      await api.updateMe({
        display_name: name.trim() !== me.display_name ? name.trim() : undefined,
        username: username.trim() !== me.username ? username.trim() : undefined,
      });
      await reloadMe();
      toast(t('settings.profileSaved'));
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <form className="card" onSubmit={submit}>
      <div className="card-body">
        <div className="row" style={{ gap: 16 }}>
          <Avatar id={me.id} name={name || me.username} size={56} round />
          <div>
            <strong>{me.display_name}</strong>
            <p className="muted small">
              @{me.username}
              {me.admin && ` · ${t('settings.administrator')}`}
            </p>
          </div>
        </div>
        <Field label={t('auth.displayName')} hint={t('settings.displayNameHint')}>
          {(id) => <input id={id} className="input" maxLength={200} value={name} onChange={(e) => setName(e.target.value)} required />}
        </Field>
        <Field label={t('auth.username')} hint={t('settings.usernameHint')}>
          {(id) => (
            <input id={id} className="input" value={username} onChange={(e) => setUsername(e.target.value)} autoCapitalize="none" autoComplete="username" spellCheck={false} pattern="[A-Za-z0-9_\-]{3,64}" maxLength={64} required />
          )}
        </Field>
      </div>
      <div className="card-footer">
        <Button type="submit" variant="primary" loading={busy} disabled={!name.trim() || !username.trim() || !changed}>
          {t('common.save')}
        </Button>
      </div>
    </form>
  );
}

function PasswordCard() {
  const [current, setCurrent] = useState('');
  const [revokeTokens, setRevokeTokens] = useState(true);
  const pair = usePasswordPair();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!pair.ready) return;
    setBusy(true);
    setError('');
    try {
      await api.changePassword(current, pair.password, revokeTokens);
      setCurrent('');
      pair.clear();
      toast(t('settings.passwordChanged'));
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }
  return (
    <form className="card" onSubmit={submit}>
      <div className="card-header">
        <div>
          <h2>{t('settings.password')}</h2>
          <p className="muted small">{t('settings.passwordHint')}</p>
        </div>
      </div>
      <div className="card-body">
        <Field label={t('settings.currentPassword')}>
          {(id) => <PasswordInput id={id} autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.target.value)} required />}
        </Field>
        {pair.fields}
        <label className="checkbox">
          <input type="checkbox" checked={revokeTokens} onChange={(e) => setRevokeTokens(e.target.checked)} />
          <span>
            <strong>{t('settings.revokeTokensToo')}</strong>
            <br />
            <span className="muted">{t('settings.revokeTokensHint')}</span>
          </span>
        </label>
        {error && <Callout tone="danger">{error}</Callout>}
      </div>
      <div className="card-footer">
        <Button type="submit" variant="primary" loading={busy} disabled={!pair.ready || !current}>
          {t('settings.changePassword')}
        </Button>
      </div>
    </form>
  );
}

/** Closing the account: publications stay under "Deleted user"; everything personal goes. */
function CloseAccountCard() {
  const { me, signOut } = useApp();
  const [open, setOpen] = useState(false);
  const [password, setPassword] = useState('');
  return (
    <section className="card danger-zone">
      <div className="card-header">
        <div>
          <h2>{t('settings.closeAccount')}</h2>
          <p className="muted small">{t('settings.closeAccountHint')}</p>
        </div>
      </div>
      <div className="card-footer">
        <Button variant="danger-ghost" icon={UserX} onClick={() => setOpen(true)}>
          {t('settings.closeAccount')}
        </Button>
      </div>
      {open && (
        <ConfirmDialog
          title={t('settings.closeAccountTitle')}
          description={t('settings.closeAccountConfirm')}
          confirmLabel={t('settings.closeAccount')}
          confirmText={me.username}
          onConfirm={async () => {
            await api.deleteMe(password);
            signOut();
          }}
          onClose={() => (setOpen(false), setPassword(''))}
        >
          <Field label={t('auth.password')}>
            {(id) => <PasswordInput id={id} autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />}
          </Field>
        </ConfirmDialog>
      )}
    </section>
  );
}

/** A short, human label from a user agent: "Firefox on Linux". */
export function deviceLabel(agent: string | null): string {
  if (!agent) return t('settings.unknownDevice');
  const browser = /Edg\//.test(agent) ? 'Edge' : /Firefox\//.test(agent) ? 'Firefox' : /Chrome\//.test(agent) ? 'Chrome' : /Safari\//.test(agent) ? 'Safari' : /curl|reqwest|supersync/i.test(agent) ? 'CLI' : t('settings.browser');
  const os = /Android/.test(agent) ? 'Android' : /iPhone|iPad/.test(agent) ? 'iOS' : /Mac OS X/.test(agent) ? 'macOS' : /Windows/.test(agent) ? 'Windows' : /Linux/.test(agent) ? 'Linux' : '';
  return os ? t('settings.deviceOn', { browser, os }) : browser;
}

function useTokens() {
  const [tokens, setTokens] = useState<TokenInfo[] | null>(null);
  const load = useCallback(() => api.tokens().then(setTokens, (e) => toast(errorText(e), 'error')), []);
  useEffect(() => {
    load();
  }, [load]);
  return { tokens, load };
}

function SessionsCard() {
  const { tokens, load } = useTokens();
  const [revoking, setRevoking] = useState<TokenInfo | null>(null);
  const sessions = tokens?.filter((x) => x.scope === 'session') ?? [];
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h2>{t('settings.sessions')}</h2>
          <p className="muted small">{t('settings.sessionsHint')}</p>
        </div>
      </div>
      <div className="list" style={{ marginTop: 12 }}>
        {tokens === null && (
          <div className="list-row">
            <Skeleton width="50%" />
          </div>
        )}
        {sessions.map((s) => {
          const mobile = /Android|iPhone|iPad/.test(s.user_agent ?? '');
          const Icon = mobile ? Smartphone : /curl|reqwest|supersync/i.test(s.user_agent ?? '') ? Terminal : Laptop;
          return (
            <div key={s.id} className="list-row">
              <span className="empty-icon" style={{ width: 36, height: 36, margin: 0 }}>
                <Icon size={19} />
              </span>
              <div className="list-row-main">
                <strong>
                  {deviceLabel(s.user_agent)}
                  {s.current && <span className="badge badge-ok" style={{ marginLeft: 8 }}>{t('settings.thisSession')}</span>}
                </strong>
                <span>
                  {s.last_ip ?? '—'} · {s.last_used_at ? t('settings.lastUsed', { when: when(new Date(s.last_used_at * 1000).toISOString()) }) : t('settings.signedIn', { when: fullDate(s.created_at) })}
                </span>
              </div>
              {!s.current && (
                <Button size="sm" onClick={() => setRevoking(s)}>
                  {t('settings.signOutSession')}
                </Button>
              )}
            </div>
          );
        })}
      </div>
      {revoking && (
        <ConfirmDialog
          title={t('settings.signOutSessionTitle')}
          description={t('settings.signOutSessionHint', { device: deviceLabel(revoking.user_agent) })}
          confirmLabel={t('settings.signOutSession')}
          onConfirm={async () => {
            await api.revokeToken(revoking.id);
            toast(t('settings.sessionClosed'));
            load();
          }}
          onClose={() => setRevoking(null)}
        />
      )}
    </section>
  );
}

function AgentsCard() {
  const { projects } = useApp();
  const list = projects ?? [];
  const writable = list.filter((p) => p.role !== 'reader');
  const { tokens, load } = useTokens();
  // '' means every project the user belongs to.
  const [project, setProject] = useState('');
  const [scope, setScope] = useState<'write' | 'read'>('write');
  const [label, setLabel] = useState('Claude Code');
  const [days, setDays] = useState(90);
  const [created, setCreated] = useState<{ token: string; project: string; label: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [revoking, setRevoking] = useState<TokenInfo | null>(null);
  const [renaming, setRenaming] = useState<TokenInfo | null>(null);
  const [history, setHistory] = useState<TokenInfo | null>(null);

  const canWriteTo = project === '' ? writable.length > 0 : writable.some((p) => p.id === project);
  async function create(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const result = await api.createToken(project || null, scope, label.trim(), days);
      setCreated({ token: result.token, project, label: label.trim() });
      load();
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  const projectName = (id: string | null) => (id === null ? t('settings.allProjects') : (list.find((p) => p.id === id)?.name ?? '—'));
  const agents = tokens?.filter((x) => x.scope !== 'session') ?? [];

  return (
    <div className="stack-lg">
      <section className="card">
        <div className="card-header">
          <div>
            <h2>{t('settings.connectAgents')}</h2>
            <p className="muted small">{t('settings.connectHint')}</p>
          </div>
        </div>
        <div className="card-body">
          {list.length === 0 ? (
            <Callout>{t('settings.createProjectFirst')}</Callout>
          ) : created ? (
            <div className="stack">
              <Callout tone="warning">{t('settings.tokenCreated', { label: created.label })}</Callout>
              <ConnectSnippets token={created.token} project={created.project} />
              <div>
                <Button variant="primary" onClick={() => setCreated(null)}>
                  {t('common.done')}
                </Button>
              </div>
            </div>
          ) : (
            <form className="form" onSubmit={create}>
              <div className="form-row">
                <Field label={t('settings.tokenName')}>
                  {(id) => <input id={id} className="input" value={label} maxLength={200} onChange={(e) => setLabel(e.target.value)} required />}
                </Field>
                <Field label={t('settings.tokenProject')}>
                  {(id) => (
                    <select id={id} className="select" value={project} onChange={(e) => setProject(e.target.value)}>
                      <option value="">{t('settings.allMyProjects')}</option>
                      {list.map((p) => (
                        <option key={p.id} value={p.id}>
                          {p.role === 'reader' ? `${p.name} (${t('role.reader').toLowerCase()})` : p.name}
                        </option>
                      ))}
                    </select>
                  )}
                </Field>
                <Field label={t('settings.tokenScope')}>
                  {(id) => (
                    <select id={id} className="select" value={scope} onChange={(e) => setScope(e.target.value as 'write' | 'read')}>
                      <option value="write" disabled={!canWriteTo}>
                        {t('scope.write')}
                      </option>
                      <option value="read">{t('scope.read')}</option>
                    </select>
                  )}
                </Field>
                <Field label={t('settings.tokenExpiry')}>
                  {(id) => (
                    <select id={id} className="select" value={days} onChange={(e) => setDays(Number(e.target.value))}>
                      {[7, 30, 90, 365].map((d) => (
                        <option key={d} value={d}>
                          {tn('settings.days', d)}
                        </option>
                      ))}
                    </select>
                  )}
                </Field>
              </div>
              <div>
                <Button type="submit" variant="primary" icon={Bot} loading={busy} disabled={!label.trim() || (scope === 'write' && !canWriteTo)}>
                  {t('settings.createToken')}
                </Button>
              </div>
            </form>
          )}
        </div>
      </section>

      <section className="card">
        <div className="card-header">
          <div>
            <h2>{t('settings.activeTokens')}</h2>
            <p className="muted small">{t('settings.activeTokensHint')}</p>
          </div>
        </div>
        <div className="list" style={{ marginTop: 12 }}>
          {tokens === null && (
            <div className="list-row">
              <Skeleton width="50%" />
            </div>
          )}
          {tokens && agents.length === 0 && <EmptyState plain icon={Bot} title={t('settings.noTokens')} />}
          {agents.map((x) => (
            <div key={x.id} className="list-row token-row">
              <span className="empty-icon" style={{ width: 36, height: 36, margin: 0 }}>
                <Bot size={19} />
              </span>
              <div className="list-row-main">
                <strong>{x.label}</strong>
                <span>
                  {t(`scope.${x.scope as 'read' | 'write'}`)} · {projectName(x.project_id)} · {x.last_used_at ? t('settings.lastUsed', { when: when(new Date(x.last_used_at * 1000).toISOString()) }) : t('settings.neverUsed')} · {t('settings.expires', { date: fromSeconds(x.expires_at) })}
                </span>
              </div>
              <div className="row" style={{ gap: 4 }}>
                <IconButton size="sm" icon={History} label={t('settings.tokenActivity', { label: x.label })} onClick={() => setHistory(x)} />
                <IconButton size="sm" icon={Pencil} label={t('settings.renameToken', { label: x.label })} onClick={() => setRenaming(x)} />
                <Button size="sm" variant="danger-ghost" onClick={() => setRevoking(x)}>
                  {t('settings.revoke')}
                </Button>
              </div>
            </div>
          ))}
        </div>
      </section>
      {revoking && (
        <ConfirmDialog
          title={t('settings.revokeTitle', { label: revoking.label })}
          description={t('settings.revokeHint')}
          confirmLabel={t('settings.revoke')}
          onConfirm={async () => {
            await api.revokeToken(revoking.id);
            toast(t('settings.revoked', { label: revoking.label }));
            load();
          }}
          onClose={() => setRevoking(null)}
        />
      )}
      {renaming && <RenameToken token={renaming} onDone={() => (setRenaming(null), load())} onClose={() => setRenaming(null)} />}
      {history && <TokenHistory token={history} onClose={() => setHistory(null)} />}
    </div>
  );
}

function RenameToken({ token, onDone, onClose }: { token: TokenInfo; onDone: () => void; onClose: () => void }) {
  const [label, setLabel] = useState(token.label);
  const [busy, setBusy] = useState(false);
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      await api.renameToken(token.id, label.trim());
      toast(t('settings.tokenRenamed'));
      onDone();
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={t('settings.renameToken', { label: token.label })} onClose={onClose}>
      <form className="form" onSubmit={submit}>
        <Field label={t('settings.tokenName')}>
          {(id) => <input id={id} className="input" value={label} maxLength={200} onChange={(e) => setLabel(e.target.value)} autoFocus required />}
        </Field>
        <div className="form-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" loading={busy} disabled={!label.trim() || label.trim() === token.label}>
            {t('common.save')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** The latest actions of one agent token, with links to what it touched. */
function TokenHistory({ token, onClose }: { token: TokenInfo; onClose: () => void }) {
  const [events, setEvents] = useState<TokenEvent[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  useEffect(() => {
    api.tokenEvents(token.id).then(setEvents, setError);
  }, [token.id]);
  return (
    <Dialog wide title={t('settings.tokenActivity', { label: token.label })} description={t('settings.tokenActivityHint')} onClose={onClose}>
      {error != null && <ErrorState error={error} />}
      {events === null && error == null && <Skeleton height={40} />}
      {events?.length === 0 && <EmptyState plain icon={History} title={t('settings.tokenNoActivity')} />}
      {events && events.length > 0 && (
        <ol className="timeline">
          {events.map((e) => {
            const action = `activity.action.${e.action}`;
            return (
              <li key={e.seq}>
                <span className="timeline-text">
                  {has(action) ? t(action) : e.action}{' '}
                  {e.item_id ? (
                    <Link to={paths.item(e.project_id, e.item_id)} onClick={onClose} className="timeline-link">
                      {t('activity.aPublication')}
                    </Link>
                  ) : null}{' '}
                  <span className="muted">· {e.project_name}</span>
                </span>
                <time className="muted xsmall nowrap" dateTime={e.created_at} title={fullDate(e.created_at)}>
                  {when(e.created_at)}
                </time>
              </li>
            );
          })}
        </ol>
      )}
    </Dialog>
  );
}

type Client = 'claude' | 'codex' | 'json' | 'cli';
const CLIENT_NAMES: Record<Client, string> = { claude: 'Claude Code', codex: 'Codex', json: 'JSON', cli: 'CLI' };

/** Ready-to-paste setup for each client; the token only lives in this component until "Done". */
export function connectSnippets(origin: string, token: string, project: string): Record<Client, string> {
  const url = `${origin}/mcp`;
  return {
    claude: `claude mcp add --transport http --scope user supersync ${url} --header "Authorization: Bearer ${token}"`,
    codex: `# ~/.codex/config.toml\n[mcp_servers.supersync]\nurl = "${url}"\nhttp_headers = { Authorization = "Bearer ${token}" }`,
    json: JSON.stringify({ mcpServers: { supersync: { type: 'http', url, headers: { Authorization: `Bearer ${token}` } } } }, null, 2),
    cli: `# ~/.config/supersync/agent.env\nSUPERSYNC_SERVER=${origin}\nSUPERSYNC_TOKEN=${token}${project ? `\nSUPERSYNC_PROJECT=${project}` : ''}`,
  };
}

function ConnectSnippets({ token, project }: { token: string; project: string }) {
  const [client, setClient] = useState<Client>('claude');
  const snippets = connectSnippets(location.origin, token, project);
  return (
    <div className="stack">
      <Segmented label={t('settings.client')} value={client} onChange={setClient} options={(Object.keys(CLIENT_NAMES) as Client[]).map((c) => ({ value: c, label: CLIENT_NAMES[c] }))} />
      <CopyField label={CLIENT_NAMES[client]} value={snippets[client]} multiline />
      <p className="muted small">{t(`settings.clientHint.${client}`)}</p>
    </div>
  );
}

function AppearanceCard() {
  const locale = useLocale();
  const [theme, setThemeState] = useState<ThemePreference>(themePreference);
  return (
    <section className="card">
      <div className="card-body">
        <Field label={t('settings.theme')} hint={t('settings.themeHint')}>
          {() => (
            <Segmented
              label={t('settings.theme')}
              value={theme}
              onChange={(v) => {
                setTheme(v);
                setThemeState(v);
              }}
              options={[
                { value: 'system', label: t('theme.system'), icon: Monitor },
                { value: 'light', label: t('theme.light'), icon: Sun },
                { value: 'dark', label: t('theme.dark'), icon: Moon },
              ]}
            />
          )}
        </Field>
        <Field label={t('settings.language')} hint={t('settings.languageHint')}>
          {(id) => (
            <select id={id} className="select" style={{ maxWidth: 240 }} value={locale} onChange={(e) => setLocale(e.target.value as Locale)}>
              {(Object.keys(LOCALES) as Locale[]).map((l) => (
                <option key={l} value={l}>
                  {LOCALES[l]}
                </option>
              ))}
            </select>
          )}
        </Field>
      </div>
    </section>
  );
}

