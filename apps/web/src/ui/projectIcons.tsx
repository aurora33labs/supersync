import { API } from '../api';
import type { Project } from '../types';
import { hue } from './index';

/* Built-in project icons: flat, abstract shapes on a 24px grid, drawn in the current colour with
   one translucent second tone. The ids match `PROJECT_ICONS` in the server; keep both in sync. */
const soft = { opacity: 0.55 };
const shapes: Record<string, React.ReactNode> = {
  orbit: (
    <>
      <circle cx="12" cy="12" r="8.5" fill="none" stroke="currentColor" strokeWidth="2" style={soft} />
      <circle cx="12" cy="12" r="4" />
      <circle cx="18" cy="6" r="2.25" />
    </>
  ),
  wave: (
    <>
      <path d="M2 10c3.3 0 3.3-4 6.7-4s3.3 4 6.6 4S18.7 6 22 6v5c-3.3 0-3.3 4-6.7 4s-3.3-4-6.6-4S5.3 15 2 15z" style={soft} />
      <path d="M2 15c3.3 0 3.3-4 6.7-4s3.3 4 6.6 4 3.4-4 6.7-4v9H2z" />
    </>
  ),
  prism: (
    <>
      <path d="M12 3l9.5 17h-19z" style={soft} />
      <path d="M12 3v17H2.5z" />
    </>
  ),
  blocks: (
    <>
      <rect x="3" y="13" width="8" height="8" rx="1" />
      <rect x="13" y="13" width="8" height="8" rx="1" style={soft} />
      <rect x="8" y="4" width="8" height="8" rx="1" />
    </>
  ),
  dawn: (
    <>
      <path d="M4 17a8 8 0 0 1 16 0z" />
      <rect x="2" y="18.5" width="20" height="2" rx="1" style={soft} />
      <rect x="11" y="2.5" width="2" height="4" rx="1" style={soft} />
    </>
  ),
  grid: (
    <>
      <rect x="3" y="3" width="8" height="8" rx="1.5" />
      <rect x="13" y="3" width="8" height="8" rx="4" style={soft} />
      <rect x="3" y="13" width="8" height="8" rx="4" style={soft} />
      <rect x="13" y="13" width="8" height="8" rx="1.5" />
    </>
  ),
  spark: (
    <>
      <path d="M12 2c.8 5.2 4.8 9.2 10 10-5.2.8-9.2 4.8-10 10-.8-5.2-4.8-9.2-10-10 5.2-.8 9.2-4.8 10-10z" />
      <circle cx="19.5" cy="4.5" r="2" style={soft} />
    </>
  ),
  ring: (
    <>
      <circle cx="12" cy="12" r="7.5" fill="none" stroke="currentColor" strokeWidth="4" />
      <path d="M12 2a10 10 0 0 1 10 10h-4.5A5.5 5.5 0 0 0 12 6.5z" style={soft} />
    </>
  ),
  peak: (
    <>
      <path d="M15 7l7.5 13h-11z" style={soft} />
      <path d="M9 4l9 16H0z" transform="translate(1.5 0)" />
    </>
  ),
  petal: (
    <>
      <ellipse cx="12" cy="7" rx="3.5" ry="5" />
      <ellipse cx="12" cy="17" rx="3.5" ry="5" />
      <ellipse cx="7" cy="12" rx="5" ry="3.5" style={soft} />
      <ellipse cx="17" cy="12" rx="5" ry="3.5" style={soft} />
    </>
  ),
  comet: (
    <>
      <path d="M2 4l12.5 7.5-3 3z" style={soft} />
      <circle cx="16" cy="16" r="5.5" />
    </>
  ),
  knot: (
    <>
      <circle cx="9" cy="12" r="6.5" style={soft} />
      <circle cx="15" cy="12" r="6.5" style={soft} />
      <path d="M12 6.2a6.5 6.5 0 0 1 0 11.6 6.5 6.5 0 0 1 0-11.6z" />
    </>
  ),
  drop: (
    <>
      <path d="M10 3c3 4 6 7.4 6 10.6a6 6 0 0 1-12 0C4 10.4 7 7 10 3z" />
      <path d="M18 11c1.6 2.1 3.2 3.9 3.2 5.6a3.2 3.2 0 0 1-6.4 0c0-1.7 1.6-3.5 3.2-5.6z" style={soft} />
    </>
  ),
  arch: (
    <>
      <path d="M3 21V12a9 9 0 0 1 18 0v9h-5v-9a4 4 0 0 0-8 0v9z" />
      <rect x="9.5" y="15" width="5" height="6" style={soft} />
    </>
  ),
  dots: (
    <>
      {[5, 12, 19].flatMap((y, row) =>
        [5, 12, 19].map((x, col) => <circle key={`${x}-${y}`} cx={x} cy={y} r="2.6" style={(row + col) % 2 ? soft : undefined} />),
      )}
    </>
  ),
  leaf: (
    <>
      <path d="M20.5 3.5C20.5 14 15 20.5 6 20.5c-1 0-2-.1-2.5-.3C3.3 10 9 3.5 20.5 3.5z" />
      <path d="M4 20L15 9" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" style={soft} />
    </>
  ),
};
export const PROJECT_ICONS = Object.keys(shapes);

/** Twelve accents that keep white icons readable. */
export const PROJECT_COLORS = ['#e0475b', '#e0663d', '#b47c0f', '#7c9a1e', '#2f9e5b', '#119a8f', '#1d8fbf', '#3d6be0', '#6553d6', '#9645c8', '#c0439b', '#5f6b7a'];

export function ProjectIcon({ icon, size = 20 }: { icon: string; size?: number }) {
  const shape = shapes[icon];
  if (!shape) return null;
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-hidden focusable="false">
      {shape}
    </svg>
  );
}

export const coverUrl = (project: Pick<Project, 'id' | 'cover'>) => `${API}/projects/${encodeURIComponent(project.id)}/cover?v=${project.cover}`;

type Look = Pick<Project, 'id' | 'name' | 'color' | 'icon' | 'cover'>;

/** The project's cover image, or its icon on its colour, or its initial on a colour from its id. */
export function ProjectAvatar({ project, size = 32 }: { project: Look; size?: number }) {
  const style = { width: size, height: size, fontSize: Math.round(size * 0.42), background: project.color || hue(project.id) };
  if (project.cover > 0)
    return (
      <span className="avatar project-avatar" style={style} aria-hidden>
        <img src={coverUrl(project)} alt="" loading="lazy" />
      </span>
    );
  return (
    <span className="avatar project-avatar" style={style} aria-hidden>
      {project.icon && shapes[project.icon] ? <ProjectIcon icon={project.icon} size={Math.round(size * 0.62)} /> : project.name.trim().slice(0, 1).toUpperCase() || '?'}
    </span>
  );
}

/** Wide banner for project cards: the cover image, or a large icon on the project's colour. */
export function ProjectBanner({ project }: { project: Look }) {
  const background = project.color || hue(project.id);
  return (
    <span className="project-banner" style={{ background }}>
      {project.cover > 0 ? (
        <img src={coverUrl(project)} alt="" loading="lazy" />
      ) : project.icon && shapes[project.icon] ? (
        <ProjectIcon icon={project.icon} size={56} />
      ) : (
        <span className="project-banner-initial">{project.name.trim().slice(0, 1).toUpperCase() || '?'}</span>
      )}
    </span>
  );
}
