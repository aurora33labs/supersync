import { Eye, Globe, Lock, Link2, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { ApiError, api, shareFileUrl, shareThumbnailUrl } from './api';
import { FileIcon } from './FileIcon';
import { hasThumbnail } from './files';
import { bytes, fromSeconds, fullDate, kindLabel, when } from './format';
import { errorText, t, tn } from './i18n';
import { AuthLayout } from './Login';
import { Markdown } from './Markdown';
import { Preview } from './preview/Preview';
import type { PreviewFile } from './preview/types';
import { paths } from './router';
import { prefs, toast } from './store';
import type { Revision, Share, SharedItem } from './types';
import { Button, Callout, CenterSpinner, CopyField, Dialog, EmptyState, ErrorState, Field, IconButton, PasswordInput, Segmented } from './ui';

/** Public read-only links for one publication: make one, see who made the others, revoke them. */
export function ShareDialog({ item, version, onClose }: { item: Revision; version: number; onClose: () => void }) {
  const [shares, setShares] = useState<Share[] | null>(null);
  const [follow, setFollow] = useState<'latest' | 'this'>('latest');
  const [days, setDays] = useState(0);
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [created, setCreated] = useState<string | null>(null);
  const load = useCallback(() => api.shares(item.item_id).then(setShares, (e) => toast(errorText(e), 'error')), [item.item_id]);
  useEffect(() => {
    load();
  }, [load]);

  async function create(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const r = await api.createShare(item.item_id, { version: follow === 'this' ? version : null, days: days || null, password: password || null });
      setCreated(location.origin + paths.share(r.token));
      setPassword('');
      load();
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  async function revoke(share: Share) {
    try {
      await api.revokeShare(share.id);
      toast(t('share.revoked'));
      load();
    } catch (err) {
      toast(errorText(err), 'error');
    }
  }
  const shortPassword = password.length > 0 && password.length < 12;
  return (
    <Dialog wide title={t('share.title', { title: item.title })} description={t('share.hint')} onClose={onClose} icon={<Globe size={20} aria-hidden />}>
      {created ? (
        <div className="stack">
          <Callout tone="warning">{t('share.createdOnce')}</Callout>
          <CopyField label={t('share.link')} value={created} />
          <div>
            <Button variant="primary" onClick={() => setCreated(null)}>
              {t('common.done')}
            </Button>
          </div>
        </div>
      ) : (
        <form className="form" onSubmit={create}>
          <Field label={t('share.shows')}>
            {() => (
              <Segmented
                label={t('share.shows')}
                value={follow}
                onChange={setFollow}
                options={[
                  { value: 'latest', label: t('share.latest') },
                  { value: 'this', label: t('share.thisVersion', { version }) },
                ]}
              />
            )}
          </Field>
          <div className="form-row">
            <Field label={t('share.expires')}>
              {(id) => (
                <select id={id} className="select" value={days} onChange={(e) => setDays(Number(e.target.value))}>
                  <option value={0}>{t('share.never')}</option>
                  {[1, 7, 30, 90].map((d) => (
                    <option key={d} value={d}>
                      {tn('settings.days', d)}
                    </option>
                  ))}
                </select>
              )}
            </Field>
            <Field label={t('share.password')} optional hint={t('share.passwordHint')} error={shortPassword ? t('auth.passwordShort') : undefined}>
              {(id) => <PasswordInput id={id} autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} />}
            </Field>
          </div>
          <div>
            <Button type="submit" variant="primary" icon={Link2} loading={busy} disabled={shortPassword}>
              {t('share.create')}
            </Button>
          </div>
        </form>
      )}
      <h3 className="section-title" style={{ marginTop: '1.5rem' }}>
        {t('share.existing')}
      </h3>
      {shares?.length === 0 && <p className="muted small">{t('share.none')}</p>}
      {shares && shares.length > 0 && (
        <ul className="list share-list">
          {shares.map((s) => (
            <li key={s.id} className={`list-row ${s.expired ? 'muted' : ''}`}>
              {s.has_password ? <Lock size={18} aria-label={t('share.withPassword')} /> : <Globe size={18} aria-hidden />}
              <div className="list-row-main">
                <strong>{s.version ? t('share.thisVersion', { version: s.version }) : t('share.latest')}</strong>
                <span>
                  {s.created_by} · {when(s.created_at)} · {s.expired ? t('share.expired') : s.expires_at ? t('share.until', { date: fromSeconds(s.expires_at) }) : t('share.noExpiry')} ·{' '}
                  <Eye size={13} aria-hidden /> {tn('share.views', s.views)}
                </span>
              </div>
              <IconButton size="sm" icon={Trash2} variant="danger-ghost" label={t('share.revoke')} onClick={() => revoke(s)} />
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

const accessKey = (token: string) => `share-access:${token}`;

/** What someone without an account sees at /s/{token}. */
export function SharePage({ token }: { token: string }) {
  const [access, setAccess] = useState<string | null>(() => prefs.get(accessKey(token)));
  const [item, setItem] = useState<SharedItem | null>(null);
  const [locked, setLocked] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [selected, setSelected] = useState(0);
  const [expanded, setExpanded] = useState<number | null>(null);

  useEffect(() => {
    api.publicShare(token, access ?? undefined).then(
      (r) => {
        setItem(r);
        setLocked(false);
        document.title = r.title;
      },
      (e) => {
        if (e instanceof ApiError && e.code === 'share_password') {
          prefs.remove(accessKey(token));
          setLocked(true);
        } else setError(e);
      },
    );
  }, [token, access]);

  if (locked) return <Unlock token={token} onAccess={(key) => (prefs.set(accessKey(token), key), setAccess(key))} />;
  if (error != null)
    return (
      <AuthLayout title={t('share.unavailable')}>
        <ErrorState error={error} />
      </AuthLayout>
    );
  if (!item) return <CenterSpinner />;
  const files: PreviewFile[] = item.attachments.map((a) => ({
    item: token,
    version: item.version,
    id: a.id,
    name: a.name,
    size: a.size,
    media_type: a.media_type,
    sha256: a.sha256,
    urls: { download: shareFileUrl(token, a.id, access), inline: shareFileUrl(token, a.id, access, true), thumbnail: shareThumbnailUrl(token, a.id, access) },
  }));
  const current = Math.min(selected, Math.max(0, files.length - 1));
  return (
    <div className="share-page">
      <header className="share-head">
        <span className="muted small">{t('share.sharedFrom', { name: item.instance })}</span>
        <h1>{item.title}</h1>
        <p className="detail-meta">
          <span className={`kind kind-${item.kind}`}>{kindLabel(item.kind)}</span>
          <span>v{item.version}</span>
          <span>{item.author}</span>
          <span title={fullDate(item.created_at)}>{when(item.created_at)}</span>
        </p>
      </header>
      {files.length > 0 && (
        <>
          <Preview files={files} index={current} onIndex={setSelected} onExpand={() => setExpanded(current)} />
          {files.length > 1 && (
            <ul className="file-strip" aria-label={tn('item.files', files.length)}>
              {files.map((f, i) => (
                <li key={f.id}>
                  <button className={`file-tile ${i === current ? 'active' : ''}`} onClick={() => setSelected(i)} title={f.name} aria-pressed={i === current}>
                    {hasThumbnail(f.name, f.media_type) ? <img src={f.urls!.thumbnail} alt="" loading="lazy" /> : <FileIcon name={f.name} mediaType={f.media_type} size="md" />}
                    <span className="tile-name">{f.name}</span>
                    <span className="muted xsmall">{bytes(f.size)}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
      {item.body.trim() && (
        <section className="card note-body reading-card">
          <Markdown text={item.body} />
        </section>
      )}
      {!item.body.trim() && files.length === 0 && <EmptyState plain icon={Globe} title={t('item.emptyBody')} />}
      <footer className="share-foot muted xsmall">
        {item.expires_at ? t('share.until', { date: fromSeconds(item.expires_at) }) : t('share.readOnly')} · SuperSync
      </footer>
      {expanded !== null && <Preview files={files} index={expanded} onIndex={setExpanded} onClose={() => setExpanded(null)} />}
    </div>
  );
}

function Unlock({ token, onAccess }: { token: string; onAccess: (key: string) => void }) {
  const [password, setPassword] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      const r = await api.unlockShare(token, password);
      onAccess(r.access);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }
  return (
    <AuthLayout title={t('share.lockedTitle')} subtitle={t('share.lockedHint')}>
      <form className="form" onSubmit={submit}>
        <Field label={t('share.password')}>
          {(id) => <PasswordInput id={id} autoFocus autoComplete="off" value={password} onChange={(e) => setPassword(e.target.value)} required />}
        </Field>
        {error && <Callout tone="danger">{error}</Callout>}
        <Button type="submit" variant="primary" size="lg" block loading={busy}>
          {t('share.open')}
        </Button>
      </form>
    </AuthLayout>
  );
}
