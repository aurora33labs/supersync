import { KeyRound, Languages } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';
import { ApiError, api } from './api';
import { LogoMark } from './App';
import { LOCALES, errorText, has, setLocale, t, useLocale, type Locale } from './i18n';
import type { Instance } from './types';
import { Button, Callout, Dialog, Field, Menu, PasswordInput, usePasswordPair } from './ui';

/** Centered card used by every signed-out screen. */
export function AuthLayout({ title, subtitle, children, wide }: { title: ReactNode; subtitle?: ReactNode; children: ReactNode; wide?: boolean }) {
  return (
    <div className="auth">
      <div className="auth-lang">
        <LanguageMenu />
      </div>
      <main className={`auth-card ${wide ? 'wide' : ''}`}>
        <header className="auth-head">
          <LogoMark large />
          <h1>{title}</h1>
          {subtitle && <p>{subtitle}</p>}
        </header>
        {children}
      </main>
    </div>
  );
}

export function LanguageMenu() {
  const locale = useLocale();
  return (
    <Menu
      trigger={
        <Button variant="ghost" size="sm" icon={Languages}>
          <span className="sr-only">{t('settings.language')}: </span>
          {LOCALES[locale]}
        </Button>
      }
      items={(Object.keys(LOCALES) as Locale[]).map((l) => ({ label: LOCALES[l], checked: l === locale, onSelect: () => setLocale(l) }))}
    />
  );
}

export function Login({ instance, onLogin }: { instance: Instance; onLogin: () => void }) {
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [challenge, setChallenge] = useState<string | null>(() => {
    // Single sign-on into an account with two-step sign-in comes back with a challenge in the fragment.
    const sso = new URLSearchParams(location.hash.slice(1)).get('sso_mfa');
    if (sso) history.replaceState(null, '', '/');
    return sso;
  });
  const [code, setCode] = useState('');
  const [error, setError] = useState(() => {
    // Single sign-on sends people back here with a reason when it can't sign them in.
    const reason = new URLSearchParams(location.search).get('sso_error');
    if (reason) history.replaceState(null, '', '/');
    return reason ? (has(`error.${reason}`) ? t(`error.${reason}` as 'error.sso_failed') : t('error.sso_failed')) : '';
  });
  const [busy, setBusy] = useState(false);
  const [forgot, setForgot] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      if (challenge) {
        await api.loginCode(challenge, code.trim());
      } else {
        const r = await api.login(username.trim(), password);
        if (r.mfa_required && r.challenge) {
          setChallenge(r.challenge);
          setPassword('');
          return;
        }
      }
      setPassword('');
      onLogin();
    } catch (err) {
      if (err instanceof ApiError && err.code === 'mfa_expired') {
        setChallenge(null);
        setCode('');
      }
      setError(err instanceof ApiError && err.status === 401 ? t('auth.wrongCredentials') : errorText(err));
    } finally {
      setBusy(false);
    }
  }

  if (challenge)
    return (
      <AuthLayout title={t('auth.twoStepTitle')} subtitle={t('auth.twoStepHint')}>
        <form className="form" onSubmit={submit}>
          <Field label={t('auth.code')} hint={t('auth.codeHint')}>
            {(id) => <input id={id} className="input input-lg code-input" autoFocus autoComplete="one-time-code" inputMode="text" spellCheck={false} value={code} onChange={(e) => setCode(e.target.value)} maxLength={20} required />}
          </Field>
          {error && <Callout tone="danger">{error}</Callout>}
          <Button type="submit" variant="primary" size="lg" block loading={busy}>
            {t('auth.verify')}
          </Button>
          <Button variant="ghost" block onClick={() => (setChallenge(null), setCode(''), setError(''))}>
            {t('common.back')}
          </Button>
        </form>
      </AuthLayout>
    );

  return (
    <AuthLayout title={t('auth.signInTo', { name: instance.name })} subtitle={t('auth.tagline')}>
      <form className="form" onSubmit={submit}>
        <Field label={t('auth.username')}>
          {(id) => <input id={id} className="input" autoFocus autoComplete="username" autoCapitalize="none" spellCheck={false} value={username} onChange={(e) => setUsername(e.target.value)} required />}
        </Field>
        <Field label={t('auth.password')}>
          {(id) => <PasswordInput id={id} autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />}
        </Field>
        {error && <Callout tone="danger">{error}</Callout>}
        <Button type="submit" variant="primary" size="lg" block loading={busy}>
          {t('auth.signIn')}
        </Button>
        {instance.sso && (
          <a className="btn btn-lg btn-block" href="/api/v1/auth/oidc/start">
            <KeyRound size={18} aria-hidden /> {t('auth.ssoButton', { name: instance.sso })}
          </a>
        )}
        {instance.email && (
          <button type="button" className="btn-link forgot-link" onClick={() => setForgot(true)}>
            {t('auth.forgot')}
          </button>
        )}
      </form>
      <p className="auth-foot">{t('auth.noAccount')}</p>
      {forgot && <ForgotDialog onClose={() => setForgot(false)} initial={username} />}
    </AuthLayout>
  );
}

/** Asks for a reset link by email. The answer is the same whether or not an account matched. */
function ForgotDialog({ initial, onClose }: { initial: string; onClose: () => void }) {
  const [login, setLogin] = useState(initial);
  const [sent, setSent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      await api.forgot(login.trim());
      setSent(true);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={t('auth.forgotTitle')} description={sent ? undefined : t('auth.forgotHint')} onClose={onClose}>
      {sent ? (
        <div className="stack">
          <Callout>{t('auth.forgotSent')}</Callout>
          <div>
            <Button variant="primary" onClick={onClose}>
              {t('common.done')}
            </Button>
          </div>
        </div>
      ) : (
        <form className="form" onSubmit={submit}>
          <Field label={t('auth.usernameOrEmail')}>
            {(id) => <input id={id} className="input" autoFocus autoCapitalize="none" spellCheck={false} value={login} onChange={(e) => setLogin(e.target.value)} required />}
          </Field>
          {error && <Callout tone="danger">{error}</Callout>}
          <div className="form-actions">
            <Button onClick={onClose}>{t('common.cancel')}</Button>
            <Button type="submit" variant="primary" loading={busy} disabled={!login.trim()}>
              {t('auth.sendLink')}
            </Button>
          </div>
        </form>
      )}
    </Dialog>
  );
}

/** Signs the same person back in over the current screen, so nothing they were doing is lost. */
export function SessionExpired({ username, onSignedIn, onSignOut }: { username: string; onSignedIn: () => void; onSignOut: () => void }) {
  const [password, setPassword] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      const r = await api.login(username, password);
      // Accounts with two-step sign-in finish on the sign-in screen.
      if (r.mfa_required) return onSignOut();
      onSignedIn();
    } catch (err) {
      setError(err instanceof ApiError && err.status === 401 ? t('auth.wrongCredentials') : errorText(err));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={t('auth.expiredTitle')} description={t('auth.expiredHint', { username })} onClose={onSignOut}>
      <form className="form" onSubmit={submit}>
        <Field label={t('auth.password')}>
          {(id) => <PasswordInput id={id} autoFocus autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />}
        </Field>
        {error && <Callout tone="danger">{error}</Callout>}
        <div className="form-actions">
          <Button onClick={onSignOut}>{t('nav.signOut')}</Button>
          <Button type="submit" variant="primary" loading={busy} disabled={!password}>
            {t('auth.signIn')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** First run: the code from the server logs creates the administrator. */
export function Setup({ instance, onDone }: { instance: Instance; onDone: () => void }) {
  const locale = useLocale();
  const [step, setStep] = useState<1 | 2>(1);
  const [code, setCode] = useState('');
  const [name, setName] = useState(instance.name);
  const [username, setUsername] = useState('');
  const [display, setDisplay] = useState('');
  const pair = usePasswordPair();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (step === 1) {
      setStep(2);
      return;
    }
    if (!pair.ready) return;
    setBusy(true);
    setError('');
    try {
      await api.setup({ code: code.trim(), username: username.trim(), password: pair.password, display_name: display.trim() || undefined, instance_name: name.trim() || undefined, language: locale });
      onDone();
    } catch (err) {
      if (err instanceof ApiError && err.code === 'setup_code') setStep(1);
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <AuthLayout wide title={t('setup.title')} subtitle={step === 1 ? t('setup.subtitle') : t('setup.adminSubtitle')}>
      <div className="steps" aria-hidden>
        <span className="on" />
        <span className={step === 2 ? 'on' : ''} />
      </div>
      <form className="form" onSubmit={submit}>
        {step === 1 ? (
          <>
            <Field label={t('setup.code')} hint={t('setup.codeHint')}>
              {(id) => <input id={id} className="input mono" style={{ letterSpacing: '0.12em', textTransform: 'uppercase' }} placeholder="XXXX-XXXX-XXXX" autoFocus autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} required />}
            </Field>
            <Field label={t('setup.instanceName')} hint={t('setup.instanceNameHint')}>
              {(id) => <input id={id} className="input" maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />}
            </Field>
            <Field label={t('settings.language')} hint={t('setup.languageHint')}>
              {(id) => (
                <select id={id} className="select" value={locale} onChange={(e) => setLocale(e.target.value as Locale)}>
                  {(Object.keys(LOCALES) as Locale[]).map((l) => (
                    <option key={l} value={l}>
                      {LOCALES[l]}
                    </option>
                  ))}
                </select>
              )}
            </Field>
          </>
        ) : (
          <>
            <Field label={t('auth.username')} hint={t('auth.usernameHint')}>
              {(id) => <input id={id} className="input" autoFocus autoComplete="username" autoCapitalize="none" spellCheck={false} pattern="[A-Za-z0-9_\-]{3,64}" value={username} onChange={(e) => setUsername(e.target.value)} required />}
            </Field>
            <Field label={t('auth.displayName')} optional>
              {(id) => <input id={id} className="input" autoComplete="name" maxLength={200} value={display} onChange={(e) => setDisplay(e.target.value)} placeholder={username} />}
            </Field>
            {pair.fields}
          </>
        )}
        {error && <Callout tone="danger">{error}</Callout>}
        <div className="row-between">
          {step === 2 ? (
            <Button variant="ghost" onClick={() => setStep(1)}>
              {t('common.back')}
            </Button>
          ) : (
            <span />
          )}
          <Button type="submit" variant="primary" loading={busy} disabled={step === 1 ? !code.trim() : !pair.ready || !username.trim()}>
            {step === 1 ? t('common.continue') : t('setup.finish')}
          </Button>
        </div>
      </form>
    </AuthLayout>
  );
}

/** /verify#code: confirms the email address the link was sent to. */
export function VerifyEmail({ instance }: { instance: Instance }) {
  const [state, setState] = useState<'busy' | 'ok' | string>('busy');
  useEffect(() => {
    const code = location.hash.slice(1);
    history.replaceState(null, '', location.pathname);
    api.verifyEmail(code).then(() => setState('ok'), (e) => setState(errorText(e)));
  }, []);
  return (
    <AuthLayout title={instance.name}>
      {state === 'busy' ? <p className="muted">{t('common.loading')}</p> : state === 'ok' ? <Callout>{t('email.verified')}</Callout> : <Callout tone="danger">{state}</Callout>}
      <a className="btn btn-primary btn-block" href="/">
        {t('common.continue')}
      </a>
    </AuthLayout>
  );
}
