import { createContext, useContext } from 'react';
import type { Instance, Me, Project } from './types';

export interface AppState {
  me: Me;
  instance: Instance;
  projects: Project[] | null;
  reloadProjects: () => Promise<unknown>;
  reloadMe: () => Promise<unknown>;
  setInstance: (instance: Instance) => void;
  openPalette: () => void;
  openShortcuts: () => void;
  createProject: () => void;
  /** Leave the signed-in app (after sign-out or closing the account). */
  signOut: () => void;
}
export const AppContext = createContext<AppState | null>(null);
export function useApp(): AppState {
  const app = useContext(AppContext);
  if (!app) throw new Error('useApp outside the signed-in shell');
  return app;
}
export const canWrite = (p: Project) => p.role !== 'reader';
