import { ArrowDown, ArrowUp, Plus, Trash2, Workflow as WorkflowIcon } from 'lucide-react';
import { useEffect, useState } from 'react';
import { api } from './api';
import { errorText, t, tn, type MessageKey } from './i18n';
import { toast } from './store';
import type { Project, StatusCategory, StatusColor } from './types';
import { Button, Callout, Field, IconButton, Menu } from './ui';
import { CATEGORIES, COLORS, MAX, TEMPLATES, useWorkflow, type Draft, type TemplateKey } from './Workflow';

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
