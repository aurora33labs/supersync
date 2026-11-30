import { Bot, MessageSquare, Pencil, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { useApp } from './context';
import { fullDate, when } from './format';
import { errorText, t, tn } from './i18n';
import { Markdown } from './Markdown';
import { toast } from './store';
import type { Comment, Project } from './types';
import { Avatar, Button, IconButton, Skeleton } from './ui';

/** Discussion of a publication, in the detail page's side column. */
export function Comments({ project, itemId, trashed }: { project: Project; itemId: string; trashed: boolean }) {
  const { me } = useApp();
  const [comments, setComments] = useState<Comment[] | null>(null);
  const [draft, setDraft] = useState('');
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState<{ id: string; body: string } | null>(null);
  const load = useCallback(() => api.comments(itemId).then(setComments, () => setComments([])), [itemId]);
  useEffect(() => {
    load();
  }, [load]);
  const canComment = me.scope !== 'read' && !trashed;

  async function send() {
    if (!draft.trim()) return;
    setBusy(true);
    try {
      await api.addComment(itemId, draft.trim());
      setDraft('');
      load();
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      setBusy(false);
    }
  }
  async function saveEdit() {
    if (!editing?.body.trim()) return;
    try {
      await api.editComment(editing.id, editing.body.trim());
      setEditing(null);
      load();
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  async function remove(c: Comment) {
    try {
      await api.deleteComment(c.id);
      toast(t('comments.deleted'));
      load();
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }

  return (
    <section className="card side-card comments" aria-labelledby="comments-title">
      <h3 className="section-title row" id="comments-title">
        <MessageSquare size={15} aria-hidden /> {comments ? tn('comments.count', comments.length) : t('comments.title')}
      </h3>
      {comments === null && <Skeleton height={40} />}
      <ol className="comment-list">
        {comments?.map((c) => (
          <li key={c.id} className="comment">
            <div className="comment-head">
              <Avatar id={c.author_id} name={c.author} size={28} round />
              <strong className="truncate">{c.author}</strong>
              {c.via && (
                <span className="badge via" title={t('activity.viaHint')}>
                  <Bot size={12} aria-hidden /> {c.via}
                </span>
              )}
              <time className="muted xsmall" dateTime={c.created_at} title={fullDate(c.created_at)}>
                {when(c.created_at)}
                {c.edited_at && ` · ${t('comments.edited')}`}
              </time>
              <span className="spacer" />
              {c.author_id === me.id && editing?.id !== c.id && me.scope !== 'read' && (
                <IconButton size="sm" icon={Pencil} label={t('comments.edit')} onClick={() => setEditing({ id: c.id, body: c.body })} />
              )}
              {(c.author_id === me.id || project.role === 'owner') && me.scope !== 'read' && <IconButton size="sm" icon={Trash2} label={t('comments.delete')} onClick={() => remove(c)} />}
            </div>
            {editing?.id === c.id ? (
              <div className="stack-sm">
                <textarea className="textarea" aria-label={t('comments.edit')} value={editing.body} onChange={(e) => setEditing({ ...editing, body: e.target.value })} rows={3} maxLength={10000} />
                <div className="row">
                  <Button size="sm" variant="primary" onClick={saveEdit}>
                    {t('common.save')}
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => setEditing(null)}>
                    {t('common.cancel')}
                  </Button>
                </div>
              </div>
            ) : (
              <div className="comment-body">
                <Markdown text={c.body} />
              </div>
            )}
          </li>
        ))}
      </ol>
      {comments?.length === 0 && <p className="muted small">{t('comments.empty')}</p>}
      {canComment && (
        <div className="comment-new">
          <label className="sr-only" htmlFor="new-comment">
            {t('comments.add')}
          </label>
          <textarea
            id="new-comment"
            className="textarea"
            rows={3}
            maxLength={10000}
            placeholder={t('comments.placeholder')}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
                e.preventDefault();
                send();
              }
            }}
          />
          <div className="row-between">
            <span className="muted xsmall">{t('comments.hint')}</span>
            <Button size="sm" variant="primary" loading={busy} disabled={!draft.trim()} onClick={send}>
              {t('comments.send')}
            </Button>
          </div>
        </div>
      )}
    </section>
  );
}
