import { Suspense, lazy, type ReactNode } from 'react';

// Screens and tools most visits never open are their own chunks, fetched on first use.
export const Admin = lazy(() => import('./Admin').then((m) => ({ default: m.Admin })));
export const Settings = lazy(() => import('./Settings').then((m) => ({ default: m.Settings })));
export const OAuthConsent = lazy(() => import('./OAuth').then((m) => ({ default: m.OAuthConsent })));
export const CommandPalette = lazy(() => import('./Palette').then((m) => ({ default: m.CommandPalette })));
export const ShortcutsDialog = lazy(() => import('./Palette').then((m) => ({ default: m.ShortcutsDialog })));
export const Diff = lazy(() => import('./Diff').then((m) => ({ default: m.Diff })));
export const StorageCard = lazy(() => import('./Webhooks').then((m) => ({ default: m.StorageCard })));
export const WebhooksCard = lazy(() => import('./Webhooks').then((m) => ({ default: m.WebhooksCard })));
export const WorkflowCard = lazy(() => import('./WorkflowCard').then((m) => ({ default: m.WorkflowCard })));

/** Shows `fallback` (nothing by default) while a lazy piece below it loads. */
export function Later({ children, fallback = null }: { children: ReactNode; fallback?: ReactNode }) {
  return <Suspense fallback={fallback}>{children}</Suspense>;
}
