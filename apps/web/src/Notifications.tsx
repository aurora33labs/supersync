import * as RMenu from '@radix-ui/react-dropdown-menu';
import { AtSign, Bell, Crown, MessageSquare, Pencil, Sparkles, UserPlus, Webhook } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { when } from './format';
import { t } from './i18n';
import { navigate, paths } from './router';
import type { Notification } from './types';
import { Button } from './ui';

const ICONS = { comment: MessageSquare, mention: AtSign, revised: Pencil, added: UserPlus, role_changed: UserPlus, ownership: Crown, webhook_paused: Webhook, cleanup: Sparkles } as const;
const POLL_MS = 60_000;

function text(n: Notification): string {
  const params = { actor: n.actor ?? '', title: n.item_title ?? t('activity.aPublication'), project: n.project_name ?? '', detail: n.detail ?? '' };
  const key = `notifications.${n.kind}`;
  return t((key in ICONS ? key : 'notifications.other') as 'notifications.other', params);
}

/** Bell in the top bar: unread count, the latest notifications, and a way to mark them read. */
export function NotificationsButton() {
  const [list, setList] = useState<Notification[]>([]);
  const [unread, setUnread] = useState(0);
  const load = useCallback(
    () =>
      api.notifications().then(
        (r) => {
          setList(r.items);
          setUnread(r.unread);
        },
        () => {},
      ),
    [],
  );
  useEffect(() => {
    load();
    const tick = () => document.visibilityState === 'visible' && load();
    const timer = setInterval(tick, POLL_MS);
    document.addEventListener('visibilitychange', tick);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', tick);
    };
  }, [load]);

  async function open(n: Notification) {
    if (!n.read) await api.readNotifications([n.id]).catch(() => {});
    load();
    if (n.project_id && n.item_id) navigate(paths.item(n.project_id, n.item_id));
    else if (n.project_id) navigate(n.kind === 'cleanup' ? paths.cleanup(n.project_id) : paths.catalog(n.project_id));
  }
  async function readAll() {
    await api.readNotifications().catch(() => {});
    load();
  }
  const label = unread ? t('notifications.unread', { count: unread }) : t('notifications.title');
  return (
    <RMenu.Root modal={false} onOpenChange={(o) => o && load()}>
      <RMenu.Trigger asChild>
        <button type="button" className="btn btn-ghost btn-icon notif-button" aria-label={label} title={label}>
          <Bell size={19} aria-hidden />
          {unread > 0 && (
            <span className="notif-count" aria-hidden>
              {unread > 99 ? '99+' : unread}
            </span>
          )}
        </button>
      </RMenu.Trigger>
      <RMenu.Portal>
        <RMenu.Content className="menu notif-menu" align="end" sideOffset={6} collisionPadding={8}>
          <div className="notif-header">
            <strong>{t('notifications.title')}</strong>
            {unread > 0 && (
              <Button size="sm" variant="ghost" onClick={readAll}>
                {t('notifications.readAll')}
              </Button>
            )}
          </div>
          {list.length === 0 && <p className="muted small notif-empty">{t('notifications.empty')}</p>}
          {list.map((n) => {
            const Icon = ICONS[n.kind as keyof typeof ICONS] ?? Bell;
            return (
              <RMenu.Item key={n.id} className={`menu-item notif-item ${n.read ? '' : 'unread'}`} onSelect={() => open(n)}>
                <Icon size={17} aria-hidden />
                <span className="notif-text">
                  <span>{text(n)}</span>
                  <span className="muted xsmall">{when(n.created_at)}</span>
                </span>
              </RMenu.Item>
            );
          })}
        </RMenu.Content>
      </RMenu.Portal>
    </RMenu.Root>
  );
}
