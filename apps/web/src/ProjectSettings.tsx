import { DoorOpen, FolderPen, FolderX, ImagePlus, Palette, Sparkles, Star, Trash2, UserCog, Users } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { api } from './api';
import { useApp } from './context';
import { fullDate } from './format';
import { errorText, t } from './i18n';
import { navigate, paths } from './router';
import { pinned, toast, togglePin } from './store';
import type { Member, Project } from './types';
import { Button, ConfirmDialog, Field, LinkButton, PageHeader } from './ui';
import { PROJECT_COLORS, PROJECT_ICONS, ProjectAvatar, ProjectBanner, ProjectIcon } from './ui/projectIcons';
import { Later, StorageCard, WebhooksCard, WorkflowCard } from './lazy';

export function ProjectSettings({ project }: { project: Project }) {
  const { reloadProjects, me } = useApp();
  const owner = project.role === 'owner' && me.scope === 'session';
  const [name, setName] = useState(project.name);
  const [busy, setBusy] = useState(false);
  const pins = pinned.use();
  const isPinned = pins.includes(project.id);
  useEffect(() => setName(project.name), [project.name]);

  const trimmed = name.trim();
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const renamed = await api.renameProject(project.id, trimmed);
      await reloadProjects();
      toast(t('projectSettings.renamed', { name: renamed.name }));
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="page narrow">
      <PageHeader
        back={{ to: paths.catalog(project.id), label: project.name }}
        leading={<ProjectAvatar project={project} size={40} />}
        title={t('nav.projectSettings')}
        description={t('projectSettings.description', { role: t(`role.${project.role}`).toLowerCase(), date: fullDate(project.created_at) })}
      />
      <form className="card" onSubmit={submit}>
        <div className="card-header">
          <div>
            <h2>
              <FolderPen size={18} /> {t('projectSettings.general')}
            </h2>
            <p className="muted small">{owner ? t('projectSettings.renameHint') : t('projectSettings.ownerOnly')}</p>
          </div>
        </div>
        <div className="card-body">
          <Field label={t('project.name')}>
            {(id) => <input id={id} className="input" value={name} maxLength={200} onChange={(e) => setName(e.target.value)} disabled={!owner} required />}
          </Field>
        </div>
        {owner && (
          <div className="card-footer">
            <Button type="submit" variant="primary" loading={busy} disabled={!trimmed || trimmed === project.name}>
              {t('projectSettings.saveName')}
            </Button>
          </div>
        )}
      </form>

      {owner && <AppearanceCard project={project} />}
      <Later>{owner && <WorkflowCard project={project} />}</Later>

      <section className="card">
        <div className="list">
          <div className="list-row">
            <Star size={20} className="muted" />
            <div className="list-row-main">
              <strong>{t('projectSettings.pinTitle')}</strong>
              <span>{t('projectSettings.pinHint')}</span>
            </div>
            <Button onClick={() => togglePin(project.id)}>{isPinned ? t('project.unpin') : t('project.pin')}</Button>
          </div>
          <div className="list-row">
            <Users size={20} className="muted" />
            <div className="list-row-main">
              <strong>{t('nav.members')}</strong>
              <span>{t('projectSettings.membersHint')}</span>
            </div>
            <LinkButton to={paths.members(project.id)}>{t('projectSettings.manageMembers')}</LinkButton>
          </div>
          <div className="list-row">
            <Trash2 size={20} className="muted" />
            <div className="list-row-main">
              <strong>{t('catalog.openTrash')}</strong>
              <span>{t('projectSettings.trashHint')}</span>
            </div>
            <LinkButton to={`${paths.catalog(project.id)}?trash=1`}>{t('projectSettings.openTrash')}</LinkButton>
          </div>
          {project.role !== 'reader' && (
            <div className="list-row">
              <Sparkles size={20} className="muted" />
              <div className="list-row-main">
                <strong>{t('cleanup.title')}</strong>
                <span>{t('cleanup.description')}</span>
              </div>
              <LinkButton to={paths.cleanup(project.id)}>{t('cleanup.open')}</LinkButton>
            </div>
          )}
        </div>
      </section>
      <Later>
        <StorageCard project={project} />
        {owner && <WebhooksCard project={project} />}
      </Later>
      {me.scope === 'session' && (owner ? <OwnerZone project={project} /> : <LeaveZone project={project} />)}
    </div>
  );
}

function AppearanceCard({ project }: { project: Project }) {
  const { reloadProjects } = useApp();
  const [busy, setBusy] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  async function save(change: () => Promise<unknown>) {
    setBusy(true);
    try {
      await change();
      await reloadProjects();
    } catch (err) {
      toast(errorText(err), 'error');
    } finally {
      setBusy(false);
    }
  }
  const color = project.color ?? '';
  return (
    <section className="card">
      <div className="card-header">
        <div>
          <h2>
            <Palette size={18} /> {t('appearance.title')}
          </h2>
          <p className="muted small">{t('appearance.hint')}</p>
        </div>
      </div>
      <div className="card-body appearance">
        <div className="appearance-preview">
          <ProjectBanner project={project} />
        </div>
        <fieldset className="appearance-group" disabled={busy}>
          <legend>{t('appearance.color')}</legend>
          <div className="swatches">
            {PROJECT_COLORS.map((c) => (
              <button key={c} type="button" className="swatch" style={{ background: c }} aria-label={c} aria-pressed={color === c} onClick={() => save(() => api.styleProject(project.id, { color: c }))} />
            ))}
            <label className="swatch swatch-custom" title={t('appearance.custom')}>
              <span className="sr-only">{t('appearance.custom')}</span>
              <input type="color" value={color || '#3d6be0'} onChange={(e) => save(() => api.styleProject(project.id, { color: e.target.value }))} />
            </label>
            {color && (
              <Button size="sm" variant="ghost" onClick={() => save(() => api.styleProject(project.id, { color: '' }))}>
                {t('appearance.reset')}
              </Button>
            )}
          </div>
        </fieldset>
        <fieldset className="appearance-group" disabled={busy}>
          <legend>{t('appearance.icon')}</legend>
          <div className="icon-picker">
            <button type="button" className="icon-choice" aria-pressed={!project.icon} onClick={() => save(() => api.styleProject(project.id, { icon: '' }))}>
              <span aria-hidden>{project.name.trim().slice(0, 1).toUpperCase() || '?'}</span>
              <span className="sr-only">{t('appearance.initial')}</span>
            </button>
            {PROJECT_ICONS.map((icon) => (
              <button key={icon} type="button" className="icon-choice" aria-pressed={project.icon === icon} title={icon} onClick={() => save(() => api.styleProject(project.id, { icon }))}>
                <ProjectIcon icon={icon} size={22} />
                <span className="sr-only">{icon}</span>
              </button>
            ))}
          </div>
        </fieldset>
        <fieldset className="appearance-group" disabled={busy}>
          <legend>{t('appearance.image')}</legend>
          <p className="muted small">{t('appearance.imageHint')}</p>
          <div className="row">
            <input
              ref={file}
              type="file"
              accept="image/png,image/jpeg,image/webp"
              hidden
              onChange={(e) => {
                const f = e.target.files?.[0];
                e.target.value = '';
                if (!f) return;
                if (f.size > 5 * 1024 * 1024) return toast(t('appearance.tooLarge'), 'error');
                save(() => api.setCover(project.id, f));
              }}
            />
            <Button icon={ImagePlus} loading={busy} onClick={() => file.current?.click()}>
              {project.cover > 0 ? t('appearance.replaceImage') : t('appearance.uploadImage')}
            </Button>
            {project.cover > 0 && (
              <Button variant="danger-ghost" onClick={() => save(() => api.removeCover(project.id))}>
                {t('appearance.removeImage')}
              </Button>
            )}
          </div>
        </fieldset>
      </div>
    </section>
  );
}

function LeaveZone({ project }: { project: Project }) {
  const { reloadProjects } = useApp();
  const [open, setOpen] = useState(false);
  return (
    <section className="card danger-zone">
      <div className="list">
        <div className="list-row">
          <DoorOpen size={20} className="muted" />
          <div className="list-row-main">
            <strong>{t('projectSettings.leave')}</strong>
            <span>{t('projectSettings.leaveHint')}</span>
          </div>
          <Button variant="danger-ghost" onClick={() => setOpen(true)}>
            {t('projectSettings.leave')}
          </Button>
        </div>
      </div>
      {open && (
        <ConfirmDialog
          title={t('projectSettings.leaveTitle', { name: project.name })}
          description={t('projectSettings.leaveConfirm')}
          confirmLabel={t('projectSettings.leave')}
          onConfirm={async () => {
            await api.leaveProject(project.id);
            await reloadProjects();
            toast(t('projectSettings.left', { name: project.name }));
            navigate('/');
          }}
          onClose={() => setOpen(false)}
        />
      )}
    </section>
  );
}

function OwnerZone({ project }: { project: Project }) {
  const { reloadProjects, me } = useApp();
  const [members, setMembers] = useState<Member[]>([]);
  const [heir, setHeir] = useState('');
  const [confirm, setConfirm] = useState<'transfer' | 'delete' | null>(null);
  useEffect(() => {
    api.members(project.id).then((list) => setMembers(list.filter((m) => m.id !== me.id)), () => setMembers([]));
  }, [project.id, me.id]);
  const chosen = members.find((m) => m.id === heir);
  return (
    <section className="card danger-zone">
      <div className="list">
        <div className="list-row wrap">
          <UserCog size={20} className="muted" />
          <div className="list-row-main">
            <strong>{t('projectSettings.transfer')}</strong>
            <span>{members.length ? t('projectSettings.transferHint') : t('projectSettings.transferNobody')}</span>
          </div>
          {members.length > 0 && (
            <div className="row">
              <select className="select" aria-label={t('projectSettings.newOwner')} value={heir} onChange={(e) => setHeir(e.target.value)}>
                <option value="">{t('projectSettings.chooseMember')}</option>
                {members.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.display_name} (@{m.username})
                  </option>
                ))}
              </select>
              <Button disabled={!chosen} onClick={() => setConfirm('transfer')}>
                {t('projectSettings.transferButton')}
              </Button>
            </div>
          )}
        </div>
        <div className="list-row">
          <FolderX size={20} className="muted" />
          <div className="list-row-main">
            <strong>{t('projectSettings.delete')}</strong>
            <span>{t('projectSettings.deleteHint')}</span>
          </div>
          <Button variant="danger" onClick={() => setConfirm('delete')}>
            {t('projectSettings.delete')}
          </Button>
        </div>
      </div>
      {confirm === 'transfer' && chosen && (
        <ConfirmDialog
          title={t('projectSettings.transferTitle', { name: chosen.display_name })}
          description={t('projectSettings.transferConfirm', { name: chosen.display_name, project: project.name })}
          confirmLabel={t('projectSettings.transferButton')}
          onConfirm={async () => {
            await api.transferProject(project.id, chosen.id);
            await reloadProjects();
            toast(t('projectSettings.transferred', { name: chosen.display_name }));
          }}
          onClose={() => setConfirm(null)}
        />
      )}
      {confirm === 'delete' && (
        <ConfirmDialog
          title={t('projectSettings.deleteTitle', { name: project.name })}
          description={t('projectSettings.deleteConfirm')}
          confirmLabel={t('projectSettings.delete')}
          confirmText={project.name}
          onConfirm={async () => {
            await api.deleteProject(project.id);
            await reloadProjects();
            toast(t('projectSettings.deleted', { name: project.name }));
            navigate('/');
          }}
          onClose={() => setConfirm(null)}
        />
      )}
    </section>
  );
}
