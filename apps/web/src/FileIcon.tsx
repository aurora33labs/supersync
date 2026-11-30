import { fileVisual } from './files';

export function FileIcon({ name, mediaType, size = 'md' }: { name: string; mediaType?: string; size?: 'sm' | 'md' | 'lg' }) {
  const { label, tone } = fileVisual(name, mediaType);
  return (
    <span className={`file-icon ${size} tone-${tone}`} aria-hidden>
      <span className="fold" />
      <span className="label">{label}</span>
    </span>
  );
}
