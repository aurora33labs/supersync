import { KeyRound, Link2, Mail, ShieldCheck, ShieldOff, Unlink } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { useApp } from './context';
import { fullDate, when } from './format';
import { errorText, has, t } from './i18n';
import { useLocation } from './router';
import { toast } from './store';
import type { AuditEntry, Identity } from './types';
import { Button, Callout, ConfirmDialog, CopyField, Dialog, Field, PasswordInput, Skeleton } from './ui';

/** Email address (with verification) and whether notifications arrive by email. */
export function EmailCard() {
  const { me, reloadMe, instance } = useApp();
  const [email, setEmail] = useState(me.email ?? '');
  const [confirming, setConfirming] = useState(false);
  const [password, setPassword] = useState('');
  if (!instance.email) return null;
  const changed = email.trim() !== (me.email ?? '');
  // The address can reset the password, so changing it asks for the password first.
  async function save() {
    await api.setEmail(email.trim() || null, password);
    await reloadMe();
    toast(email.trim() ? t('email.sent', { email: email.trim() }) : t('email.removed'));
    if (email.trim() && me.email_verified) setEmail(me.email ?? '');
  }
  async function toggle(on: boolean) {
    try {
      await api.setNotifyEmail(on);
      await reloadMe();
    } catch (err) {
      toast(errorText(err), 'error');
    }
  }
  return (
    <form className="card" onSubmit={(e) => (e.preventDefault(), setConfirming(true))}>
      <div className="card-header">
        <div>
          <h2>
            <Mail size={18} aria-hidden /> {t('email.title')}
          </h2>
          <p className="muted small">{t('email.hint')}</p>
        </div>
      </div>
      <div className="card-body">
        <Field
          label={t('email.address')}
          hint={me.email ? (me.email_verified ? t('email.verifiedBadge') : t('email.unverified')) : undefined}
        >
          {(id) => <input id={id} className="input" type="email" autoComplete="email" value={email} onChange={(e) => setEmail(e.target.value)} maxLength={254} />}
        </Field>
        {me.pending_email && (
          <Callout tone="warning">
            <div className="stack-sm">
              <span>{t('email.pending', { email: me.pending_email })}</span>
              <span className="row">
                <Button size="sm" onClick={() => api.setEmail(me.pending_email).then(() => toast(t('email.sent', { email: me.pending_email! })), (e) => toast(errorText(e), 'error'))}>
                  {t('email.resend')}
                </Button>
                <Button size="sm" variant="ghost" onClick={() => api.cancelEmail().then(reloadMe, (e) => toast(errorText(e), 'error'))}>
                  {t('email.cancelChange')}
                </Button>
              </span>
            </div>
          </Callout>
        )}
        <label className="checkbox">
          <input type="checkbox" checked={me.notify_email} disabled={!me.email_verified} onChange={(e) => toggle(e.target.checked)} />
          <span>
            <strong>{t('email.digest')}</strong>
            <br />
            <span className="muted">{t('email.digestHint')}</span>
          </span>
        </label>
      </div>
      <div className="card-footer">
        {me.email && !me.email_verified && !changed && (
          <Button onClick={() => api.setEmail(me.email).then(() => toast(t('email.sent', { email: me.email! })), (e) => toast(errorText(e), 'error'))}>{t('email.resend')}</Button>
        )}
        <Button type="submit" variant="primary" disabled={!changed}>
          {t('common.save')}
        </Button>
      </div>
      {confirming && (
        <ConfirmDialog
          danger={false}
          title={t('email.confirmTitle')}
          description={t('email.confirmHint')}
          confirmLabel={t('common.save')}
          onConfirm={save}
          onClose={() => (setConfirming(false), setPassword(''))}
        >
          <Field label={t('auth.password')}>{(id) => <PasswordInput id={id} autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />}</Field>
        </ConfirmDialog>
      )}
    </form>
  );
}

function RecoveryCodes({ codes, onClose }: { codes: string[]; onClose: () => void }) {
  return (
    <Dialog title={t('totp.codesTitle')} description={t('totp.codesHint')} onClose={onClose} footer={<Button variant="primary" onClick={onClose}>{t('totp.codesSaved')}</Button>}>
      <CopyField value={codes.join('\n')} multiline />
    </Dialog>
  );
}

/** Two-step sign-in with an authenticator app. */
export function TwoStepCard() {
  const { me, reloadMe } = useApp();
  const [setup, setSetup] = useState<{ secret: string; qr_svg: string } | null>(null);
  // Asked once before setup and sent again to turn it on.
  const [starting, setStarting] = useState(false);
  const [setupPassword, setSetupPassword] = useState('');
  const [code, setCode] = useState('');
  const [codes, setCodes] = useState<string[] | null>(null);
  const [disabling, setDisabling] = useState(false);
  const [renewing, setRenewing] = useState(false);
  const [password, setPassword] = useState('');
  const [offCode, setOffCode] = useState('');
  const [busy, setBusy] = useState(false);
  function cancelSetup() {
    setSetup(null);
    setSetupPassword('');
    setCode('');
  }
  async function enable(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const r = await api.totpEnable(setupPassword, code.trim());
      cancelSetup();
      setCodes(r.recovery_codes);
      await reloadMe();
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h2>
            <ShieldCheck size={18} aria-hidden /> {t('totp.title')} {me.totp && <span className="badge badge-ok">{t('totp.on')}</span>}
          </h2>
          <p className="muted small">{me.totp ? t('totp.onHint') : t('totp.hint')}</p>
        </div>
      </div>
      {setup ? (
        <form className="card-body" onSubmit={enable}>
          <p className="small">{t('totp.scan')}</p>
          <div className="totp-setup">
            <img className="totp-qr" src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(setup.qr_svg)}`} alt={t('totp.qrAlt')} width={200} height={200} />
            <div className="stack-sm">
              <span className="muted small">{t('totp.manual')}</span>
              <code className="totp-secret">{setup.secret.match(/.{1,4}/g)?.join(' ')}</code>
              <Field label={t('auth.code')}>
                {(id) => <input id={id} className="input code-input" autoComplete="one-time-code" inputMode="numeric" value={code} onChange={(e) => setCode(e.target.value)} maxLength={8} required />}
              </Field>
              <div className="row">
                <Button onClick={cancelSetup}>{t('common.cancel')}</Button>
                <Button type="submit" variant="primary" loading={busy} disabled={code.trim().length < 6}>
                  {t('totp.enable')}
                </Button>
              </div>
            </div>
          </div>
        </form>
      ) : (
        <div className="card-footer">
          {me.totp ? (
            <>
              <Button icon={KeyRound} onClick={() => setRenewing(true)}>
                {t('totp.newCodes')}
              </Button>
              <Button variant="danger-ghost" icon={ShieldOff} onClick={() => setDisabling(true)}>
                {t('totp.disable')}
              </Button>
            </>
          ) : (
            <Button variant="primary" icon={ShieldCheck} onClick={() => setStarting(true)}>
              {t('totp.setUp')}
            </Button>
          )}
        </div>
      )}
      {codes && <RecoveryCodes codes={codes} onClose={() => setCodes(null)} />}
      {starting && (
        <ConfirmDialog
          danger={false}
          title={t('totp.setUp')}
          description={t('totp.passwordHint')}
          confirmLabel={t('common.continue')}
          onConfirm={async () => setSetup(await api.totpSetup(setupPassword))}
          onClose={() => setStarting(false)}
        >
          <Field label={t('auth.password')}>{(id) => <PasswordInput id={id} autoComplete="current-password" value={setupPassword} onChange={(e) => setSetupPassword(e.target.value)} />}</Field>
        </ConfirmDialog>
      )}
      {disabling && (
        <ConfirmDialog
          title={t('totp.disableTitle')}
          description={t('totp.disableHint')}
          confirmLabel={t('totp.disable')}
          onConfirm={async () => {
            await api.totpDisable(password, offCode.trim());
            await reloadMe();
            toast(t('totp.disabled'));
          }}
          onClose={() => (setDisabling(false), setPassword(''), setOffCode(''))}
        >
          <Field label={t('auth.password')}>{(id) => <PasswordInput id={id} autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />}</Field>
          <Field label={t('auth.code')} hint={t('auth.codeHint')}>
            {(id) => <input id={id} className="input code-input" autoComplete="one-time-code" value={offCode} onChange={(e) => setOffCode(e.target.value)} maxLength={20} />}
          </Field>
        </ConfirmDialog>
      )}
      {renewing && (
        <ConfirmDialog
          danger={false}
          title={t('totp.newCodes')}
          description={t('totp.newCodesHint')}
          confirmLabel={t('totp.newCodes')}
          onConfirm={async () => {
            const r = await api.totpRecovery(password);
            setPassword('');
            setCodes(r.recovery_codes);
          }}
          onClose={() => (setRenewing(false), setPassword(''))}
        >
          <Field label={t('auth.password')}>{(id) => <PasswordInput id={id} autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />}</Field>
        </ConfirmDialog>
      )}
    </section>
  );
}

/** Accounts at the single sign-on provider linked to this one. */
export function SsoCard() {
  const { instance, reloadMe } = useApp();
  const { query } = useLocation();
  const [list, setList] = useState<Identity[] | null>(null);
  const load = useCallback(() => api.identities().then(setList, () => setList([])), []);
  useEffect(() => {
    load();
    if (query.get('sso') === 'linked') toast(t('sso.linked', { name: instance.sso ?? '' }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [load]);
  if (!instance.sso) return null;
  async function link() {
    try {
      location.href = (await api.linkIdentity()).url;
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  async function unlink(identity: Identity) {
    try {
      await api.unlinkIdentity(identity.id);
      await reloadMe();
      load();
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h2>
            <Link2 size={18} aria-hidden /> {t('sso.title', { name: instance.sso })}
          </h2>
          <p className="muted small">{t('sso.hint', { name: instance.sso })}</p>
        </div>
      </div>
      <div className="list">
        {list === null && (
          <div className="list-row">
            <Skeleton width="40%" />
          </div>
        )}
        {list?.map((i) => (
          <div key={i.id} className="list-row">
            <div className="list-row-main">
              <strong>{i.email ?? i.issuer}</strong>
              <span>{t('sso.since', { date: fullDate(i.created_at) })}</span>
            </div>
            <Button size="sm" variant="danger-ghost" icon={Unlink} onClick={() => unlink(i)}>
              {t('sso.unlink')}
            </Button>
          </div>
        ))}
      </div>
      <div className="card-footer">
        <Button icon={Link2} onClick={link}>
          {t('sso.link', { name: instance.sso })}
        </Button>
      </div>
    </section>
  );
}

/** Recent sign-ins and security changes on this account. */
export function SecurityLogCard() {
  const [entries, setEntries] = useState<AuditEntry[] | null>(null);
  useEffect(() => {
    api.myAudit().then(setEntries, () => setEntries([]));
  }, []);
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h2>{t('audit.mine')}</h2>
          <p className="muted small">{t('audit.mineHint')}</p>
        </div>
      </div>
      {entries === null ? (
        <Skeleton height={40} />
      ) : entries.length === 0 ? (
        <p className="muted small card-body">{t('audit.none')}</p>
      ) : (
        <ul className="list audit-list">
          {entries.slice(0, 15).map((e) => (
            <li key={e.seq} className="list-row">
              <div className="list-row-main">
                <strong>{auditLabel(e.action)}</strong>
                <span>
                  {e.ip ?? '—'}
                  {e.detail ? ` · ${e.detail}` : ''}
                </span>
              </div>
              <time className="muted xsmall" dateTime={e.created_at} title={fullDate(e.created_at)}>
                {when(e.created_at)}
              </time>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
export const auditLabel = (action: string) => {
  const key = `audit.action.${action}`;
  return has(key) ? t(key) : action.replace(/_/g, ' ');
};
