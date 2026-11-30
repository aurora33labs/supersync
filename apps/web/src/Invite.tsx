import { useEffect, useState } from 'react';
import { ApiError, api } from './api';
import { fromSeconds } from './format';
import { errorText, t } from './i18n';
import { AuthLayout } from './Login';
import { navigate, paths } from './router';
import { toast } from './store';
import type { Instance, InviteInfo, Me } from './types';
import { Button, Callout, CenterSpinner, Field, LinkButton, PasswordInput, Segmented, usePasswordPair } from './ui';

/** Reads the secret from the URL fragment once and removes it from the address bar. */
function useSecret() {
  const [code] = useState(() => decodeURIComponent(location.hash.slice(1)));
  useEffect(() => {
    if (location.hash) history.replaceState(null, '', location.pathname);
    // Opening another link in the same tab only changes the fragment; start over with the new code.
    const reload = () => location.reload();
    window.addEventListener('hashchange', reload);
    return () => window.removeEventListener('hashchange', reload);
  }, []);
  return code;
}

export function Invite({ me, instance, onSession }: { me: Me | null; instance: Instance; onSession: () => Promise<unknown> }) {
  const code = useSecret();
  const [info, setInfo] = useState<InviteInfo | null>(null);
  const [error, setError] = useState(code ? '' : t('invite.missing'));
  const [tab, setTab] = useState<'create' | 'login'>('create');
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState('');
  const [done, setDone] = useState(false);

  useEffect(() => {
    if (code) api.lookupInvite(code).then(setInfo, (e) => setError(errorText(e)));
  }, [code]);

  async function run(action: () => Promise<string>) {
    setBusy(true);
    setFormError('');
    try {
      const to = await action();
      // Load the new session before leaving so the app opens straight into the project.
      setDone(true);
      await onSession();
      navigate(to, true);
    } catch (e) {
      setDone(false);
      setFormError(e instanceof ApiError && e.status === 401 ? t('auth.wrongCredentials') : errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const join = () =>
    run(async () => {
      const project = await api.joinInvite(code);
      toast(t('invite.joined', { name: project.name }));
      return paths.catalog(project.id);
    });

  if (error)
    return (
      <AuthLayout title={t('invite.invalid')} subtitle={error}>
        <p className="muted small" style={{ textAlign: 'center' }}>
          {t('invite.invalidHint')}
        </p>
        <LinkButton to="/" variant="primary" className="btn-block">
          {t('invite.goTo', { name: instance.name })}
        </LinkButton>
      </AuthLayout>
    );
  if (!info || done) return <CenterSpinner />;

  const role = t(`role.${info.role}`).toLowerCase();
  const title = info.project_name ? t('invite.titleProject', { name: info.project_name }) : t('invite.titleAccount', { name: instance.name });
  const subtitle = `${info.project_name ? t('invite.asRole', { role }) : t('invite.createToStart')} ${t('invite.expires', { date: fromSeconds(info.expires_at) })}`;

  return (
    <AuthLayout title={title} subtitle={subtitle}>
      {me ? (
        info.project_name ? (
          <div className="stack">
            <p className="small" style={{ textAlign: 'center' }}>
              {t('invite.signedInAs', { name: me.username })}
            </p>
            {formError && <Callout tone="danger">{formError}</Callout>}
            <Button variant="primary" size="lg" block loading={busy} onClick={join}>
              {t('invite.join', { name: info.project_name })}
            </Button>
          </div>
        ) : (
          <div className="stack">
            <Callout tone="warning">{t('invite.newAccountSignedIn', { name: me.username })}</Callout>
            <Button block onClick={() => api.logout().finally(() => location.reload())}>
              {t('nav.signOut')}
            </Button>
          </div>
        )
      ) : (
        <div className="stack">
          {info.project_name && (
            <Segmented
              block
              label={t('invite.how')}
              value={tab}
              onChange={setTab}
              options={[
                { value: 'create', label: t('invite.createAccount') },
                { value: 'login', label: t('invite.haveAccount') },
              ]}
            />
          )}
          {tab === 'create' ? (
            <CreateAccount
              busy={busy}
              error={formError}
              onSubmit={(username, name, password) =>
                run(async () => {
                  await api.acceptInvite(code, username, password, name);
                  toast(t('invite.welcome'));
                  return '/';
                })
              }
            />
          ) : (
            <SignIn
              busy={busy}
              error={formError}
              onSubmit={(username, password) =>
                run(async () => {
                  await api.login(username, password);
                  const project = await api.joinInvite(code);
                  toast(t('invite.joined', { name: project.name }));
                  return paths.catalog(project.id);
                })
              }
            />
          )}
        </div>
      )}
    </AuthLayout>
  );
}

function CreateAccount({ busy, error, onSubmit }: { busy: boolean; error: string; onSubmit: (username: string, name: string, password: string) => void }) {
  const [username, setUsername] = useState('');
  const [name, setName] = useState('');
  const pair = usePasswordPair();
  return (
    <form
      className="form"
      onSubmit={(e) => {
        e.preventDefault();
        if (pair.ready) onSubmit(username.trim(), name.trim() || username.trim(), pair.password);
      }}
    >
      <Field label={t('auth.username')} hint={t('auth.usernameHint')}>
        {(id) => <input id={id} className="input" autoFocus autoComplete="username" autoCapitalize="none" spellCheck={false} pattern="[A-Za-z0-9_\-]{3,64}" title={t('auth.usernameHint')} value={username} onChange={(e) => setUsername(e.target.value)} required />}
      </Field>
      <Field label={t('auth.displayName')} optional>
        {(id) => <input id={id} className="input" autoComplete="name" maxLength={200} value={name} onChange={(e) => setName(e.target.value)} placeholder={username || t('auth.displayNamePlaceholder')} />}
      </Field>
      {pair.fields}
      {error && <Callout tone="danger">{error}</Callout>}
      <Button type="submit" variant="primary" size="lg" block loading={busy} disabled={!pair.ready}>
        {t('invite.createAccount')}
      </Button>
    </form>
  );
}

function SignIn({ busy, error, onSubmit }: { busy: boolean; error: string; onSubmit: (username: string, password: string) => void }) {
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  return (
    <form
      className="form"
      onSubmit={(e) => {
        e.preventDefault();
        onSubmit(username.trim(), password);
      }}
    >
      <Field label={t('auth.username')}>
        {(id) => <input id={id} className="input" autoFocus autoComplete="username" autoCapitalize="none" value={username} onChange={(e) => setUsername(e.target.value)} required />}
      </Field>
      <Field label={t('auth.password')}>
        {(id) => <PasswordInput id={id} autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />}
      </Field>
      {error && <Callout tone="danger">{error}</Callout>}
      <Button type="submit" variant="primary" size="lg" block loading={busy}>
        {t('invite.signInAndJoin')}
      </Button>
    </form>
  );
}

export function Reset({ instance, onDone }: { instance: Instance; onDone: () => Promise<unknown> }) {
  const code = useSecret();
  const pair = usePasswordPair();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(code ? '' : t('reset.missing'));

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!pair.ready) return;
    setBusy(true);
    setError('');
    try {
      await api.resetPassword(code, pair.password);
      pair.clear();
      toast(t('reset.done'));
      navigate('/', true);
      await onDone();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <AuthLayout title={t('reset.title')} subtitle={t('reset.subtitle')}>
      <form className="form" onSubmit={submit}>
        {pair.fields}
        {error && <Callout tone="danger">{error}</Callout>}
        <Button type="submit" variant="primary" size="lg" block loading={busy} disabled={!pair.ready || !code}>
          {t('reset.save')}
        </Button>
        <LinkButton to="/" variant="ghost" className="btn-block">
          {t('invite.goTo', { name: instance.name })}
        </LinkButton>
      </form>
    </AuthLayout>
  );
}
