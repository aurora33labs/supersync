import { Bot, Globe, Plug, Unplug } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { useApp } from './context';
import { when } from './format';
import { errorText, t } from './i18n';
import { AuthLayout } from './Login';
import { useLocation } from './router';
import { toast } from './store';
import type { Instance, Me, Project } from './types';
import { Button, Callout, CenterSpinner, CopyField, EmptyState, Field, Segmented, Skeleton } from './ui';

/** /oauth/authorize: an app such as Claude asks to use SuperSync on the person's behalf. */
export function OAuthConsent({ me, instance }: { me: Me; instance: Instance }) {
  const { query } = useLocation();
  const params = {
    client_id: query.get('client_id') ?? '',
    redirect_uri: query.get('redirect_uri') ?? '',
    state: query.get('state'),
    code_challenge: query.get('code_challenge'),
    code_challenge_method: query.get('code_challenge_method'),
  };
  const wantsShare = (query.get('scope') ?? '').split(' ').includes('share');
  const [client, setClient] = useState<{ name: string; redirect_host: string | null } | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [project, setProject] = useState('');
  // Least privilege by default: people widen it on purpose.
  const [scope, setScope] = useState<'write' | 'read'>('read');
  const [share, setShare] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    api.oauthClient(params.client_id, params.redirect_uri).then(setClient, setError);
    api.projects().then(setProjects, () => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const writable = project ? projects.find((p) => p.id === project)?.role !== 'reader' : projects.some((p) => p.role !== 'reader');

  async function decide(deny: boolean) {
    setBusy(true);
    try {
      const r = await api.oauthApprove({ ...params, scope: writable ? scope : 'read', project_id: project || null, can_share: share && scope === 'write' && writable, deny });
      location.href = r.redirect;
    } catch (e) {
      toast(errorText(e), 'error');
      setBusy(false);
    }
  }

  if (error != null)
    return (
      <AuthLayout title={t('oauth.problem')}>
        <Callout tone="danger">{errorText(error)}</Callout>
      </AuthLayout>
    );
  if (!client) return <CenterSpinner />;
  return (
    <AuthLayout wide title={t('oauth.title', { app: client.name })} subtitle={t('oauth.subtitle', { name: instance.name, user: me.username })}>
      <div className="form">
        <Callout>
          {t('oauth.returnsTo', { host: client.redirect_host ?? '' })}
        </Callout>
        <Field label={t('settings.tokenProject')}>
          {(id) => (
            <select id={id} className="select" value={project} onChange={(e) => setProject(e.target.value)}>
              <option value="">{t('settings.allMyProjects')}</option>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          )}
        </Field>
        <Field label={t('settings.tokenScope')}>
          {() => (
            <Segmented
              label={t('settings.tokenScope')}
              value={writable ? scope : 'read'}
              onChange={setScope}
              options={[
                { value: 'write', label: t('scope.write') },
                { value: 'read', label: t('scope.read') },
              ]}
            />
          )}
        </Field>
        {writable && scope === 'write' && (
          <label className="checkbox">
            <input type="checkbox" checked={share} onChange={(e) => setShare(e.target.checked)} />
            <span>
              <strong>
                <Globe size={15} aria-hidden /> {t('oauth.share')}
              </strong>
              <br />
              <span className="muted">{wantsShare ? t('oauth.shareRequested') : t('oauth.shareHint')}</span>
            </span>
          </label>
        )}
        <p className="muted small">{t('oauth.revokeHint')}</p>
        <div className="form-actions">
          <Button onClick={() => decide(true)} disabled={busy}>
            {t('oauth.deny')}
          </Button>
          <Button variant="primary" icon={Plug} loading={busy} onClick={() => decide(false)}>
            {t('oauth.allow')}
          </Button>
        </div>
      </div>
    </AuthLayout>
  );
}

interface Grant {
  id: string;
  name: string;
  project_id: string | null;
  scope: 'read' | 'write';
  can_share: boolean;
  created_at: string;
  last_used_at: number | null;
}

/** The address for the Claude apps, and apps connected through it. */
export function ConnectedApps() {
  const { projects } = useApp();
  const [grants, setGrants] = useState<Grant[] | null>(null);
  const load = useCallback(() => api.oauthGrants().then(setGrants, () => setGrants([])), []);
  useEffect(() => {
    load();
  }, [load]);
  async function disconnect(g: Grant) {
    try {
      await api.revokeGrant(g.id);
      toast(t('oauth.disconnected', { app: g.name }));
      load();
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  const projectName = (id: string | null) => (id === null ? t('settings.allProjects') : (projects?.find((p) => p.id === id)?.name ?? '—'));
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h2>
            <Plug size={18} aria-hidden /> {t('oauth.appsTitle')}
          </h2>
          <p className="muted small">{t('oauth.appsHint')}</p>
        </div>
      </div>
      <div className="card-body">
        <CopyField label={t('oauth.connectorUrl')} value={`${location.origin}/mcp`} />
      </div>
      <div className="list">
        {grants === null && (
          <div className="list-row">
            <Skeleton width="40%" />
          </div>
        )}
        {grants?.length === 0 && <EmptyState plain icon={Bot} title={t('oauth.noApps')} />}
        {grants?.map((g) => (
          <div key={g.id} className="list-row">
            <div className="list-row-main">
              <strong>{g.name}</strong>
              <span>
                {t(`scope.${g.scope}`)} · {projectName(g.project_id)}
                {g.can_share && ` · ${t('oauth.canShare')}`} · {g.last_used_at ? t('settings.lastUsed', { when: when(new Date(g.last_used_at * 1000).toISOString()) }) : t('settings.neverUsed')}
              </span>
            </div>
            <Button size="sm" variant="danger-ghost" icon={Unplug} onClick={() => disconnect(g)}>
              {t('oauth.disconnect')}
            </Button>
          </div>
        ))}
      </div>
    </section>
  );
}
