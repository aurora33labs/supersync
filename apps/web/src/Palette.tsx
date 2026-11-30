import { Command } from 'cmdk';
import { Bot, FileText, FolderPlus, Keyboard, Moon, Plus, Search, Settings as SettingsIcon, Shield, Sun } from 'lucide-react';
import { useEffect, useState } from 'react';
import { api } from './api';
import { canWrite, useApp } from './context';
import { kindLabel } from './format';
import { t } from './i18n';
import { match, navigate, paths, useLocation } from './router';
import { isDark, setTheme } from './theme';
import type { SearchHit } from './types';
import { Avatar, Dialog, Marked } from './ui';


/** Ctrl/⌘+K: jump to projects and publications, or run common actions. */
export function CommandPalette({ onClose }: { onClose: () => void }) {
  const { projects, me, createProject, openShortcuts } = useApp();
  const { path } = useLocation();
  const route = match(path);
  const current = 'project' in route ? projects?.find((p) => p.id === route.project) : undefined;
  const [query, setQuery] = useState('');
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [searching, setSearching] = useState(false);

  // Search publications across projects (current project first) once the query is meaningful.
  useEffect(() => {
    const q = query.trim();
    if (q.length < 2 || !projects?.length) {
      setHits([]);
      setSearching(false);
      return;
    }
    const controller = new AbortController();
    // One full-text search across every project, best matches first.
    const timer = setTimeout(async () => {
      setSearching(true);
      const page = await api.search(q, { limit: 20 }).catch(() => null);
      if (!controller.signal.aborted) {
        setHits(page?.items ?? []);
        setSearching(false);
      }
    }, 150);
    return () => {
      controller.abort();
      clearTimeout(timer);
      setSearching(false);
    };
  }, [query, projects]);

  const go = (to: string) => {
    onClose();
    navigate(to);
  };
  const run = (action: () => void) => {
    onClose();
    action();
  };

  return (
    <Command.Dialog open onOpenChange={(o) => !o && onClose()} label={t('palette.open')} className="cmdk-dialog" overlayClassName="dialog-overlay" shouldFilter={true} loop>
      <div className="cmdk-input-row">
        <Search size={20} aria-hidden />
        <Command.Input value={query} onValueChange={setQuery} placeholder={t('palette.placeholder')} autoFocus />
        {searching && <span className="spinner" aria-hidden />}
      </div>
      <Command.List>
        <Command.Empty>{searching ? t('common.loading') : t('palette.empty')}</Command.Empty>
        {hits.length > 0 && (
          <Command.Group heading={t('palette.publications')}>
            {hits.map((hit) => (
              <Command.Item key={hit.id} value={`${query} ${hit.title} ${hit.project_name} ${hit.id}`} onSelect={() => go(paths.item(hit.project_id, hit.id))}>
                <FileText size={18} />
                <span className="hit-text">
                  <span className="truncate">
                    <Marked text={hit.title_marked} />
                  </span>
                  {hit.snippet.includes('\u0001') && (
                    <span className="hit-snippet truncate">
                      <Marked text={hit.snippet} />
                    </span>
                  )}
                </span>
                <span className="hint">
                  {kindLabel(hit.kind)} · {hit.project_name}
                </span>
              </Command.Item>
            ))}
          </Command.Group>
        )}
        <Command.Group heading={t('nav.projects')}>
          {projects?.map((p) => (
            <Command.Item key={p.id} value={`project ${p.name} ${p.id}`} onSelect={() => go(paths.catalog(p.id))}>
              <Avatar id={p.id} name={p.name} />
              <span className="truncate">{p.name}</span>
              <span className="hint">{t(`role.${p.role}`)}</span>
            </Command.Item>
          ))}
        </Command.Group>
        <Command.Group heading={t('palette.actions')}>
          {current && canWrite(current) && (
            <Command.Item value={`action ${t('composer.new')}`} onSelect={() => go(paths.create(current.id))}>
              <Plus size={18} />
              {t('composer.newIn', { project: current.name })}
            </Command.Item>
          )}
          {me.scope === 'session' && (
            <Command.Item value={`action ${t('project.new')}`} onSelect={() => run(createProject)}>
              <FolderPlus size={18} />
              {t('project.new')}
            </Command.Item>
          )}
          <Command.Item value={`action ${t('settings.agents')} claude mcp`} onSelect={() => go(`${paths.settings}?tab=agents`)}>
            <Bot size={18} />
            {t('settings.connectAgents')}
          </Command.Item>
          <Command.Item value={`action ${t('nav.settings')}`} onSelect={() => go(paths.settings)}>
            <SettingsIcon size={18} />
            {t('nav.settings')}
          </Command.Item>
          {me.admin && (
            <Command.Item value={`action ${t('nav.admin')}`} onSelect={() => go(paths.admin)}>
              <Shield size={18} />
              {t('nav.admin')}
            </Command.Item>
          )}
          <Command.Item value={`action ${t('palette.toggleTheme')}`} onSelect={() => run(() => setTheme(isDark() ? 'light' : 'dark'))}>
            {isDark() ? <Sun size={18} /> : <Moon size={18} />}
            {t('palette.toggleTheme')}
          </Command.Item>
          <Command.Item value={`action ${t('shortcuts.title')}`} onSelect={() => run(openShortcuts)}>
            <Keyboard size={18} />
            {t('shortcuts.title')}
            <span className="hint">?</span>
          </Command.Item>
        </Command.Group>
      </Command.List>
      <div className="cmdk-footer">
        <span>
          <kbd className="kbd">↑</kbd>
          <kbd className="kbd">↓</kbd> {t('palette.navigate')}
        </span>
        <span>
          <kbd className="kbd">↵</kbd> {t('palette.select')}
        </span>
        <span>
          <kbd className="kbd">Esc</kbd> {t('common.close')}
        </span>
      </div>
    </Command.Dialog>
  );
}

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl';
  const groups: [string, [string[], string][]][] = [
    [
      t('shortcuts.general'),
      [
        [[mod, 'K'], t('shortcuts.palette')],
        [['?'], t('shortcuts.help')],
        [['['], t('shortcuts.sidebar')],
      ],
    ],
    [
      t('shortcuts.catalog'),
      [
        [['/'], t('shortcuts.search')],
        [['n'], t('shortcuts.newPublication')],
        [['g'], t('shortcuts.grid')],
        [['l'], t('shortcuts.list')],
      ],
    ],
    [
      t('shortcuts.preview'),
      [
        [['←', '→'], t('shortcuts.previousNext')],
        [['Esc'], t('shortcuts.closePreview')],
      ],
    ],
    [
      t('shortcuts.publication'),
      [
        [['e'], t('shortcuts.edit')],
        [['j', 'k'], t('shortcuts.olderNewer')],
        [['c'], t('shortcuts.compare')],
        [['d'], t('shortcuts.downloadFile')],
      ],
    ],
    [t('shortcuts.composer'), [[[mod, '↵'], t('shortcuts.publish')]]],
  ];
  return (
    <Dialog title={t('shortcuts.title')} onClose={onClose}>
      <div className="stack">
        {groups.map(([title, rows]) => (
          <div key={title} className="stack-sm">
            <span className="section-title">{title}</span>
            {rows.map(([keys, label]) => (
              <div key={label} className="row-between small">
                <span>{label}</span>
                <span className="row" style={{ gap: 4 }}>
                  {keys.map((k) => (
                    <kbd key={k} className="kbd">
                      {k}
                    </kbd>
                  ))}
                </span>
              </div>
            ))}
          </div>
        ))}
      </div>
    </Dialog>
  );
}
