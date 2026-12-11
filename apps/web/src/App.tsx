import {
  ChevronRight,
  ChevronsUpDown,
  FolderPlus,
  Keyboard,
  Languages,
  LogOut,
  Menu as MenuIcon,
  Monitor,
  Moon,
  PanelLeft,
  Plus,
  Search,
  Settings as SettingsIcon,
  Shield,
  Star,
  Sun,
  UserRound,
} from 'lucide-react';
import { Component, useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { api, setUnauthorizedHandler } from './api';
import { Activity } from './Activity';
import { Catalog } from './Catalog';
import { Cleanup } from './Cleanup';
import { Composer } from './Composer';
import { AppContext, useApp as useAppSafe, type AppState } from './context';
import { Detail } from './Detail';
import { LOCALES, applyInstanceLocale, errorText, getLocale, setLocale, t, useLocale, type Locale } from './i18n';
import { Invite, Reset } from './Invite';
import { Login, SessionExpired, Setup, VerifyEmail } from './Login';
import { Members } from './Members';
import { NotificationsButton } from './Notifications';
import { ProjectSettings } from './ProjectSettings';
import { Link, cancelNavigation, confirmNavigation, match, navigate, paths, pendingNavigation, useLocation, type Route } from './router';
import { SharePage } from './Share';
import { Admin, CommandPalette, Later, OAuthConsent, Settings, ShortcutsDialog } from './lazy';
import { pinned, prefs, toast } from './store';
import { TemplatePicker, type TemplateKey } from './Workflow';
import { setTheme, themePreference, type ThemePreference } from './theme';
import type { Instance, Me, Project } from './types';
import { Avatar, Button, CenterSpinner, ConfirmDialog, Dialog, ErrorState, Field, IconButton, KofiButton, Menu, PageHeader, Toaster, TooltipProvider } from './ui';
import { ProjectAvatar, ProjectBanner } from './ui/projectIcons';

/** Tells people when the connection drops, so failed saves aren't a surprise. */
function OfflineBanner() {
  const [online, setOnline] = useState(() => navigator.onLine);
  useEffect(() => {
    const update = () => setOnline(navigator.onLine);
    window.addEventListener('online', update);
    window.addEventListener('offline', update);
    return () => {
      window.removeEventListener('online', update);
      window.removeEventListener('offline', update);
    };
  }, []);
  if (online) return null;
  return (
    <div className="offline-banner" role="status">
      {t('offline.banner')}
    </div>
  );
}

export function App() {
  // Re-render everything on a language change; state (drafts, uploads) stays.
  useLocale();
  return (
    <TooltipProvider>
      <OfflineBanner />
      <Root />
      <Toaster />
    </TooltipProvider>
  );
}

function Root() {
  const [instance, setInstance] = useState<Instance | null>(null);
  const [me, setMe] = useState<Me | null | undefined>(undefined);
  const [failure, setFailure] = useState<unknown>(null);
  // A session that ends mid-use asks for the password over the current screen instead of unmounting it.
  const [expired, setExpired] = useState(false);
  const { path } = useLocation();
  const route = match(path);

  const refresh = useCallback(
    () =>
      api.me().then(
        (m) => {
          setMe(m);
          setExpired(false);
        },
        () => setMe(null),
      ),
    [],
  );
  const signOut = useCallback(() => {
    setExpired(false);
    setMe(null);
  }, []);
  const boot = useCallback(() => {
    setFailure(null);
    api.instance().then((i) => {
      setInstance(i);
      applyInstanceLocale(i.language);
      document.title = i.name;
    }, setFailure);
    refresh();
  }, [refresh]);
  useEffect(() => {
    setUnauthorizedHandler(() => setExpired(true));
    boot();
  }, [boot]);

  if (failure) return <ErrorState error={failure} onRetry={boot} />;
  if (!instance || me === undefined) return <CenterSpinner />;
  if (instance.setup_required) return <Setup instance={instance} onDone={() => (boot(), navigate('/', true))} />;
  if (route.name === 'share') return <SharePage token={route.token} />;
  if (route.name === 'verify') return <VerifyEmail instance={instance} />;
  if (route.name === 'invite') return <Invite me={me} instance={instance} onSession={refresh} />;
  if (route.name === 'reset') return <Reset instance={instance} onDone={refresh} />;
  if (me === null) return <Login instance={instance} onLogin={() => (setExpired(false), refresh())} />;
  if (route.name === 'oauth')
    return (
      <Later fallback={<CenterSpinner />}>
        <OAuthConsent me={me} instance={instance} />
      </Later>
    );
  return (
    <>
      <Shell me={me} instance={instance} setInstance={setInstance} reloadMe={refresh} onLogout={signOut} />
      {expired && <SessionExpired username={me.username} onSignedIn={() => (setExpired(false), refresh())} onSignOut={signOut} />}
    </>
  );
}

function Shell({ me, instance, setInstance, reloadMe, onLogout }: { me: Me; instance: Instance; setInstance: (i: Instance) => void; reloadMe: () => Promise<unknown>; onLogout: () => void }) {
  const { path } = useLocation();
  const route = match(path);
  const [projects, setProjects] = useState<Project[] | null>(null);
  const [projectsError, setProjectsError] = useState<unknown>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [collapsed, setCollapsed] = useState(() => prefs.get('sidebar') === 'collapsed');
  const [creating, setCreating] = useState(false);
  const [palette, setPalette] = useState(false);
  const [shortcuts, setShortcuts] = useState(false);
  const pins = pinned.use();

  const reloadProjects = useCallback(() => api.projects().then(setProjects, setProjectsError), []);
  useEffect(() => {
    reloadProjects();
  }, [reloadProjects]);

  const projectId = 'project' in route ? route.project : undefined;
  const project = projects?.find((p) => p.id === projectId);

  useEffect(() => setMenuOpen(false), [path]);

  // Global shortcuts: Ctrl/⌘+K palette, "?" help, "[" sidebar.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setPalette((o) => !o);
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if ((e.target as HTMLElement).closest('input, textarea, select, [contenteditable], [role="dialog"]')) return;
      if (e.key === '?') setShortcuts(true);
      else if (e.key === '[') toggleCollapsed();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  function toggleCollapsed() {
    setCollapsed((c) => {
      prefs.set('sidebar', c ? 'open' : 'collapsed');
      return !c;
    });
  }

  async function logout() {
    await api.logout().catch(() => {});
    onLogout();
  }

  const app: AppState = useMemo(
    () => ({
      me,
      instance,
      projects,
      reloadProjects,
      reloadMe,
      setInstance,
      openPalette: () => setPalette(true),
      openShortcuts: () => setShortcuts(true),
      createProject: () => setCreating(true),
      signOut: onLogout,
    }),
    [me, instance, projects, reloadProjects, reloadMe, setInstance, onLogout],
  );

  // Projects an administrator only reaches through admin access stay off the sidebar unless
  // pinned or open; the projects page lists them apart.
  const sorted = (projects ?? []).filter((p) => !p.admin_view || pins.includes(p.id) || p.id === projectId);
  const pinnedProjects = sorted.filter((p) => pins.includes(p.id));
  const otherProjects = sorted.filter((p) => !pins.includes(p.id));

  return (
    <AppContext.Provider value={app}>
      <div className={`shell ${collapsed ? 'collapsed' : ''} ${menuOpen ? 'menu-open' : ''}`}>
        <aside className="sidebar" aria-label={t('nav.sidebar')}>
          <div className="sidebar-top">
            <Link to="/" className="brand" title={instance.name}>
              <LogoMark />
              <span className="brand-name truncate">{instance.name}</span>
            </Link>
            <IconButton className="collapse-toggle" size="sm" icon={PanelLeft} label={collapsed ? t('nav.expand') : t('nav.collapse')} shortcut="[" onClick={toggleCollapsed} />
          </div>
          <button className="search-trigger" onClick={() => setPalette(true)}>
            <Search size={17} aria-hidden />
            <span>{t('palette.search')}</span>
            <span className="sr-only">{t('palette.open')}</span>
            <kbd className="kbd">{isMac ? '⌘K' : 'Ctrl K'}</kbd>
          </button>

          <div className="projects-scroll">
            {pinnedProjects.length > 0 && (
              <nav className="nav-section" aria-label={t('nav.pinned')}>
                <div className="nav-heading">
                  <span>{t('nav.pinned')}</span>
                </div>
                {pinnedProjects.map((p) => (
                  <ProjectLink key={p.id} project={p} active={p.id === projectId} />
                ))}
              </nav>
            )}
            <nav className="nav-section" aria-label={t('nav.projects')}>
              <div className="nav-heading">
                <span>{t('nav.projects')}</span>
                {me.scope === 'session' && <IconButton size="sm" icon={Plus} label={t('project.new')} onClick={() => setCreating(true)} />}
              </div>
              {projects === null && !projectsError && <span className="nav-link muted">{t('common.loading')}</span>}
              {projectsError != null && <span className="nav-link error-text">{errorText(projectsError)}</span>}
              {otherProjects.map((p) => (
                <ProjectLink key={p.id} project={p} active={p.id === projectId} />
              ))}
              {projects?.length === 0 && (
                <button className="nav-link" onClick={() => setCreating(true)} style={{ border: 0, background: 'none' }}>
                  <FolderPlus size={18} />
                  <span className="label">{t('project.create')}</span>
                </button>
              )}
            </nav>
          </div>

          <div className="sidebar-bottom">
            <nav className="nav-section">
              <Link to={paths.settings} className={`nav-link ${route.name === 'settings' ? 'active' : ''}`} title={t('nav.settings')}>
                <SettingsIcon size={18} />
                <span className="label">{t('nav.settings')}</span>
              </Link>
              {me.admin && (
                <Link to={paths.admin} className={`nav-link ${route.name === 'admin' ? 'active' : ''}`} title={t('nav.admin')}>
                  <Shield size={18} />
                  <span className="label">{t('nav.admin')}</span>
                </Link>
              )}
            </nav>
            {instance.show_support && !collapsed && <KofiButton />}
            <UserMenu me={me} onLogout={logout} onShortcuts={() => setShortcuts(true)} />
          </div>
        </aside>
        {menuOpen && <div className="scrim" onClick={() => setMenuOpen(false)} />}

        <div className="main">
          <header className="topbar">
            <IconButton className="menu-toggle" icon={MenuIcon} label={t('nav.menu')} onClick={() => setMenuOpen(!menuOpen)} />
            <Breadcrumbs route={route} project={project} />
            <span className="topbar-end">
              {me.scope === 'session' && <NotificationsButton />}
            </span>
            <IconButton className="hide-sm" icon={Keyboard} label={t('shortcuts.title')} shortcut="?" onClick={() => setShortcuts(true)} />
          </header>
          <main className="content" id="main">
            <Boundary key={path}>
              <Later fallback={<CenterSpinner />}>
                <Page route={route} project={project} projects={projects} projectId={projectId} />
              </Later>
            </Boundary>
          </main>
        </div>
        {creating && <NewProject onClose={() => setCreating(false)} />}
        <Later>
          {palette && <CommandPalette onClose={() => setPalette(false)} />}
          {shortcuts && <ShortcutsDialog onClose={() => setShortcuts(false)} />}
        </Later>
        <NavigationPrompt />
      </div>
    </AppContext.Provider>
  );
}

const isMac = /Mac|iPhone|iPad/.test(navigator.platform);

export function LogoMark({ large }: { large?: boolean }) {
  const size = large ? 24 : 16;
  return (
    <span className={`logo-mark ${large ? 'lg' : ''}`} aria-hidden>
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2.4} strokeLinecap="square" strokeLinejoin="miter">
        <path d="M17.5 6H8.5L6.5 8V10L8.5 12H15.5L17.5 14V16L15.5 18H6.5" />
      </svg>
    </span>
  );
}

function ProjectLink({ project, active }: { project: Project; active: boolean }) {
  return (
    <Link to={paths.catalog(project.id)} className={`nav-link ${active ? 'active' : ''}`} title={project.name} aria-current={active ? 'page' : undefined}>
      <ProjectAvatar project={project} />
      <span className="label">{project.name}</span>
      {project.admin_view ? <span className="meta">{t('nav.adminBadge')}</span> : project.role !== 'owner' && <span className="meta">{t(`role.${project.role}`)}</span>}
    </Link>
  );
}

function Page({ route, project, projects, projectId }: { route: Route; project?: Project; projects: Project[] | null; projectId?: string }) {
  if (route.name === 'settings') return <Settings />;
  if (route.name === 'admin') return <Admin />;
  if (route.name === 'home') return projects === null ? <CenterSpinner /> : projects.length === 0 ? <Welcome /> : <ProjectGrid projects={projects} />;
  if (projectId && projects && !project)
    return (
      <div className="page narrow">
        <ErrorState error={new Error(t('project.notFound'))} />
      </div>
    );
  if (!project) return <CenterSpinner />;
  switch (route.name) {
    case 'catalog':
      return <Catalog project={project} />;
    case 'activity':
      return <Activity project={project} />;
    case 'cleanup':
      return <Cleanup project={project} />;
    case 'members':
      return <Members project={project} />;
    case 'project-settings':
      return <ProjectSettings project={project} />;
    case 'new':
      return <Composer project={project} />;
    case 'edit':
      return <Composer project={project} itemId={route.item} />;
    case 'item':
      return <Detail project={project} itemId={route.item} />;
    default:
      return null;
  }
}

function ProjectGrid({ projects }: { projects: Project[] }) {
  const { me, createProject } = useAppSafe();
  const pins = pinned.use();
  const mine = projects.filter((p) => !p.admin_view);
  const others = projects.filter((p) => p.admin_view);
  const sorted = [...mine.filter((p) => pins.includes(p.id)), ...mine.filter((p) => !pins.includes(p.id))];
  return (
    <div className="page">
      <PageHeader
        title={t('home.title')}
        description={t('home.description')}
        actions={
          me.scope === 'session' && (
            <Button variant="primary" icon={FolderPlus} onClick={createProject}>
              {t('project.new')}
            </Button>
          )
        }
      />
      <ProjectCards projects={sorted} pins={pins} />
      {others.length > 0 && (
        <section className="stack" style={{ marginTop: 'var(--space-8)' }} aria-labelledby="admin-projects">
          <div>
            <h2 id="admin-projects" className="section-title">
              {t('home.adminProjects')}
            </h2>
            <p className="muted small">{t('home.adminProjectsHint')}</p>
          </div>
          <ProjectCards projects={others} pins={pins} />
        </section>
      )}
    </div>
  );
}

function ProjectCards({ projects, pins }: { projects: Project[]; pins: string[] }) {
  return (
    <ul className="item-grid project-grid">
      {projects.map((p) => (
        <li key={p.id} className="item-card project-card">
          <Link to={paths.catalog(p.id)} className="item-card-link">
            <ProjectBanner project={p} />
            <span className="item-info">
              <span className="item-title truncate" title={p.name}>
                {p.name}
              </span>
              <span className="item-meta">
                <span>{p.admin_view ? t('project.adminAccess') : t(`role.${p.role}`)}</span>
                {pins.includes(p.id) && (
                  <>
                    <span className="dot" aria-hidden>
                      ·
                    </span>
                    <span className="nowrap">
                      <Star size={13} aria-hidden /> {t('project.pinned')}
                    </span>
                  </>
                )}
              </span>
            </span>
          </Link>
        </li>
      ))}
    </ul>
  );
}

function Welcome() {
  const { me, createProject, instance } = useAppSafe();
  return (
    <div className="page narrow" style={{ paddingTop: '12vh' }}>
      <div className="stack" style={{ justifyItems: 'center', textAlign: 'center' }}>
        <LogoMark large />
        <h1>{t('welcome.title', { name: instance.name })}</h1>
        <p className="muted" style={{ maxWidth: '48ch' }}>
          {me.scope === 'session' ? t('welcome.body') : t('welcome.agent')}
        </p>
        {me.scope === 'session' && (
          <Button variant="primary" size="lg" icon={FolderPlus} onClick={createProject}>
            {t('project.create')}
          </Button>
        )}
      </div>
      {me.scope === 'session' && (
        <ol className="steps" aria-label={t('welcome.stepsLabel')}>
          <li>
            <span className="step-number" aria-hidden>
              1
            </span>
            <strong>{t('welcome.step1')}</strong>
            <span className="muted small">{t('welcome.step1Hint')}</span>
          </li>
          <li>
            <span className="step-number" aria-hidden>
              2
            </span>
            <strong>{t('welcome.step2')}</strong>
            <span className="muted small">{t('welcome.step2Hint')}</span>
            <Link to={`${paths.settings}?tab=agents`}>{t('welcome.step2Link')}</Link>
          </li>
          <li>
            <span className="step-number" aria-hidden>
              3
            </span>
            <strong>{t('welcome.step3')}</strong>
            <span className="muted small">{t('welcome.step3Hint')}</span>
          </li>
        </ol>
      )}
    </div>
  );
}

function UserMenu({ me, onLogout, onShortcuts }: { me: Me; onLogout: () => void; onShortcuts: () => void }) {
  const locale = useLocale();
  const [theme, setThemeState] = useState<ThemePreference>(themePreference);
  const chooseTheme = (value: ThemePreference) => {
    setTheme(value);
    setThemeState(value);
  };
  return (
    <Menu
      side="top"
      align="start"
      trigger={
        <button className="user-button">
          <Avatar id={me.id} name={me.display_name || me.username} round size={32} />
          <span className="who">
            <strong>{me.display_name || me.username}</strong>
            <span>@{me.username}</span>
          </span>
          <span className="sr-only">{t('nav.account')}</span>
          <ChevronsUpDown size={17} className="muted" aria-hidden />
        </button>
      }
      items={[
        { label: t('settings.profile'), icon: UserRound, to: `${paths.settings}?tab=profile` },
        { label: t('nav.settings'), icon: SettingsIcon, to: paths.settings },
        'separator',
        { heading: t('settings.theme') },
        { label: t('theme.system'), icon: Monitor, checked: theme === 'system', onSelect: () => chooseTheme('system') },
        { label: t('theme.light'), icon: Sun, checked: theme === 'light', onSelect: () => chooseTheme('light') },
        { label: t('theme.dark'), icon: Moon, checked: theme === 'dark', onSelect: () => chooseTheme('dark') },
        'separator',
        { heading: t('settings.language') },
        ...(Object.keys(LOCALES) as Locale[]).map((l) => ({ label: LOCALES[l], icon: Languages, checked: l === locale, onSelect: () => setLocale(l) })),
        'separator',
        { label: t('shortcuts.title'), icon: Keyboard, shortcut: '?', onSelect: onShortcuts },
        { label: t('nav.signOut'), icon: LogOut, onSelect: onLogout, danger: true },
      ]}
    />
  );
}

function NewProject({ onClose }: { onClose: () => void }) {
  const { reloadProjects } = useAppSafe();
  const [name, setName] = useState('');
  const [template, setTemplate] = useState<TemplateKey>('basic');
  const [busy, setBusy] = useState(false);
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const created = await api.createProject(name.trim(), { template, locale: getLocale() });
      await reloadProjects();
      onClose();
      toast(t('project.created', { name: created.name }));
      navigate(paths.catalog(created.id));
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={t('project.new')} description={t('project.newHint')} onClose={onClose}>
      <form className="form" onSubmit={submit}>
        <Field label={t('project.name')}>
          {(id) => <input id={id} className="input" value={name} maxLength={200} onChange={(e) => setName(e.target.value)} placeholder={t('project.namePlaceholder')} autoFocus required />}
        </Field>
        <fieldset className="template-fieldset">
          <legend className="field-label">{t('project.workflow')}</legend>
          <p className="muted small">{t('project.workflowHint')}</p>
          <TemplatePicker value={template} onChange={setTemplate} />
        </fieldset>
        <div className="form-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" loading={busy} disabled={!name.trim()}>
            {t('project.create')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function Breadcrumbs({ route, project }: { route: Route; project?: Project }) {
  const top: Partial<Record<Route['name'], string>> = { settings: t('nav.settings'), admin: t('nav.admin') };
  if (top[route.name])
    return (
      <nav className="crumbs" aria-label={t('nav.breadcrumbs')}>
        <span>{top[route.name]}</span>
      </nav>
    );
  if (!project) return <span className="crumbs" />;
  const leaf: Partial<Record<Route['name'], string>> = {
    activity: t('nav.activity'),
    cleanup: t('cleanup.title'),
    members: t('nav.members'),
    'project-settings': t('nav.projectSettings'),
    new: t('composer.new'),
    item: t('item.publication'),
    edit: t('common.edit'),
  };
  return (
    <nav className="crumbs" aria-label={t('nav.breadcrumbs')}>
      <Link to={paths.catalog(project.id)} className="truncate">
        {project.name}
      </Link>
      {route.name === 'edit' && (
        <>
          <ChevronRight size={16} aria-hidden />
          <Link to={paths.item(project.id, route.item)}>{t('item.publication')}</Link>
        </>
      )}
      {leaf[route.name] && (
        <>
          <ChevronRight size={16} aria-hidden />
          <span>{leaf[route.name]}</span>
        </>
      )}
      <PinnedStar project={project} />
    </nav>
  );
}
function PinnedStar({ project }: { project: Project }) {
  const pins = pinned.use();
  return pins.includes(project.id) ? <Star size={15} fill="currentColor" style={{ color: 'var(--highlight)' }} aria-label={t('project.pinned')} /> : null;
}

/** Asks before an in-app navigation drops unsaved work (see setNavigationGuard). */
function NavigationPrompt() {
  const pending = pendingNavigation.use();
  if (!pending) return null;
  return <ConfirmDialog title={t('nav.leaveTitle')} description={pending.reason} confirmLabel={t('nav.leave')} onConfirm={confirmNavigation} onClose={cancelNavigation} />;
}

/** Keeps one broken screen from blanking the whole app. */
class Boundary extends Component<{ children: ReactNode }, { error: unknown }> {
  state = { error: null as unknown };
  static getDerivedStateFromError(error: unknown) {
    return { error };
  }
  render() {
    return this.state.error ? (
      <div className="page narrow">
        <ErrorState error={this.state.error} onRetry={() => this.setState({ error: null })} />
      </div>
    ) : (
      this.props.children
    );
  }
}
