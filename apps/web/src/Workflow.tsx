import { ArrowDown, ArrowUp, ChevronDown, Plus, Trash2, Workflow as WorkflowIcon } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { errorText, t, tn, type MessageKey } from './i18n';
import { toast } from './store';
import type { ItemStatus, Project, StatusCategory, StatusColor, Workflow, WorkflowStatus } from './types';
import { paths } from './router';
import { Button, Callout, Field, IconButton, LinkButton, Menu } from './ui';

export const CATEGORIES: StatusCategory[] = ['todo', 'active', 'done', 'closed'];
export const COLORS: StatusColor[] = ['gray', 'blue', 'teal', 'green', 'amber', 'orange', 'red', 'pink', 'violet'];
const MAX = 12;

type Draft = { id?: string; name: string; color: StatusColor; category: StatusCategory; count: number };
export type TemplateKey = 'basic' | 'social';
/** Same names, colors and categories as the server's templates (`workflow.rs`). */
export const TEMPLATES: Record<TemplateKey, [MessageKey, StatusColor, StatusCategory][]> = {
  basic: [
    ['workflow.t.draft', 'gray', 'todo'],
    ['workflow.t.inReview', 'amber', 'active'],
    ['workflow.t.approved', 'blue', 'active'],
    ['workflow.t.final', 'green', 'done'],
    ['workflow.t.discarded', 'red', 'closed'],
  ],
  social: [
    ['workflow.t.new', 'gray', 'todo'],
    ['workflow.t.inReview', 'amber', 'active'],
    ['workflow.t.approved', 'blue', 'active'],
    ['workflow.t.scheduled', 'violet', 'active'],
    ['workflow.t.published', 'green', 'done'],
    ['workflow.t.discarded', 'red', 'closed'],
  ],
};

/** Choosing a new project's workflow: one card per template, with its statuses. */
export function TemplatePicker({ value, onChange }: { value: TemplateKey; onChange: (key: TemplateKey) => void }) {
  return (
    <div className="template-picker" role="radiogroup" aria-label={t('project.workflow')}>
      {(Object.keys(TEMPLATES) as TemplateKey[]).map((key) => (
        <label key={key} className="template-option" data-checked={value === key || undefined}>
          <input type="radio" name="workflow-template" value={key} checked={value === key} onChange={() => onChange(key)} />
          <span className="stack-xs">
            <strong>{t(`workflow.template.${key}` as MessageKey)}</strong>
            <span className="muted small">{t(`workflow.template.${key}Hint` as MessageKey)}</span>
            <span className="template-statuses">
              {TEMPLATES[key].map(([name, color]) => (
                <StatusBadge key={name} status={{ name: t(name), color }} />
              ))}
            </span>
          </span>
        </label>
      ))}
    </div>
  );
}

/** For owners of projects that got the default workflow automatically: review it or keep it. */
export function AutoWorkflowNotice({ project, workflow, onDone }: { project: Project; workflow: Workflow; onDone: () => void }) {
  if (!workflow.automatic || project.role !== 'owner') return null;
  async function keep() {
    try {
      await api.ackWorkflow(project.id);
      onDone();
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  return (
    <Callout tone="info">
      <div className="stack-xs">
        <strong>{t('workflow.auto.title')}</strong>
        <span>{t('workflow.auto.body', { names: workflow.statuses.map((s) => s.name).join(' · '), first: workflow.statuses[0]?.name ?? '' })}</span>
      </div>
      <div className="row auto-workflow-actions">
        <LinkButton size="sm" to={`${paths.projectSettings(project.id)}#workflow`}>
          {t('workflow.auto.review')}
        </LinkButton>
        <Button size="sm" variant="ghost" onClick={keep}>
          {t('workflow.auto.keep')}
        </Button>
      </div>
    </Callout>
  );
}

/** The project's workflow; `null` while loading (empty `statuses` only if it failed to load). */
export function useWorkflow(project: string) {
  const [workflow, setWorkflow] = useState<Workflow | null>(null);
  const reload = useCallback(() => api.workflow(project).then(setWorkflow, () => setWorkflow({ statuses: [], automatic: false })), [project]);
  useEffect(() => {
    setWorkflow(null);
    reload();
  }, [reload]);
  return { workflow, reload };
}

export function StatusBadge({ status }: { status: Pick<ItemStatus, 'name' | 'color'> }) {
  return (
    <span className="status-pill" data-color={status.color}>
      <span className="status-dot" aria-hidden />
      <span className="truncate">{status.name}</span>
    </span>
  );
}

/** The current status; people who can edit pick another from a menu. */
export function StatusPicker({ status, statuses, onChange }: { status: ItemStatus; statuses?: WorkflowStatus[]; onChange?: (s: WorkflowStatus) => void }) {
  if (!onChange || !statuses?.length) return <StatusBadge status={status} />;
  return (
    <Menu
      align="start"
      trigger={
        <button type="button" className="status-pill status-button" data-color={status.color} aria-label={t('workflow.change', { name: status.name })}>
          <span className="status-dot" aria-hidden />
          <span className="truncate">{status.name}</span>
          <ChevronDown size={14} aria-hidden />
        </button>
      }
      items={[
        { heading: t('workflow.moveTo') },
        ...statuses.map((s) => ({ label: s.name, checked: s.id === status.id, onSelect: () => s.id !== status.id && onChange(s) })),
      ]}
    />
  );
}

/** Chips to filter the catalog by status, plus "Pending" (every status still to do). */
export function StatusFilter({ workflow, status, stage, onChange }: { workflow: Workflow; status: string; stage: string; onChange: (next: { status: string | null; stage: string | null }) => void }) {
  const pending = workflow.statuses.filter((s) => s.category === 'todo' || s.category === 'active').reduce((n, s) => n + s.count, 0);
  return (
    <div className="chips status-filter" role="radiogroup" aria-label={t('workflow.filter')}>
      <button role="radio" aria-checked={!status && !stage} className="chip" onClick={() => onChange({ status: null, stage: null })}>
        {t('workflow.anyStatus')}
      </button>
      <button role="radio" aria-checked={stage === 'open' && !status} className="chip" onClick={() => onChange({ status: null, stage: 'open' })}>
        {t('workflow.pending')} <span className="chip-count">{pending}</span>
      </button>
      {workflow.statuses.map((s) => (
        <button key={s.id} role="radio" aria-checked={status === s.id} className="chip" onClick={() => onChange({ status: s.id, stage: null })}>
          <span className="status-dot" data-color={s.color} aria-hidden /> {s.name} <span className="chip-count">{s.count}</span>
        </button>
      ))}
    </div>
  );
}

/** Moves the selection to one status. */
export function BulkStatusMenu({ project, statuses, items, onDone }: { project: string; statuses: WorkflowStatus[]; items: string[]; onDone: () => void }) {
  async function move(s: WorkflowStatus) {
    try {
      const r = await api.setStatusMany(project, items, s.id);
      toast(tn('workflow.moved', r.changed, { name: s.name }));
      onDone();
    } catch (e) {
      toast(errorText(e), 'error');
    }
  }
  return (
    <Menu
      trigger={
        <Button size="sm" icon={WorkflowIcon}>
          {t('workflow.status')}
        </Button>
      }
      items={[{ heading: t('workflow.moveTo') }, ...statuses.map((s) => ({ label: s.name, onSelect: () => move(s) }))]}
    />
  );
}

/** Project settings: owners rename, recolor, reorder, add or remove statuses, or start over from a template. */
export function WorkflowCard({ project }: { project: Project }) {
  const { workflow, reload } = useWorkflow(project.id);
  const [draft, setDraft] = useState<Draft[]>([]);
  const [reassign, setReassign] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (workflow) setDraft(workflow.statuses.map((s) => ({ ...s })));
    setReassign({});
  }, [workflow]);
  if (!workflow || !workflow.statuses.length) return null;
  const removed = workflow.statuses.filter((s) => s.count > 0 && !draft.some((d) => d.id === s.id));
  const names = draft.map((d) => d.name.trim());
  const valid = draft.length >= 2 && names.every((n) => n && !n.includes(',')) && new Set(names.map((n) => n.toLowerCase())).size === names.length && removed.every((s) => reassign[s.id]);
  const dirty = JSON.stringify(draft.map(({ count: _, ...d }) => d)) !== JSON.stringify(workflow.statuses.map(({ count: _, ...d }) => d));

  const update = (i: number, patch: Partial<Draft>) => setDraft(draft.map((d, j) => (j === i ? { ...d, ...patch } : d)));
  const swap = (i: number, j: number) => {
    const next = [...draft];
    [next[i], next[j]] = [next[j], next[i]];
    setDraft(next);
  };
  // Statuses with the same name keep their id, so their publications stay put.
  const start = (template: TemplateKey) =>
    setDraft(
      TEMPLATES[template].map(([key, color, category]) => {
        const name = t(key);
        const same = workflow.statuses.find((s) => s.name.toLowerCase() === name.toLowerCase());
        return { id: same?.id, name, color, category, count: same?.count ?? 0 };
      }),
    );

  async function save() {
    setBusy(true);
    try {
      await api.setWorkflow(project.id, {
        statuses: draft.map(({ id, name, color, category }) => ({ id, name: name.trim(), color, category })),
        reassign: Object.fromEntries(removed.map((s) => [s.id, reassign[s.id]])),
      });
      toast(t('workflow.saved'));
      await reload();
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card" id="workflow">
      <div className="card-header">
        <div>
          <h2>
            <WorkflowIcon size={18} aria-hidden /> {t('workflow.title')}
          </h2>
          <p className="muted small">{t('workflow.hint')}</p>
        </div>
        <Menu
          trigger={<Button size="sm">{t('workflow.useTemplate')}</Button>}
          items={(Object.keys(TEMPLATES) as TemplateKey[]).map((key) => ({ label: t(`workflow.template.${key}` as MessageKey), onSelect: () => start(key) }))}
        />
      </div>
      <div className="card-body stack-sm">
        <ol className="workflow-list">
          {draft.map((d, i) => (
            <li key={d.id ?? `new-${i}`} className="workflow-row">
              <span className="status-dot" data-color={d.color} aria-hidden />
              <input className="input" aria-label={t('workflow.name', { n: i + 1 })} value={d.name} maxLength={40} onChange={(e) => update(i, { name: e.target.value })} />
              <select className="select" aria-label={t('workflow.color', { n: i + 1 })} value={d.color} onChange={(e) => update(i, { color: e.target.value as StatusColor })}>
                {COLORS.map((c) => (
                  <option key={c} value={c}>
                    {t(`workflow.colors.${c}` as MessageKey)}
                  </option>
                ))}
              </select>
              <select className="select" aria-label={t('workflow.category', { n: i + 1 })} value={d.category} onChange={(e) => update(i, { category: e.target.value as StatusCategory })}>
                {CATEGORIES.map((c) => (
                  <option key={c} value={c}>
                    {t(`workflow.categories.${c}` as MessageKey)}
                  </option>
                ))}
              </select>
              <span className="row workflow-row-actions">
                <IconButton size="sm" icon={ArrowUp} label={t('workflow.up', { name: d.name })} disabled={i === 0} onClick={() => swap(i, i - 1)} />
                <IconButton size="sm" icon={ArrowDown} label={t('workflow.down', { name: d.name })} disabled={i === draft.length - 1} onClick={() => swap(i, i + 1)} />
                <IconButton size="sm" icon={Trash2} variant="danger-ghost" label={t('workflow.remove', { name: d.name })} disabled={draft.length <= 2} onClick={() => setDraft(draft.filter((_, j) => j !== i))} />
              </span>
            </li>
          ))}
        </ol>
        {draft.length < MAX && (
          <div>
            <Button size="sm" variant="ghost" icon={Plus} onClick={() => setDraft([...draft, { name: '', color: 'gray', category: 'active', count: 0 }])}>
              {t('workflow.add')}
            </Button>
          </div>
        )}
        <p className="muted small">{t('workflow.categoriesHint')}</p>
        {removed.map((s) => (
          <Field key={s.id} label={tn('workflow.reassign', s.count, { name: s.name })}>
            {(id) => (
              <select id={id} className="select" value={reassign[s.id] ?? ''} onChange={(e) => setReassign({ ...reassign, [s.id]: e.target.value })}>
                <option value="">{t('workflow.chooseStatus')}</option>
                {draft
                  .filter((d) => d.name.trim())
                  .map((d) => (
                    <option key={d.id ?? d.name} value={d.name.trim()}>
                      {d.name}
                    </option>
                  ))}
              </select>
            )}
          </Field>
        ))}
        {!valid && draft.length >= 2 && <Callout tone="warning">{removed.some((s) => !reassign[s.id]) ? t('workflow.needReassign') : t('workflow.invalid')}</Callout>}
      </div>
      {dirty && (
        <div className="card-footer">
          <span className="spacer" />
          <Button variant="ghost" onClick={() => (setDraft(workflow.statuses.map((s) => ({ ...s }))), setReassign({}))}>
            {t('workflow.discard')}
          </Button>
          <Button variant="primary" loading={busy} disabled={!valid} onClick={save}>
            {t('common.save')}
          </Button>
        </div>
      )}
    </section>
  );
}
