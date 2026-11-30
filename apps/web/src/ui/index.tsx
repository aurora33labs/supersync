/** Shared UI building blocks. Styles live in styles/components.css. */
import * as RDialog from '@radix-ui/react-dialog';
import * as RMenu from '@radix-ui/react-dropdown-menu';
import * as RTooltip from '@radix-ui/react-tooltip';
import { AlertTriangle, Check, CheckCircle2, Copy, Eye, EyeOff, Info, X, XCircle, type LucideIcon } from 'lucide-react';
import { forwardRef, useId, useState, type ButtonHTMLAttributes, type ReactNode } from 'react';
import { errorText, t } from '../i18n';
import { Link } from '../router';
import { dismissToast, holdToasts, toast, useToasts } from '../store';

/* ---------- Buttons ---------- */

type Variant = 'primary' | 'secondary' | 'ghost' | 'danger' | 'danger-ghost' | 'link';
interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: 'sm' | 'md' | 'lg';
  icon?: LucideIcon;
  loading?: boolean;
  block?: boolean;
}
const buttonClass = (variant: Variant = 'secondary', size: ButtonProps['size'] = 'md', extra = '') =>
  ['btn', variant !== 'secondary' && `btn-${variant}`, size !== 'md' && `btn-${size}`, extra].filter(Boolean).join(' ');

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant, size, icon: Icon, loading, block, className, children, type = 'button', disabled, ...rest },
  ref,
) {
  return (
    <button ref={ref} type={type} className={buttonClass(variant, size, `${block ? 'btn-block' : ''} ${className ?? ''}`)} disabled={disabled || loading} {...rest}>
      {loading ? <span className="spinner" aria-hidden /> : Icon && <Icon size={size === 'sm' ? 16 : 18} aria-hidden />}
      {children}
    </button>
  );
});

export function LinkButton({ to, variant, size, icon: Icon, children, className, replace }: { to: string; variant?: Variant; size?: ButtonProps['size']; icon?: LucideIcon; children?: ReactNode; className?: string; replace?: boolean }) {
  return (
    <Link to={to} replace={replace} className={buttonClass(variant, size, className)}>
      {Icon && <Icon size={size === 'sm' ? 16 : 18} aria-hidden />}
      {children}
    </Link>
  );
}

/** Icon-only button: the label is required and shown as a tooltip. */
export const IconButton = forwardRef<HTMLButtonElement, Omit<ButtonProps, 'children'> & { label: string; shortcut?: string }>(function IconButton(
  { label, shortcut, icon: Icon, variant = 'ghost', size, className, ...rest },
  ref,
) {
  return (
    <Tooltip label={label} shortcut={shortcut}>
      <button ref={ref} type="button" aria-label={label} className={buttonClass(variant, size, `btn-icon ${className ?? ''}`)} {...rest}>
        {Icon && <Icon size={size === 'sm' ? 17 : 19} aria-hidden />}
      </button>
    </Tooltip>
  );
});

/* ---------- Tooltip ---------- */

export function Tooltip({ label, shortcut, children, side = 'top' }: { label: ReactNode; shortcut?: string; children: ReactNode; side?: 'top' | 'bottom' | 'left' | 'right' }) {
  return (
    <RTooltip.Root>
      <RTooltip.Trigger asChild>{children}</RTooltip.Trigger>
      <RTooltip.Portal>
        <RTooltip.Content className="tooltip" side={side} sideOffset={6} collisionPadding={8}>
          {label}
          {shortcut && <kbd className="kbd">{shortcut}</kbd>}
        </RTooltip.Content>
      </RTooltip.Portal>
    </RTooltip.Root>
  );
}
export const TooltipProvider = ({ children }: { children: ReactNode }) => (
  <RTooltip.Provider delayDuration={400} skipDelayDuration={200}>
    {children}
  </RTooltip.Provider>
);

/* ---------- Form fields ---------- */

export function Field({ label, hint, error, optional, children, id }: { label: ReactNode; hint?: ReactNode; error?: string; optional?: boolean; children: (id: string) => ReactNode; id?: string }) {
  const auto = useId();
  const fieldId = id ?? auto;
  return (
    <div className="field">
      <label className="field-label" htmlFor={fieldId}>
        {label}
        {optional && <span className="optional">{t('common.optional')}</span>}
      </label>
      {children(fieldId)}
      {error ? <span className="field-error">{error}</span> : hint && <span className="field-hint">{hint}</span>}
    </div>
  );
}

export function PasswordInput(props: React.InputHTMLAttributes<HTMLInputElement>) {
  const [visible, setVisible] = useState(false);
  return (
    <div className="input-group">
      <input {...props} type={visible ? 'text' : 'password'} className={`input ${props.className ?? ''}`} style={{ paddingRight: 40 }} />
      <span className="input-suffix">
        <IconButton size="sm" icon={visible ? EyeOff : Eye} label={visible ? t('auth.hidePassword') : t('auth.showPassword')} onClick={() => setVisible(!visible)} />
      </span>
    </div>
  );
}

/** New password with confirmation and length checks. */
export function usePasswordPair() {
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const short = password.length > 0 && password.length < 12;
  const mismatch = confirm.length > 0 && confirm !== password;
  const ready = password.length >= 12 && password === confirm;
  const fields = (
    <>
      <Field label={t('auth.newPassword')} hint={t('auth.passwordHint')} error={short ? t('auth.passwordShort') : undefined}>
        {(id) => <PasswordInput id={id} autoComplete="new-password" minLength={12} value={password} onChange={(e) => setPassword(e.target.value)} required />}
      </Field>
      <Field label={t('auth.confirmPassword')} error={mismatch ? t('auth.passwordMismatch') : undefined}>
        {(id) => <PasswordInput id={id} autoComplete="new-password" value={confirm} onChange={(e) => setConfirm(e.target.value)} required />}
      </Field>
    </>
  );
  return { password, ready, fields, clear: () => (setPassword(''), setConfirm('')) };
}

/* ---------- Segmented control (radio group with arrow keys) ---------- */

export function Segmented<T extends string>({ value, options, onChange, label, block }: { value: T; options: { value: T; label: ReactNode; icon?: LucideIcon; title?: string }[]; onChange: (v: T) => void; label: string; block?: boolean }) {
  const move = (e: React.KeyboardEvent, i: number) => {
    const d = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
    if (!d) return;
    e.preventDefault();
    const next = options[(i + d + options.length) % options.length];
    onChange(next.value);
    (e.currentTarget.parentElement?.children[(i + d + options.length) % options.length] as HTMLElement)?.focus();
  };
  return (
    <div className={`segmented ${block ? 'block' : ''}`} role="radiogroup" aria-label={label}>
      {options.map((o, i) => (
        <button key={o.value} type="button" role="radio" aria-checked={o.value === value} tabIndex={o.value === value ? 0 : -1} title={o.title} onClick={() => onChange(o.value)} onKeyDown={(e) => move(e, i)}>
          {o.icon && <o.icon size={17} aria-hidden />}
          {o.label}
        </button>
      ))}
    </div>
  );
}

/* ---------- Dialogs ---------- */

export function Dialog({ open = true, onClose, title, description, children, footer, wide, icon }: { open?: boolean; onClose: () => void; title: ReactNode; description?: ReactNode; children?: ReactNode; footer?: ReactNode; wide?: boolean; icon?: ReactNode }) {
  return (
    <RDialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <RDialog.Portal>
        <RDialog.Overlay className="dialog-overlay" />
        <RDialog.Content className={`dialog ${wide ? 'wide' : ''}`} aria-describedby={description ? undefined : undefined}>
          <div className="dialog-header">
            {icon}
            <div style={{ minWidth: 0 }}>
              <RDialog.Title asChild>
                <h2>{title}</h2>
              </RDialog.Title>
              {description ? (
                <RDialog.Description asChild>
                  <p>{description}</p>
                </RDialog.Description>
              ) : (
                <RDialog.Description className="sr-only">{typeof title === 'string' ? title : ''}</RDialog.Description>
              )}
            </div>
            <RDialog.Close asChild>
              <Button variant="ghost" size="sm" className="btn-icon" aria-label={t('common.close')}>
                <X size={18} />
              </Button>
            </RDialog.Close>
          </div>
          {children && <div className="dialog-body">{children}</div>}
          {footer && <div className="dialog-footer">{footer}</div>}
        </RDialog.Content>
      </RDialog.Portal>
    </RDialog.Root>
  );
}

/** Confirmation for consequential actions; `confirmText` asks the person to type it first. */
export function ConfirmDialog({ title, description, confirmLabel, onConfirm, onClose, danger = true, confirmText, children }: { title: string; description?: ReactNode; confirmLabel: string; onConfirm: () => Promise<unknown> | void; onClose: () => void; danger?: boolean; confirmText?: string; children?: ReactNode }) {
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const ok = !confirmText || typed.trim() === confirmText;
  async function confirm() {
    setBusy(true);
    try {
      await onConfirm();
      onClose();
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      title={title}
      description={description}
      onClose={onClose}
      icon={
        danger ? (
          <span className="dialog-icon danger">
            <AlertTriangle size={20} />
          </span>
        ) : undefined
      }
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant={danger ? 'danger' : 'primary'} onClick={confirm} loading={busy} disabled={!ok}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      {children}
      {confirmText && (
        <Field label={t('common.typeToConfirm', { text: confirmText })}>
          {(id) => <input id={id} className="input" value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" />}
        </Field>
      )}
    </Dialog>
  );
}

/* ---------- Menus ---------- */

export interface MenuEntry {
  label: string;
  icon?: LucideIcon;
  onSelect?: () => void;
  href?: string;
  to?: string;
  danger?: boolean;
  disabled?: boolean;
  checked?: boolean;
  shortcut?: string;
}
export type MenuItem = MenuEntry | 'separator' | { heading: string };

export function Menu({ trigger, items, align = 'end', side = 'bottom' }: { trigger: ReactNode; items: MenuItem[]; align?: 'start' | 'end' | 'center'; side?: 'top' | 'bottom' | 'right' }) {
  return (
    <RMenu.Root modal={false}>
      <RMenu.Trigger asChild>{trigger}</RMenu.Trigger>
      <RMenu.Portal>
        <RMenu.Content className="menu" align={align} side={side} sideOffset={6} collisionPadding={8}>
          {items.map((item, i) => {
            if (item === 'separator') return <RMenu.Separator key={i} className="menu-separator" />;
            if ('heading' in item)
              return (
                <RMenu.Label key={i} className="menu-label">
                  {item.heading}
                </RMenu.Label>
              );
            const content = (
              <>
                {item.icon && <item.icon size={17} aria-hidden />}
                <span className="truncate">{item.label}</span>
                {item.shortcut && <span className="shortcut">{item.shortcut}</span>}
                {item.checked && <Check size={17} className="check" aria-hidden />}
              </>
            );
            const className = `menu-item ${item.danger ? 'danger' : ''}`;
            if (item.href)
              return (
                <RMenu.Item key={i} asChild disabled={item.disabled}>
                  <a className={className} href={item.href} target="_blank" rel="noopener noreferrer">
                    {content}
                  </a>
                </RMenu.Item>
              );
            if (item.to)
              return (
                <RMenu.Item key={i} asChild disabled={item.disabled}>
                  <Link className={className} to={item.to}>
                    {content}
                  </Link>
                </RMenu.Item>
              );
            return (
              <RMenu.Item key={i} className={className} disabled={item.disabled} onSelect={item.onSelect}>
                {content}
              </RMenu.Item>
            );
          })}
        </RMenu.Content>
      </RMenu.Portal>
    </RMenu.Root>
  );
}

/* ---------- Page structure and states ---------- */

export function PageHeader({ title, description, actions, back, leading }: { title: ReactNode; description?: ReactNode; actions?: ReactNode; back?: { to: string; label: string }; leading?: ReactNode }) {
  return (
    <header className="page-header">
      <div style={{ minWidth: 0 }}>
        {back && (
          <Link to={back.to} className="back-link">
            ← {back.label}
          </Link>
        )}
        <div className="page-header-main">
          {leading}
          <div style={{ minWidth: 0 }}>
            <h1 className="truncate">{title}</h1>
            {description && <p className="description">{description}</p>}
          </div>
        </div>
      </div>
      {actions && <div className="page-actions">{actions}</div>}
    </header>
  );
}

export function EmptyState({ icon: Icon, title, children, actions, plain }: { icon: LucideIcon; title: string; children?: ReactNode; actions?: ReactNode; plain?: boolean }) {
  return (
    <div className={`empty ${plain ? 'plain' : ''}`}>
      <span className="empty-icon">
        <Icon size={22} aria-hidden />
      </span>
      <h3>{title}</h3>
      {children && <p>{children}</p>}
      {actions && <div className="row">{actions}</div>}
    </div>
  );
}

export function ErrorState({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  return (
    <EmptyState icon={XCircle} title={t('common.errorTitle')} actions={onRetry && <Button onClick={onRetry}>{t('common.retry')}</Button>}>
      {errorText(error)}
    </EmptyState>
  );
}

export function Callout({ tone = 'info', children }: { tone?: 'info' | 'warning' | 'danger'; children: ReactNode }) {
  const Icon = tone === 'info' ? Info : AlertTriangle;
  return (
    <div className={`callout callout-${tone}`} role={tone === 'danger' ? 'alert' : undefined}>
      <Icon size={18} aria-hidden />
      <div>{children}</div>
    </div>
  );
}

export const Spinner = ({ large }: { large?: boolean }) => <span className={`spinner ${large ? 'lg' : ''}`} role="status" aria-label={t('common.loading')} />;
export const CenterSpinner = () => (
  <div className="center-state">
    <Spinner large />
  </div>
);
export const Skeleton = ({ width, height = 12, style }: { width?: number | string; height?: number | string; style?: React.CSSProperties }) => <span className="skeleton" style={{ display: 'block', width, height, ...style }} aria-hidden />;

/* ---------- Identity ---------- */

/** Stable colour per id, for project and user avatars. */
export function hue(id: string) {
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) % 360;
  // Fixed perceptual lightness keeps white initials above 4.5:1 for every hue.
  return `oklch(50% 0.14 ${h})`;
}
export function Avatar({ id, name, size = 32, round }: { id: string; name: string; size?: number; round?: boolean }) {
  return (
    <span className={`avatar ${round ? 'round' : ''}`} style={{ background: hue(id), width: size, height: size, fontSize: Math.round(size * 0.42) }} aria-hidden>
      {name.trim().slice(0, 1).toUpperCase() || '?'}
    </span>
  );
}

/* ---------- Copy ---------- */

export function CopyField({ value, label, multiline }: { value: string; label?: string; multiline?: boolean }) {
  const [copied, setCopied] = useState(false);
  const id = useId();
  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      toast(t('common.copyFailed'), 'error');
    }
  }
  return (
    <div className="copy-field">
      {label && (
        <label className="field-label" htmlFor={id}>
          {label}
        </label>
      )}
      <div className={`copy-box ${multiline ? 'multiline' : ''}`}>
        {multiline ? <textarea id={id} readOnly value={value} rows={Math.min(12, value.split('\n').length + 1)} onFocus={(e) => e.currentTarget.select()} /> : <input id={id} readOnly value={value} onFocus={(e) => e.currentTarget.select()} />}
        <Button size="sm" onClick={copy} icon={copied ? Check : Copy}>
          {copied ? t('common.copied') : t('common.copy')}
        </Button>
      </div>
    </div>
  );
}

/* ---------- Toasts ---------- */

export function Toaster() {
  const toasts = useToasts();
  return (
    <div className="toaster" role="status" aria-live="polite" onMouseEnter={() => holdToasts(true)} onMouseLeave={() => holdToasts(false)} onFocus={() => holdToasts(true)} onBlur={() => holdToasts(false)}>
      {toasts.map((item) => (
        <div key={item.id} className={`toast ${item.tone}`}>
          {item.tone === 'ok' ? <CheckCircle2 size={20} className="toast-icon" /> : <XCircle size={20} className="toast-icon" />}
          <span className="toast-text">{item.text}</span>
          {item.action && (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                item.action!.run();
                dismissToast(item.id);
              }}
            >
              {item.action.label}
            </Button>
          )}
          <IconButton size="sm" icon={X} label={t('common.dismiss')} onClick={() => dismissToast(item.id)} />
        </div>
      ))}
    </div>
  );
}

/* ---------- Ko-fi ---------- */

export const KOFI_URL = 'https://ko-fi.com/S6S41L37D7';
/** The Ko-fi button, drawn locally: no third-party script on private instances. */
export function KofiButton({ compact }: { compact?: boolean }) {
  return (
    <a className="kofi" href={KOFI_URL} target="_blank" rel="noopener noreferrer" title={t('support.title')}>
      <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden>
        <path fill="#fff" d="M4 6h12.5a4 4 0 0 1 0 8H16v1a4 4 0 0 1-4 4H8a4 4 0 0 1-4-4Zm12 2v4h.5a2 2 0 0 0 0-4Z" />
        <path fill="#ff5e5b" d="M10 9.2c.7-.9 2.4-.7 2.4.8 0 1.3-1.6 2.4-2.4 3-.8-.6-2.4-1.7-2.4-3 0-1.5 1.7-1.7 2.4-.8Z" />
      </svg>
      {!compact && t('support.button')}
    </a>
  );
}

/* ---------- Tag input ---------- */

/** Tags as removable chips: Enter, Tab or comma adds; Backspace on an empty field removes the last. */
export function TagInput({ value, onChange, id, placeholder, max = 20 }: { value: string[]; onChange: (tags: string[]) => void; id?: string; placeholder?: string; max?: number }) {
  const [draft, setDraft] = useState('');
  const add = (raw: string) => {
    const parts = raw
      .split(',')
      .map((p) => p.trim().slice(0, 64))
      .filter(Boolean);
    const next = [...value];
    for (const p of parts) if (!next.some((v) => v.toLowerCase() === p.toLowerCase()) && next.length < max) next.push(p);
    onChange(next);
    setDraft('');
  };
  return (
    <div className="tag-input" onClick={(e) => (e.currentTarget.querySelector('input') as HTMLInputElement)?.focus()}>
      {value.map((tag) => (
        <span key={tag} className="tag">
          {tag}
          <button type="button" aria-label={t('composer.removeTag', { tag })} onClick={() => onChange(value.filter((v) => v !== tag))}>
            <X size={14} />
          </button>
        </span>
      ))}
      <input
        id={id}
        value={draft}
        placeholder={value.length ? '' : placeholder}
        onChange={(e) => (e.target.value.includes(',') ? add(e.target.value) : setDraft(e.target.value))}
        onKeyDown={(e) => {
          if ((e.key === 'Enter' || e.key === 'Tab') && draft.trim()) {
            e.preventDefault();
            add(draft);
          } else if (e.key === 'Backspace' && !draft && value.length) onChange(value.slice(0, -1));
        }}
        onBlur={() => draft.trim() && add(draft)}
      />
    </div>
  );
}

/* ---------- Search highlights ---------- */

/** Text from the search API, with matches (between U+0001 and U+0002) as <mark>. */
export function Marked({ text }: { text: string }) {
  const parts = text.split(/(\u0001[^\u0002]*\u0002)/);
  return (
    <>
      {parts.map((p, i) => (p.startsWith('\u0001') ? <mark key={i}>{p.slice(1, -1)}</mark> : p))}
    </>
  );
}
