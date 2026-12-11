import type {
  Activity,
  AdminProject,
  CleanupProject,
  CleanupThresholds,
  CleanupSuggestions,
  AuditEntry,
  Comment,
  Delivery,
  Identity,
  Notification,
  SearchHit,
  Share,
  SharedItem,
  Webhook,
  Workflow,
  WorkflowStatus,
  StatusCategory,
  StatusColor,
  AdminUser,
  InviteInfo,
  Instance,
  Member,
  ServerStatus,
  TokenEvent,
  TokenInfo,
  TokenResult,
  HistoryEntry,
  ItemSummary,
  Me,
  Page,
  Project,
  Publication,
  Published,
  Revision,
  Session,
  UploadStatus,
  UserMatch,
} from './types';

export const API = '/api/v1';

export interface ItemFilters {
  q?: string;
  kind?: string;
  author?: string;
  tag?: string;
  from?: string;
  to?: string;
  /** Server-side order; without it, newest first by creation. */
  sort?: 'title' | 'updated' | 'size';
  dir?: 'asc' | 'desc';
  trash?: boolean;
  /** Workflow status ids or names, comma-separated. */
  status?: string;
  /** `open` (todo + active) or categories, comma-separated. */
  stage?: string;
  cursor?: number | null;
  limit?: number;
}

export class ApiError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

/** Called on any 401 so the app can drop back to the login screen. */
let onUnauthorized: () => void = () => {};
export function setUnauthorizedHandler(handler: () => void) {
  onUnauthorized = handler;
}

// The session lives in an HttpOnly cookie; this header marks requests as coming from the web UI
// (the server requires it for cookie-authenticated writes, which other sites cannot forge).
const WEB_HEADER = { 'X-SuperSync-Web': '1' };

export async function request<T>(
  method: string,
  path: string,
  options: { json?: unknown; body?: BodyInit; headers?: Record<string, string>; signal?: AbortSignal } = {},
): Promise<T> {
  const headers: Record<string, string> = { ...WEB_HEADER, ...options.headers };
  let body = options.body;
  if (options.json !== undefined) {
    headers['Content-Type'] = 'application/json';
    body = JSON.stringify(options.json);
  }
  const response = await fetch(API + path, {
    method,
    headers,
    body,
    credentials: 'same-origin',
    signal: options.signal,
  });
  if (!response.ok) {
    // A proxy refusing a large body answers 413 in HTML; translate it like the server's own error.
    let code = response.status === 413 ? 'file_too_large' : 'error';
    let message = `Error ${response.status}`;
    try {
      const error = await response.json();
      code = error.code ?? code;
      message = error.message ?? message;
    } catch {
      // Non-JSON error (proxy, network); keep the generic message.
    }
    if (response.status === 401 && !path.startsWith('/auth/')) onUnauthorized();
    throw new ApiError(response.status, code, message);
  }
  if (response.status === 204) return undefined as T;
  return response.json() as Promise<T>;
}

const enc = encodeURIComponent;

export const api = {
  /** A session, or a challenge when two-step sign-in is on. */
  login: (username: string, password: string) =>
    request<Session & { mfa_required?: boolean; challenge?: string }>('POST', '/auth/login', { json: { username, password } }),
  loginCode: (challenge: string, code: string) => request<Session>('POST', '/auth/mfa', { json: { challenge, code } }),
  forgot: (login: string) => request<void>('POST', '/auth/forgot', { json: { login } }),
  verifyEmail: (code: string) => request<void>('POST', '/auth/verify-email', { json: { code } }),
  /** Changing the address needs the password; resending the link to the same one doesn't. */
  setEmail: (email: string | null, current_password?: string) => request<void>('POST', '/me/email', { json: { email, current_password: current_password ?? null } }),
  cancelEmail: () => request<void>('DELETE', '/me/email'),
  searchUsers: (q: string, signal?: AbortSignal) => request<UserMatch[]>('GET', `/users?q=${enc(q)}`, { signal }),
  setNotifyEmail: (notify_email: boolean) => request<Me>('PATCH', '/me', { json: { notify_email } }),
  totpSetup: (password: string) => request<{ secret: string; uri: string; qr_svg: string }>('POST', '/me/totp/setup', { json: { password } }),
  totpEnable: (password: string, code: string) => request<{ recovery_codes: string[] }>('POST', '/me/totp/enable', { json: { password, code } }),
  totpDisable: (password: string, code: string) => request<void>('POST', '/me/totp/disable', { json: { password, code } }),
  totpRecovery: (password: string) => request<{ recovery_codes: string[] }>('POST', '/me/totp/recovery', { json: { password } }),
  identities: () => request<Identity[]>('GET', '/me/identities'),
  linkIdentity: () => request<{ url: string }>('POST', '/me/identities'),
  unlinkIdentity: (id: string) => request<void>('DELETE', `/me/identities/${enc(id)}`),
  myAudit: () => request<AuditEntry[]>('GET', '/me/audit'),
  search: (q: string, filters: { project?: string; limit?: number; cursor?: number | null } = {}) => {
    const params = new URLSearchParams({ q, limit: String(filters.limit ?? 20) });
    if (filters.project) params.set('project', filters.project);
    if (filters.cursor != null) params.set('cursor', String(filters.cursor));
    return request<Page<SearchHit>>('GET', `/search?${params}`);
  },
  shares: (item: string) => request<Share[]>('GET', `/items/${enc(item)}/shares`),
  createShare: (item: string, input: { version: number | null; days: number | null; password: string | null }) =>
    request<{ id: string; token: string; expires_at: number | null }>('POST', `/items/${enc(item)}/shares`, { json: input }),
  revokeShare: (id: string) => request<void>('DELETE', `/shares/${enc(id)}`),
  // The key goes in a header, not the address, so it stays out of logs and history.
  publicShare: (token: string, access?: string) =>
    request<SharedItem>('GET', `/public/shares/${enc(token)}`, { headers: access ? { 'X-Share-Access': access } : undefined }),
  unlockShare: (token: string, password: string) => request<{ access: string; expires_at: number }>('POST', `/public/shares/${enc(token)}/unlock`, { json: { password } }),
  comments: (item: string) => request<Comment[]>('GET', `/items/${enc(item)}/comments`),
  addComment: (item: string, body: string) => request<Comment>('POST', `/items/${enc(item)}/comments`, { json: { body } }),
  editComment: (id: string, body: string) => request<Comment>('PATCH', `/comments/${enc(id)}`, { json: { body } }),
  deleteComment: (id: string) => request<void>('DELETE', `/comments/${enc(id)}`),
  notifications: () => request<{ items: Notification[]; unread: number }>('GET', '/notifications'),
  readNotifications: (ids?: string[]) => request<void>('POST', '/notifications/read', { json: { ids: ids ?? null } }),
  moveItem: (item: string, project: string) => request<{ id: string; project_id: string }>('POST', `/items/${enc(item)}/move`, { json: { project } }),
  retag: (project: string, items: string[], add: string[], remove: string[]) =>
    request<{ changed: number }>('POST', `/projects/${enc(project)}/tags`, { json: { items, add, remove } }),
  workflow: (project: string) => request<Workflow>('GET', `/projects/${enc(project)}/workflow`),
  setWorkflow: (project: string, input: { statuses: { id?: string; name: string; color: StatusColor; category: StatusCategory }[]; reassign?: Record<string, string> }) =>
    request<Workflow>('PUT', `/projects/${enc(project)}/workflow`, { json: input }),
  ackWorkflow: (project: string) => request<void>('POST', `/projects/${enc(project)}/workflow/ack`),
  setStatus: (item: string, status: string) => request<{ changed: boolean; status: WorkflowStatus }>('PUT', `/items/${enc(item)}/status`, { json: { status } }),
  setStatusMany: (project: string, items: string[], status: string) => request<{ changed: number }>('POST', `/projects/${enc(project)}/status`, { json: { items, status } }),
  usage: (project: string) => request<{ used_bytes: number; quota_bytes: number | null; items: number }>('GET', `/projects/${enc(project)}/usage`),
  webhooks: (project: string) => request<Webhook[]>('GET', `/projects/${enc(project)}/webhooks`),
  createWebhook: (project: string, url: string, events: string[]) => request<{ id: string; secret: string }>('POST', `/projects/${enc(project)}/webhooks`, { json: { url, events } }),
  updateWebhook: (id: string, input: { active?: boolean; url?: string; events?: string[] }) => request<Webhook>('PATCH', `/webhooks/${enc(id)}`, { json: input }),
  deleteWebhook: (id: string) => request<void>('DELETE', `/webhooks/${enc(id)}`),
  testWebhook: (id: string) => request<{ ok: boolean; status?: number; error?: string; duration_ms: number }>('POST', `/webhooks/${enc(id)}/test`),
  webhookDeliveries: (id: string) => request<Delivery[]>('GET', `/webhooks/${enc(id)}/deliveries`),
  adminAudit: (filters: { cursor?: number | null; user?: string; action?: string } = {}) => {
    const params = new URLSearchParams();
    if (filters.cursor != null) params.set('cursor', String(filters.cursor));
    if (filters.user) params.set('user', filters.user);
    if (filters.action) params.set('action', filters.action);
    return request<Page<AuditEntry>>('GET', `/admin/audit?${params}`);
  },
  oauthClient: (client_id: string, redirect_uri: string) =>
    request<{ name: string; redirect_host: string | null }>('GET', `/oauth/client?client_id=${enc(client_id)}&redirect_uri=${enc(redirect_uri)}`),
  oauthApprove: (input: Record<string, unknown>) => request<{ redirect: string }>('POST', '/oauth/approve', { json: input }),
  oauthGrants: () => request<{ id: string; name: string; project_id: string | null; scope: 'read' | 'write'; can_share: boolean; created_at: string; last_used_at: number | null }[]>('GET', '/oauth/grants'),
  revokeGrant: (id: string) => request<void>('DELETE', `/oauth/grants/${enc(id)}`),
  adminProjects: () => request<AdminProject[]>('GET', '/admin/projects'),
  adminSetQuota: (project: string, quota_bytes: number | null) => request<void>('PATCH', `/admin/projects/${enc(project)}`, { json: { quota_bytes } }),
  adminTestEmail: (to?: string) => request<{ sent_to: string }>('POST', '/admin/email/test', { json: { to: to || null } }),
  logout: () => request<void>('POST', '/auth/logout'),
  me: () => request<Me>('GET', '/me'),
  updateMe: (profile: { display_name?: string; username?: string }) => request<Me>('PATCH', '/me', { json: profile }),
  zipUrl: (item: string, version: number) => `${API}/items/${enc(item)}/revisions/${version}/zip`,
  projectZipUrl: (project: string, items: string[]) => `${API}/projects/${enc(project)}/zip?items=${items.map(enc).join(',')}`,
  instance: () => request<Instance>('GET', '/instance'),
  updateInstance: (input: { name?: string; language?: string; show_support?: boolean; cleanup?: Partial<CleanupThresholds> }) => request<Instance>('PATCH', '/admin/instance', { json: input }),
  setup: (input: { code: string; username: string; password: string; display_name?: string; instance_name?: string; language?: string }) =>
    request<Session>('POST', '/setup', { json: input }),
  changePassword: (current: string, next: string, revoke_tokens: boolean) =>
    request<void>('POST', '/me/password', { json: { current, new: next, revoke_tokens } }),
  resetPassword: (code: string, password: string) => request<void>('POST', '/auth/reset', { json: { code, password } }),
  lookupInvite: (invite: string) => request<InviteInfo>('POST', '/invites/lookup', { json: { invite } }),
  acceptInvite: (invite: string, username: string, password: string, display_name: string) =>
    request<Session>('POST', '/auth/accept', { json: { invite, username, password, display_name } }),
  joinInvite: (invite: string) => request<Project>('POST', '/invites/join', { json: { invite } }),
  members: (project: string) => request<Member[]>('GET', `/projects/${enc(project)}/members`),
  setMember: (project: string, username: string, role: string) =>
    request<void>('PUT', `/projects/${enc(project)}/members`, { json: { username, role } }),
  removeMember: (project: string, user: string) =>
    request<void>('DELETE', `/projects/${enc(project)}/members/${enc(user)}`),
  invite: (project: string, role: string) => request<TokenResult>('POST', `/projects/${enc(project)}/invites`, { json: { role } }),
  tokens: () => request<TokenInfo[]>('GET', '/tokens'),
  createToken: (project_id: string | null, scope: string, label: string, days: number) =>
    request<TokenResult>('POST', '/tokens', { json: { project_id, scope, label, days } }),
  revokeToken: (id: string) => request<void>('DELETE', `/tokens/${enc(id)}`),
  renameToken: (id: string, label: string) => request<void>('PATCH', `/tokens/${enc(id)}`, { json: { label } }),
  tokenEvents: (id: string) => request<TokenEvent[]>('GET', `/tokens/${enc(id)}/events`),
  deleteMe: (password: string) => request<void>('DELETE', '/me', { json: { password } }),
  adminStatus: () => request<ServerStatus>('GET', '/admin/status'),
  adminUsers: () => request<AdminUser[]>('GET', '/admin/users'),
  adminInvite: () => request<TokenResult>('POST', '/admin/invites'),
  adminReset: (user: string) => request<TokenResult>('POST', `/admin/users/${enc(user)}/reset`),
  adminUpdateUser: (user: string, input: { disabled?: boolean; admin?: boolean; two_factor?: boolean; display_name?: string; username?: string; email?: string }) => request<void>('PATCH', `/admin/users/${enc(user)}`, { json: input }),
  adminDeleteUser: (user: string) => request<void>('DELETE', `/admin/users/${enc(user)}`),
  projects: () => request<Project[]>('GET', '/projects'),
  createProject: (name: string, workflow: { template: string; locale: string }) => request<Project>('POST', '/projects', { json: { name, workflow } }),
  renameProject: (project: string, name: string) => request<Project>('PATCH', `/projects/${enc(project)}`, { json: { name } }),
  /** Empty strings remove the colour or icon. */
  styleProject: (project: string, look: { color?: string; icon?: string }) => request<Project>('PATCH', `/projects/${enc(project)}`, { json: look }),
  setCover: (project: string, image: Blob) => request<Project>('PUT', `/projects/${enc(project)}/cover`, { body: image, headers: { 'Content-Type': image.type || 'application/octet-stream' } }),
  removeCover: (project: string) => request<Project>('DELETE', `/projects/${enc(project)}/cover`),
  deleteProject: (project: string) => request<void>('DELETE', `/projects/${enc(project)}`),
  leaveProject: (project: string) => request<void>('POST', `/projects/${enc(project)}/leave`),
  transferProject: (project: string, user_id: string) => request<void>('POST', `/projects/${enc(project)}/transfer`, { json: { user_id } }),
  items: (project: string, filters: ItemFilters) => {
    const params = new URLSearchParams({ order: 'desc' });
    if (filters.q) params.set('q', filters.q);
    if (filters.kind) params.set('kind', filters.kind);
    if (filters.author) params.set('author', filters.author);
    if (filters.tag) params.set('tag', filters.tag);
    if (filters.from) params.set('from', filters.from);
    if (filters.to) params.set('to', filters.to);
    if (filters.sort) params.set('sort', filters.sort);
    if (filters.dir) params.set('dir', filters.dir);
    if (filters.trash) params.set('trash', 'true');
    if (filters.status) params.set('status', filters.status);
    if (filters.stage) params.set('stage', filters.stage);
    if (filters.cursor != null) params.set('cursor', String(filters.cursor));
    params.set('limit', String(filters.limit ?? 50));
    return request<Page<ItemSummary>>('GET', `/projects/${enc(project)}/items?${params}`);
  },
  item: (item: string) => request<Revision>('GET', `/items/${enc(item)}`),
  trash: (item: string) => request<void>('DELETE', `/items/${enc(item)}`),
  untrash: (item: string) => request<void>('POST', `/items/${enc(item)}/untrash`),
  purge: (item: string) => request<void>('POST', `/items/${enc(item)}/purge`),
  cleanup: (project: string) => request<CleanupSuggestions>('GET', `/projects/${enc(project)}/cleanup`),
  dismissCleanup: (project: string, item_id: string, kind: 'trash' | 'purge') => request<void>('POST', `/projects/${enc(project)}/cleanup/dismiss`, { json: { item_id, kind } }),
  adminCleanup: () => request<CleanupProject[]>('GET', '/admin/cleanup'),
  restore: (item: string, version: number, base_version: number) =>
    request<Published>('POST', `/items/${enc(item)}/restore`, { json: { version, base_version } }),
  revision: (item: string, version: number) =>
    request<Revision>('GET', `/items/${enc(item)}/revisions/${version}`),
  history: async (item: string) => {
    const all: HistoryEntry[] = [];
    let cursor: number | null = 0;
    while (cursor !== null) {
      const page: Page<HistoryEntry> = await request('GET', `/items/${enc(item)}/revisions?cursor=${cursor}&limit=100`);
      all.push(...page.items);
      cursor = page.next_cursor;
    }
    return all;
  },
  /** The most recent activity, newest first, over a bounded number of pages. */
  events: async (project: string, maxPages = 10) => {
    const all: Activity[] = [];
    let cursor: number | null | undefined;
    for (let i = 0; i < maxPages && cursor !== null; i++) {
      const page: Page<Activity> = await request('GET', `/projects/${enc(project)}/events?order=desc&limit=100${cursor === undefined ? '' : `&cursor=${cursor}`}`);
      all.push(...page.items);
      cursor = page.next_cursor;
    }
    return all;
  },
  publish: (project: string, input: Publication, key: string) =>
    request<Published>('POST', `/projects/${enc(project)}/items`, {
      json: input,
      headers: { 'Idempotency-Key': key },
    }),
  revise: (item: string, input: Publication, key: string) =>
    request<Published>('POST', `/items/${enc(item)}/revisions`, {
      json: input,
      headers: { 'Idempotency-Key': key },
    }),
  createUpload: (project: string, file: { name: string; size: number; sha256: string; media_type: string }) =>
    request<UploadStatus>('POST', `/projects/${enc(project)}/uploads`, { json: file }),
  uploadStatus: (id: string) => request<UploadStatus>('GET', `/uploads/${enc(id)}`),
  uploadChunk: (id: string, offset: number, chunk: Blob, signal?: AbortSignal) =>
    request<UploadStatus>('PATCH', `/uploads/${enc(id)}`, {
      body: chunk,
      headers: { 'Upload-Offset': String(offset), 'Content-Type': 'application/octet-stream' },
      signal,
    }),
  finishUpload: (id: string, sha256: string) => request<UploadStatus>('POST', `/uploads/${enc(id)}/finish`, { json: { sha256 } }),
  cancelUpload: (id: string) => request<void>('DELETE', `/uploads/${enc(id)}`),
};

export const fileUrl = (item: string, version: number, file: string) =>
  `${API}/items/${enc(item)}/revisions/${version}/files/${enc(file)}`;
/** Same file served for in-page rendering (only images, audio, video and PDF; others stay downloads). */
export const inlineUrl = (item: string, version: number, file: string) => `${fileUrl(item, version, file)}?inline=1`;

/** Download a file into memory with progress, for viewers that parse it in the browser. */
export async function fetchFile(url: string, onProgress?: (done: number, total: number) => void, signal?: AbortSignal): Promise<ArrayBuffer> {
  const response = await fetch(url, { credentials: 'same-origin', signal });
  if (!response.ok) throw new ApiError(response.status, 'download_failed', `Download failed (${response.status})`);
  const total = Number(response.headers.get('Content-Length')) || 0;
  if (!response.body || !onProgress) return response.arrayBuffer();
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let done = 0;
  for (;;) {
    const { value, done: finished } = await reader.read();
    if (finished) break;
    chunks.push(value);
    done += value.length;
    onProgress(done, total);
  }
  const out = new Uint8Array(done);
  let offset = 0;
  for (const c of chunks) {
    out.set(c, offset);
    offset += c.length;
  }
  return out.buffer;
}
export const thumbnailUrl = (item: string, version: number, file: string) =>
  `${fileUrl(item, version, file)}/thumbnail`;

/** Public share URLs: the token is the credential; `access` unlocks password-protected links. */
export const shareFileUrl = (token: string, file: string, access?: string | null, inline = false) => {
  const params = new URLSearchParams();
  if (access) params.set('access', access);
  if (inline) params.set('inline', '1');
  return `${API}/public/shares/${enc(token)}/files/${enc(file)}${params.size ? `?${params}` : ''}`;
};
export const shareThumbnailUrl = (token: string, file: string, access?: string | null) =>
  `${API}/public/shares/${enc(token)}/files/${enc(file)}/thumbnail${access ? `?access=${enc(access)}` : ''}`;
