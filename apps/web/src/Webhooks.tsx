import { HardDrive, Pause, Play, Send, Trash2, Webhook as WebhookIcon } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { bytes, when } from './format';
import { errorText, t } from './i18n';
import { toast } from './store';
import type { Delivery, Project, Webhook } from './types';
import { Button, Callout, ConfirmDialog, CopyField, Dialog, Field, IconButton } from './ui';

/** How much the project stores, against its limit when there is one. */
export function StorageCard({ project }: { project: Project }) {
  const [usage, setUsage] = useState<{ used_bytes: number; quota_bytes: number | null; items: number } | null>(null);
  useEffect(() => {
    api.usage(project.id).then(setUsage, () => {});
  }, [project.id]);
  if (!usage) return null;
  const share = usage.quota_bytes ? usage.used_bytes / Math.max(1, usage.quota_bytes) : 0;
  return (
    <section className="card">
      <div className="list">
        <div className="list-row wrap">
          <HardDrive size={20} className="muted" />
          <div className="list-row-main">
            <strong>{t('usage.title')}</strong>
            <span>
              {usage.quota_bytes ? t('usage.ofLimit', { used: bytes(usage.used_bytes), limit: bytes(usage.quota_bytes) }) : t('usage.noLimit', { used: bytes(usage.used_bytes) })}
            </span>
            {usage.quota_bytes !== null && (
              <div className="meter" role="progressbar" aria-label={t('usage.title')} aria-valuenow={Math.round(share * 100)} aria-valuemin={0} aria-valuemax={100}>
                <span style={{ width: `${Math.min(100, share * 100)}%` }} className={share > 0.95 ? 'danger' : share > 0.85 ? 'warn' : ''} />
              </div>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}

const EVENTS = ['published', 'revised', 'restored', 'commented', 'trashed', 'untrashed', 'purged', 'moved_in', 'moved_out', 'member_joined', 'member_updated', 'member_removed', 'member_left', 'status_changed', 'workflow_changed'];

/** Owners send project activity to other systems (chat, CI, automations). */
export function WebhooksCard({ project }: { project: Project }) {
  const [hooks, setHooks] = useState<Webhook[] | null>(null);
  const [adding, setAdding] = useState(false);
  const [url, setUrl] = useState('');
  const [events, setEvents] = useState<string[]>([]);
  const [secret, setSecret] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleting, setDeleting] = useState<Webhook | null>(null);
  const [log, setLog] = useState<{ hook: Webhook; deliveries: Delivery[] } | null>(null);
  const load = useCallback(() => api.webhooks(project.id).then(setHooks, () => setHooks([])), [project.id]);
  useEffect(() => {
    load();
  }, [load]);

  async function create(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const r = await api.createWebhook(project.id, url.trim(), events);
      setSecret(r.secret);
      setAdding(false);
      setUrl('');
      setEvents([]);
      load();
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  async function test(hook: Webhook) {
    try {
      const r = await api.testWebhook(hook.id);
      toast(r.ok ? t('webhooks.testOk', { status: r.status ?? '', ms: r.duration_ms }) : t('webhooks.testFailed', { reason: r.error ?? `HTTP ${r.status}` }), r.ok ? 'ok' : 'error');
    } catch (err) {
      toast(errorText(err), 'error');
    }
  }
  async function toggle(hook: Webhook) {
    try {
      await api.updateWebhook(hook.id, { active: !hook.active });
      load();
    } catch (err) {
      toast(errorText(err), 'error');
    }
  }
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h2>
            <WebhookIcon size={18} aria-hidden /> {t('webhooks.title')}
          </h2>
          <p className="muted small">{t('webhooks.hint')}</p>
        </div>
      </div>
      <div className="list">
        {hooks?.map((h) => (
          <div key={h.id} className="list-row wrap">
            <div className="list-row-main">
              <strong className="truncate">{h.url}</strong>
              <span>
                {h.active ? (h.failures ? t('webhooks.failing', { count: h.failures }) : t('webhooks.active')) : t('webhooks.paused')}
                {h.last_delivery_at && ` · ${t('webhooks.last', { when: when(h.last_delivery_at), status: h.last_status ?? '—' })}`}
                {' · '}
                {h.events.includes('*') ? t('webhooks.allEvents') : h.events.join(', ')}
              </span>
              {h.last_error && <span className="error-text small">{h.last_error}</span>}
            </div>
            <div className="row" style={{ gap: 4 }}>
              <Button size="sm" onClick={() => api.webhookDeliveries(h.id).then((d) => setLog({ hook: h, deliveries: d }), (e) => toast(errorText(e), 'error'))}>
                {t('webhooks.deliveries')}
              </Button>
              <IconButton size="sm" icon={Send} label={t('webhooks.test')} onClick={() => test(h)} />
              <IconButton size="sm" icon={h.active ? Pause : Play} label={h.active ? t('webhooks.pause') : t('webhooks.resume')} onClick={() => toggle(h)} />
              <IconButton size="sm" icon={Trash2} variant="danger-ghost" label={t('webhooks.delete')} onClick={() => setDeleting(h)} />
            </div>
          </div>
        ))}
      </div>
      {adding ? (
        <form className="card-body form" onSubmit={create}>
          <Field label={t('webhooks.url')} hint={t('webhooks.urlHint')}>
            {(id) => <input id={id} className="input" type="url" placeholder="https://hooks.example.com/supersync" value={url} onChange={(e) => setUrl(e.target.value)} required autoFocus />}
          </Field>
          <Field label={t('webhooks.events')} hint={t('webhooks.eventsHint')}>
            {() => (
              <div className="chips" role="group" aria-label={t('webhooks.events')}>
                {EVENTS.map((ev) => (
                  <button key={ev} type="button" className="chip" aria-pressed={events.includes(ev)} onClick={() => setEvents(events.includes(ev) ? events.filter((x) => x !== ev) : [...events, ev])}>
                    {ev}
                  </button>
                ))}
              </div>
            )}
          </Field>
          <div className="row">
            <Button onClick={() => setAdding(false)}>{t('common.cancel')}</Button>
            <Button type="submit" variant="primary" loading={busy} disabled={!url.trim()}>
              {t('webhooks.add')}
            </Button>
          </div>
        </form>
      ) : (
        <div className="card-footer">
          <Button icon={WebhookIcon} onClick={() => setAdding(true)}>
            {t('webhooks.add')}
          </Button>
        </div>
      )}
      {secret && (
        <Dialog title={t('webhooks.secretTitle')} description={t('webhooks.secretHint')} onClose={() => setSecret(null)} footer={<Button variant="primary" onClick={() => setSecret(null)}>{t('common.done')}</Button>}>
          <CopyField value={secret} />
          <Callout>{t('webhooks.verify')}</Callout>
        </Dialog>
      )}
      {log && (
        <Dialog wide title={t('webhooks.deliveriesOf', { url: log.hook.url })} onClose={() => setLog(null)}>
          {log.deliveries.length === 0 ? (
            <p className="muted">{t('webhooks.noDeliveries')}</p>
          ) : (
            <ul className="list">
              {log.deliveries.map((d) => (
                <li key={`${d.event_seq}-${d.created_at}`} className="list-row">
                  <span className={`badge ${d.error ? 'badge-danger' : 'badge-ok'}`}>{d.status ?? '—'}</span>
                  <div className="list-row-main">
                    <strong>{d.action}</strong>
                    <span>
                      {when(d.created_at)} · {d.duration_ms} ms{d.error ? ` · ${d.error}` : ''}
                    </span>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </Dialog>
      )}
      {deleting && (
        <ConfirmDialog
          title={t('webhooks.deleteTitle')}
          description={deleting.url}
          confirmLabel={t('webhooks.delete')}
          onConfirm={async () => {
            await api.deleteWebhook(deleting.id);
            load();
          }}
          onClose={() => setDeleting(null)}
        />
      )}
    </section>
  );
}
