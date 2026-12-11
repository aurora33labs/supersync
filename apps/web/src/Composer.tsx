import { Columns2, Eye, FileUp, Pause, Pencil, Play, RotateCcw, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { ApiError, api } from './api';
import { useApp } from './context';
import { FileIcon } from './FileIcon';
import { rebaseAttachments } from './files';
import { bytes } from './format';
import { errorText, t } from './i18n';
import { Diff, Later } from './lazy';
import { Markdown } from './Markdown';
import { navigate, paths, setNavigationGuard } from './router';
import { handoff, prefs, toast } from './store';
import type { Attachment, Project, Publication, Revision } from './types';
import { Button, Callout, CenterSpinner, ErrorState, Field, IconButton, PageHeader, Segmented, TagInput } from './ui';
import { Upload, UploadPaused } from './upload';

interface Pending {
  key: string;
  upload: Upload;
  promise: Promise<string> | null;
  error: string;
}
type Mode = 'write' | 'split' | 'preview';
interface Draft {
  title: string;
  tags: string[];
  body: string;
  /** Version the edits started from; missing in drafts saved by older releases. */
  base?: number;
}

/** Create a publication, or a new revision of `itemId`. */
export function Composer({ project, itemId }: { project: Project; itemId?: string }) {
  const { instance } = useApp();
  const draftKey = `draft:${project.id}:${itemId ?? 'new'}`;
  const [base, setBase] = useState<Revision | null>(null);
  const [title, setTitle] = useState('');
  const [tags, setTags] = useState<string[]>([]);
  const [body, setBody] = useState('');
  const [kept, setKept] = useState<Attachment[]>([]);
  const [pending, setPending] = useState<Pending[]>([]);
  const [mode, setMode] = useState<Mode>(() => (prefs.get('composer-mode') as Mode) || (window.innerWidth > 1100 ? 'split' : 'write'));
  const [dragging, setDragging] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [loadError, setLoadError] = useState<unknown>(null);
  const [conflict, setConflict] = useState(false);
  const [restored, setRestored] = useState(false);
  // Version a restored draft was written against, when newer versions were saved since then.
  // Saving sends it as the base, so the server reports the conflict instead of overwriting them.
  const [staleBase, setStaleBase] = useState<number | null>(null);
  // During a conflict: what others saved since this edit started.
  const [theirs, setTheirs] = useState<{ from: Revision; to: Revision } | null>(null);
  // One idempotency key per draft: retries after a network error can't publish twice.
  const idempotencyKey = useRef(crypto.randomUUID());
  const fileInput = useRef<HTMLInputElement>(null);
  const form = useRef<HTMLFormElement>(null);
  const [, rerender] = useState(0);

  // Files dropped on the catalog arrive here; an unsent draft comes back from the last visit.
  useEffect(() => {
    const dropped = handoff.take();
    if (dropped.length) addFiles(dropped);
    if (!itemId) {
      const saved = readDraft(draftKey);
      if (saved && (saved.title || saved.body)) {
        setTitle(saved.title);
        setTags(saved.tags);
        setBody(saved.body);
        setRestored(true);
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!itemId) return;
    api.item(itemId).then((r) => {
      setBase(r);
      const saved = readDraft(draftKey);
      const useDraft = saved && (saved.body !== r.body || saved.title !== r.title);
      setTitle(useDraft ? saved.title : r.title);
      setTags(useDraft ? saved.tags : r.tags);
      setBody(useDraft ? saved.body : r.body);
      setRestored(!!useDraft);
      setKept(r.attachments);
      if (useDraft && saved.base !== r.version) {
        setStaleBase(saved.base ?? 0);
        setConflict(true);
      }
    }, setLoadError);
  }, [itemId, draftKey]);

  // Keep a local copy of the text so a closed tab or crash loses nothing.
  useEffect(() => {
    if (itemId && !base) return;
    const timer = setTimeout(() => {
      const changed = title !== (base?.title ?? '') || body !== (base?.body ?? '') || tags.join() !== (base?.tags ?? []).join();
      if (changed && (title || body)) prefs.set(draftKey, JSON.stringify({ title, tags, body, base: staleBase ?? base?.version } satisfies Draft));
      else prefs.remove(draftKey);
    }, 400);
    return () => clearTimeout(timer);
  }, [title, tags, body, base, staleBase, itemId, draftKey]);

  // Warn before leaving with files still uploading or unsaved edits.
  const dirty =
    pending.length > 0 ||
    body.trim() !== (base?.body ?? '').trim() ||
    title !== (base?.title ?? '') ||
    tags.join('\n') !== (base?.tags ?? []).join('\n') ||
    kept.length !== (base?.attachments.length ?? 0);
  useEffect(() => {
    if (!dirty || busy) return;
    const handler = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener('beforeunload', handler);
    setNavigationGuard(t('composer.leaveConfirm'));
    return () => {
      window.removeEventListener('beforeunload', handler);
      setNavigationGuard(null);
    };
  }, [dirty, busy]);

  const chooseMode = (m: Mode) => {
    setMode(m);
    prefs.set('composer-mode', m);
  };

  async function showTheirChanges() {
    try {
      const to = await api.item(itemId!);
      const from = staleBase ? await api.revision(itemId!, staleBase) : base!;
      setTheirs({ from, to });
    } catch (e) {
      setError(errorText(e));
    }
  }

  /** After a conflict: keep the user's edits but target the newest version. Files added in the
   *  newer version are kept; files this edit removed stay removed. */
  async function rebase() {
    try {
      const latest = await api.item(itemId!);
      setKept(rebaseAttachments(base?.attachments ?? [], kept, latest.attachments));
      setBase(latest);
      setStaleBase(null);
      setConflict(false);
      setTheirs(null);
      toast(t('composer.rebased'));
    } catch (e) {
      setError(errorText(e));
    }
  }

  function addFiles(files: FileList | File[]) {
    const limit = instance.max_file_size;
    const accepted = Array.from(files).filter((file) => {
      if (limit && file.size > limit) toast(t('composer.tooLarge', { name: file.name, size: bytes(limit) }), 'error');
      return !limit || file.size <= limit;
    });
    if (!accepted.length) return;
    // A file with the name of one already attached replaces it, as agents' uploads do.
    const names = new Set(accepted.map((f) => f.name));
    const replaced = kept.filter((a) => names.has(a.name));
    if (replaced.length) {
      setKept((k) => k.filter((a) => !names.has(a.name)));
      replaced.forEach((a) => toast(t('composer.replaces', { name: a.name })));
    }
    setPending((p) => {
      p.filter((x) => names.has(x.upload.file.name)).forEach((x) => x.upload.discard());
      return p.filter((x) => !names.has(x.upload.file.name));
    });
    const added = accepted.map((file) => {
      const entry: Pending = { key: crypto.randomUUID(), upload: new Upload(project.id, file, () => rerender((n) => n + 1)), promise: null, error: '' };
      run(entry);
      return entry;
    });
    setPending((p) => [...p, ...added]);
    setTitle((current) => current || (added.length === 1 ? added[0].upload.file.name : current));
  }

  function run(entry: Pending) {
    entry.error = '';
    entry.promise = entry.upload.start();
    entry.promise.catch((e) => {
      if (!(e instanceof UploadPaused)) entry.error = errorText(e);
      rerender((n) => n + 1);
    });
  }

  function remove(entry: Pending) {
    entry.upload.discard();
    setPending((p) => p.filter((x) => x !== entry));
  }

  async function submit(e?: React.FormEvent) {
    e?.preventDefault();
    if (!canSubmit) return;
    setError('');
    setConflict(false);
    setBusy(true);
    try {
      for (const entry of pending) {
        if (entry.upload.progress.phase === 'paused' || entry.upload.progress.phase === 'error') run(entry);
      }
      const uploaded = await Promise.all(pending.map((p) => p.promise!));
      const uploadIds = [...kept.map((a) => a.upload_id), ...uploaded];
      const input: Publication = {
        kind: base?.kind ?? (uploadIds.length ? 'file' : 'note'),
        title: title.trim(),
        body,
        tags,
        upload_ids: uploadIds,
        base_version: staleBase ?? base?.version ?? null,
        origin: 'web',
      };
      const result = itemId ? await api.revise(itemId, input, idempotencyKey.current) : await api.publish(project.id, input, idempotencyKey.current);
      setPending([]);
      prefs.remove(draftKey);
      setNavigationGuard(null);
      toast(itemId ? t('composer.savedVersion', { version: result.version }) : t('composer.published'));
      navigate(paths.item(project.id, result.id), true);
    } catch (err) {
      // The server answered definitively, so a retry with edited content needs a fresh key.
      if (err instanceof ApiError) idempotencyKey.current = crypto.randomUUID();
      if (err instanceof UploadPaused) setError(t('composer.pausedUploads'));
      else if (err instanceof ApiError && err.status === 409 && itemId) setConflict(true);
      else setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  // Editing starts from the loaded revision; rendering the form earlier would let typing be overwritten.
  if (itemId && !base)
    return loadError != null ? (
      <div className="page narrow">
        <ErrorState error={loadError} />
      </div>
    ) : (
      <CenterSpinner />
    );

  const uploading = pending.some((p) => p.upload.progress.phase !== 'done');
  const canSubmit = !!title.trim() && (!!body.trim() || kept.length > 0 || pending.length > 0) && !busy;
  const back = itemId ? paths.item(project.id, itemId) : paths.catalog(project.id);
  const discard = () => {
    prefs.remove(draftKey);
    setRestored(false);
    setStaleBase(null);
    setConflict(false);
    if (base) {
      setTitle(base.title);
      setTags(base.tags);
      setBody(base.body);
    } else {
      setTitle('');
      setTags([]);
      setBody('');
    }
  };

  return (
    <form
      ref={form}
      className={`page composer ${dragging ? 'dragging' : ''}`}
      onSubmit={submit}
      onKeyDown={(e) => {
        if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
          e.preventDefault();
          submit();
        }
      }}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes('Files')) {
          e.preventDefault();
          setDragging(true);
        }
      }}
      onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node) && setDragging(false)}
      onDrop={(e) => {
        e.preventDefault();
        setDragging(false);
        if (e.dataTransfer.files.length) addFiles(e.dataTransfer.files);
      }}
    >
      <PageHeader
        back={{ to: back, label: itemId ? t('composer.backToItem') : project.name }}
        title={itemId ? t('composer.editTitle', { version: base?.version ?? '' }) : t('composer.new')}
        description={itemId ? t('composer.editHint') : t('composer.newHint', { project: project.name })}
        actions={
          <>
            <Button onClick={() => navigate(back)}>{t('common.cancel')}</Button>
            <Button type="submit" variant="primary" loading={busy} disabled={!canSubmit} title={`${t('composer.publish')} (Ctrl+Enter)`}>
              {busy && uploading ? t('composer.waitingUploads') : itemId ? t('composer.saveVersion') : t('composer.publish')}
            </Button>
          </>
        }
      />

      {restored && (
        <Callout tone="info">
          <span className="row-between">
            <span>{t('composer.draftRestored')}</span>
            <Button size="sm" variant="ghost" icon={RotateCcw} onClick={discard}>
              {t('composer.discardDraft')}
            </Button>
          </span>
        </Callout>
      )}
      {conflict && (
        <Callout tone="warning">
          {t('composer.conflict')}{' '}
          <a href={paths.item(project.id, itemId!)} target="_blank" rel="noopener">
            {t('composer.openLatest')}
          </a>{' '}
          ·{' '}
          <button type="button" className="btn-link" onClick={rebase}>
            {t('composer.saveOverLatest')}
          </button>{' '}
          ·{' '}
          <button type="button" className="btn-link" onClick={() => (theirs ? setTheirs(null) : showTheirChanges())}>
            {theirs ? t('composer.hideTheirChanges') : t('composer.showTheirChanges')}
          </button>
        </Callout>
      )}
      {conflict && theirs && theirs.from.version !== theirs.to.version && (
        <Later>
          <Diff before={theirs.from} after={theirs.to} heading={t('composer.theirChanges', { from: theirs.from.version, to: theirs.to.version })} />
        </Later>
      )}

      <div className="composer-fields">
        <Field label={t('composer.title')}>
          {(id) => <input id={id} className="input input-lg" value={title} onChange={(e) => setTitle(e.target.value)} required maxLength={200} placeholder={t('composer.titlePlaceholder')} autoFocus={!itemId} />}
        </Field>
        <Field label={t('composer.tags')} optional hint={t('composer.tagsHint')}>
          {(id) => <TagInput id={id} value={tags} onChange={setTags} placeholder={t('composer.tagsPlaceholder')} />}
        </Field>
      </div>

      <div className="field">
        <div className="row-between">
          <span className="field-label">{t('composer.body')}</span>
          <Segmented
            label={t('composer.mode')}
            value={mode}
            onChange={chooseMode}
            options={[
              { value: 'write', label: t('composer.write'), icon: Pencil },
              { value: 'split', label: <span className="hide-sm">{t('composer.split')}</span>, icon: Columns2 },
              { value: 'preview', label: t('composer.preview'), icon: Eye },
            ]}
          />
        </div>
        <div className={`editor editor-${mode}`}>
          {mode !== 'preview' && (
            <textarea
              className="textarea editor-input"
              aria-label={t('composer.body')}
              value={body}
              onChange={(e) => setBody(e.target.value)}
              onPaste={(e) => {
                if (e.clipboardData.files.length) {
                  e.preventDefault();
                  addFiles(e.clipboardData.files);
                }
              }}
              placeholder={t('composer.bodyPlaceholder')}
            />
          )}
          {mode !== 'write' && <div className="editor-preview">{body.trim() ? <Markdown text={body} /> : <p className="muted">{t('composer.nothingToPreview')}</p>}</div>}
        </div>
        <span className="field-hint">{t('composer.markdownHint')}</span>
      </div>

      <div className="field">
        <span className="field-label">{t('composer.files')}</span>
        <button type="button" className="dropzone" onClick={() => fileInput.current?.click()}>
          <FileUp size={22} aria-hidden />
          <span>
            <strong>{t('composer.chooseFiles')}</strong> {t('composer.orDrop')}
          </span>
          <span className="muted xsmall">{t('composer.resumable', { size: bytes(instance.max_file_size) })}</span>
        </button>
        <input ref={fileInput} type="file" multiple hidden onChange={(e) => e.target.files && addFiles(e.target.files)} />
        {pending.length > 1 && (
          <span className="muted xsmall" role="status">
            {t('composer.totalProgress', {
              done: bytes(pending.reduce((n, p) => n + (p.upload.progress.phase === 'hashing' ? 0 : p.upload.progress.done), 0)),
              total: bytes(pending.reduce((n, p) => n + p.upload.progress.total, 0)),
            })}
          </span>
        )}
        {(kept.length > 0 || pending.length > 0) && (
          <ul className="uploads">
            {kept.map((a) => (
              <li key={a.id} className="upload">
                <FileIcon name={a.name} mediaType={a.media_type} size="sm" />
                <span className="upload-main">
                  <span className="upload-name">{a.name}</span>
                  <span className="muted xsmall">
                    {bytes(a.size)} · {t('composer.alreadyPublished')}
                  </span>
                </span>
                <IconButton size="sm" icon={X} label={t('composer.removeFile', { name: a.name })} onClick={() => setKept(kept.filter((k) => k !== a))} />
              </li>
            ))}
            {pending.map((entry) => {
              const { phase, done, total } = entry.upload.progress;
              const pct = total ? Math.round((done / total) * 100) : 100;
              return (
                <li key={entry.key} className={`upload ${phase}`}>
                  <FileIcon name={entry.upload.file.name} mediaType={entry.upload.file.type} size="sm" />
                  <span className="upload-main">
                    <span className="upload-name">{entry.upload.file.name}</span>
                    <span className="muted xsmall">
                      {bytes(total)} · {t(`upload.${phase}`)}
                      {phase !== 'done' && ` ${pct}%`}
                      {entry.upload.resumed && phase !== 'done' && ` · ${t('upload.resumed')}`}
                    </span>
                    {phase !== 'done' && (
                      <span className="meter">
                        <span style={{ width: `${pct}%` }} className={phase === 'error' ? 'danger' : ''} />
                      </span>
                    )}
                    {entry.error && <span className="error-text">{entry.error}</span>}
                  </span>
                  {(phase === 'uploading' || phase === 'hashing') && <IconButton size="sm" icon={Pause} label={t('upload.pause')} onClick={() => entry.upload.pause()} />}
                  {(phase === 'paused' || phase === 'error') && <IconButton size="sm" icon={Play} label={phase === 'error' ? t('common.retry') : t('upload.resume')} onClick={() => run(entry)} />}
                  <IconButton size="sm" icon={X} label={t('composer.removeFile', { name: entry.upload.file.name })} onClick={() => remove(entry)} />
                </li>
              );
            })}
          </ul>
        )}
      </div>

      {error && <Callout tone="danger">{error}</Callout>}
      <div className="form-actions">
        <span className="muted xsmall hide-sm" style={{ marginRight: 'auto' }}>
          {t('composer.shortcutHint')}
        </span>
        <Button type="submit" variant="primary" size="lg" loading={busy} disabled={!canSubmit}>
          {busy && uploading ? t('composer.waitingUploads') : itemId ? t('composer.saveVersion') : t('composer.publish')}
        </Button>
      </div>
      {dragging && (
        <div className="drop-overlay">
          <FileUp size={36} />
          <strong>{t('composer.dropHere')}</strong>
        </div>
      )}
    </form>
  );
}

function readDraft(key: string): Draft | null {
  try {
    const d = JSON.parse(prefs.get(key) ?? 'null');
    return d && typeof d.title === 'string' && typeof d.body === 'string' && Array.isArray(d.tags) ? d : null;
  } catch {
    return null;
  }
}
