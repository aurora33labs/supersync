import { ChevronDown, Workflow as WorkflowIcon } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { api } from './api';
import { errorText, t, tn, type MessageKey } from './i18n';
import { toast } from './store';
import type { ItemStatus, Project, StatusCategory, StatusColor, Workflow, WorkflowStatus } from './types';
import { paths } from './router';
import { Button, Callout, LinkButton, Menu } from './ui';

export const CATEGORIES: StatusCategory[] = ['todo', 'active', 'done', 'closed'];
export const COLORS: StatusColor[] = ['gray', 'blue', 'teal', 'green', 'amber', 'orange', 'red', 'pink', 'violet'];
export const MAX = 12;

export type Draft = { id?: string; name: string; color: StatusColor; category: StatusCategory; count: number };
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
