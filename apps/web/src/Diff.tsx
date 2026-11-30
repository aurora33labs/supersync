import { diffLines, diffWords } from 'diff';
import { Columns2, Rows2 } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { thumbnailUrl } from './api';
import { hasThumbnail } from './files';
import { bytes } from './format';
import { t, tn } from './i18n';
import { prefs } from './store';
import type { Attachment, Revision } from './types';
import { Button, Segmented } from './ui';

type Block = { kind: 'same'; text: string } | { kind: 'change'; removed: string; added: string };

/** Line diff grouped into unchanged runs and changes (what was removed next to what replaced it). */
export function diffBlocks(before: string, after: string): Block[] {
  const blocks: Block[] = [];
  for (const part of diffLines(before, after)) {
    const last = blocks.at(-1);
    if (!part.added && !part.removed) blocks.push({ kind: 'same', text: part.value });
    else if (last?.kind === 'change' && (part.added ? !last.added : !last.removed)) {
      if (part.added) last.added = part.value;
      else last.removed = part.value;
    } else blocks.push({ kind: 'change', removed: part.removed ? part.value : '', added: part.added ? part.value : '' });
  }
  return blocks;
}

/** Words that differ between a removed and an added run, marked on each side. */
function wordMarks(removed: string, added: string) {
  const parts = diffWords(removed, added);
  return {
    before: parts.filter((p) => !p.added).map((p, i) => (p.removed ? <del key={i}>{p.value}</del> : <span key={i}>{p.value}</span>)),
    after: parts.filter((p) => !p.removed).map((p, i) => (p.added ? <ins key={i}>{p.value}</ins> : <span key={i}>{p.value}</span>)),
  };
}

/** Long unchanged stretches keep a few lines of context around the changes. */
function context(text: string, first: boolean, last: boolean): ReactNode {
  const lines = text.replace(/\n$/, '').split('\n');
  const keep = 3;
  if (lines.length <= keep * 2 + 1) return text;
  const head = first ? [] : lines.slice(0, keep);
  const tail = last ? [] : lines.slice(-keep);
  const hidden = lines.length - head.length - tail.length;
  return (
    <>
      {head.length > 0 && head.join('\n') + '\n'}
      <span className="diff-gap">{tn('diff.unchangedLines', hidden)}</span>
      {'\n'}
      {tail.length > 0 && tail.join('\n') + '\n'}
    </>
  );
}

type FileChange = { name: string; status: 'added' | 'removed' | 'changed'; before?: Attachment; after?: Attachment };
function fileChanges(before: Revision, after: Revision): FileChange[] {
  const out: FileChange[] = [];
  for (const a of after.attachments) {
    const b = before.attachments.find((x) => x.name === a.name);
    if (!b) out.push({ name: a.name, status: 'added', after: a });
    else if (b.sha256 !== a.sha256) out.push({ name: a.name, status: 'changed', before: b, after: a });
  }
  for (const b of before.attachments) if (!after.attachments.some((x) => x.name === b.name)) out.push({ name: b.name, status: 'removed', before: b });
  return out;
}

function Thumb({ rev, file }: { rev: Revision; file?: Attachment }) {
  if (!file || !hasThumbnail(file.name, file.media_type)) return null;
  return <img className="diff-thumb" src={thumbnailUrl(rev.item_id, rev.version, file.id)} alt={t('diff.versionOf', { version: rev.version, name: file.name })} loading="lazy" />;
}

/** What changed between two versions: title, text (by line and word, inline or side by side) and files. */
export function Diff({ before, after, onClose, heading }: { before: Revision; after: Revision; onClose?: () => void; heading?: string }) {
  const [layout, setLayout] = useState<'inline' | 'split'>(() => (prefs.get('diff-layout') === 'split' ? 'split' : 'inline'));
  const choose = (l: 'inline' | 'split') => {
    setLayout(l);
    prefs.set('diff-layout', l);
  };
  const titleChanged = before.title !== after.title;
  const blocks = diffBlocks(before.body, after.body);
  const textChanged = blocks.some((b) => b.kind === 'change');
  const files = fileChanges(before, after);
  const tagsBefore = before.tags.join(', ');
  const tagsAfter = after.tags.join(', ');
  return (
    <section className="card diff">
      <div className="row-between">
        <h3>{heading ?? t('item.changes', { from: before.version, to: after.version })}</h3>
        <div className="row">
          {textChanged && (
            <Segmented
              label={t('diff.layout')}
              value={layout}
              onChange={choose}
              options={[
                { value: 'inline', label: <span className="hide-sm">{t('diff.inline')}</span>, icon: Rows2 },
                { value: 'split', label: <span className="hide-sm">{t('diff.split')}</span>, icon: Columns2 },
              ]}
            />
          )}
          {onClose && (
            <Button size="sm" variant="ghost" onClick={onClose}>
              {t('common.close')}
            </Button>
          )}
        </div>
      </div>
      {!titleChanged && !textChanged && !files.length && tagsBefore === tagsAfter && <p className="muted">{t('item.noChanges')}</p>}
      {titleChanged && (
        <p>
          {t('item.titleLabel')}: <del>{before.title}</del> → <ins>{after.title}</ins>
        </p>
      )}
      {tagsBefore !== tagsAfter && (
        <p>
          {t('composer.tags')}: <del>{tagsBefore || '—'}</del> → <ins>{tagsAfter || '—'}</ins>
        </p>
      )}
      {textChanged &&
        (layout === 'inline' ? (
          <pre className="diff-text">
            {blocks.map((b, i) => {
              if (b.kind === 'same')
                return (
                  <span key={i} className="same">
                    {context(b.text, i === 0, i === blocks.length - 1)}
                  </span>
                );
              const marks = wordMarks(b.removed, b.added);
              return (
                <span key={i}>
                  {b.removed && <span className="removed-block">{marks.before}</span>}
                  {b.added && <span className="added-block">{marks.after}</span>}
                </span>
              );
            })}
          </pre>
        ) : (
          <div className="diff-split" role="table" aria-label={t('diff.split')}>
            <div role="row" className="diff-split-head">
              <span role="columnheader">v{before.version}</span>
              <span role="columnheader">v{after.version}</span>
            </div>
            {blocks.map((b, i) => {
              if (b.kind === 'same') {
                const text = context(b.text, i === 0, i === blocks.length - 1);
                return (
                  <div role="row" key={i} className="same">
                    <pre role="cell">{text}</pre>
                    <pre role="cell">{text}</pre>
                  </div>
                );
              }
              const marks = wordMarks(b.removed, b.added);
              return (
                <div role="row" key={i}>
                  <pre role="cell" className={b.removed ? 'removed-block' : ''}>
                    {marks.before}
                  </pre>
                  <pre role="cell" className={b.added ? 'added-block' : ''}>
                    {marks.after}
                  </pre>
                </div>
              );
            })}
          </div>
        ))}
      {files.length > 0 && (
        <ul className="diff-files">
          {files.map((f) => (
            <li key={`${f.status}:${f.name}`}>
              <span className={`badge diff-${f.status}`}>{t(`diff.file.${f.status}`)}</span>
              <span className="truncate">{f.name}</span>
              <span className="muted xsmall">
                {f.before && bytes(f.before.size)}
                {f.before && f.after && ' → '}
                {f.after && bytes(f.after.size)}
              </span>
              {(f.before || f.after) && (
                <span className="diff-thumbs">
                  <Thumb rev={before} file={f.before} />
                  <Thumb rev={after} file={f.after} />
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
