// Mirrors crates/core/src/lib.rs.
export interface Session {
  token: string;
  user_id: string;
  username: string;
}
export interface Me {
  id: string;
  username: string;
  display_name: string;
  admin: boolean;
  scope: string;
  email: string | null;
  email_verified: boolean;
  /** A new address waiting for its owner to open the link sent to it. */
  pending_email: string | null;
  notify_email: boolean;
  /** Two-step sign-in is on. */
  totp: boolean;
  /** Linked single sign-on accounts. */
  identities: number;
}
export interface Project {
  id: string;
  name: string;
  role: 'owner' | 'editor' | 'reader';
  created_at: string;
  /** Accent colour as `#rrggbb`. */
  color?: string;
  /** One of the built-in icons. */
  icon?: string;
  /** Version of the cover image; 0 when there is none. */
  cover: number;
  /** Listed only because you are an administrator, not a member. */
  admin_view?: boolean;
}
export interface Attachment {
  id: string;
  upload_id: string;
  name: string;
  size: number;
  sha256: string;
  media_type: string;
}
export interface ItemSummary {
  id: string;
  project_id: string;
  kind: Kind;
  title: string;
  tags: string[];
  version: number;
  author: string;
  updated_at: string;
  size: number;
  trashed: boolean;
  cover: Cover | null;
  files: number;
  excerpt: string;
  /** Place in the project's workflow. */
  status?: ItemStatus;
}
export type StatusCategory = 'todo' | 'active' | 'done' | 'closed';
export type StatusColor = 'gray' | 'blue' | 'teal' | 'green' | 'amber' | 'orange' | 'red' | 'pink' | 'violet';
export interface ItemStatus {
  id: string;
  name: string;
  color: StatusColor;
  category: StatusCategory;
  at?: string | null;
  by?: string | null;
}
/** One status of a project's workflow, with how many publications are in it. */
export interface WorkflowStatus {
  id: string;
  name: string;
  color: StatusColor;
  category: StatusCategory;
  count: number;
}
export interface Workflow {
  statuses: WorkflowStatus[];
  /** Set up by SuperSync for a project from before workflows were required; the owner hasn't reviewed it. */
  automatic: boolean;
}
export interface Cover {
  file_id: string;
  name: string;
  media_type: string;
}
export interface Revision {
  item_id: string;
  project_id: string;
  kind: Kind;
  version: number;
  title: string;
  body: string;
  tags: string[];
  author: string;
  created_at: string;
  attachments: Attachment[];
  origin: string | null;
  trashed: boolean;
  status?: ItemStatus;
}
export interface HistoryEntry {
  version: number;
  title: string;
  created_at: string;
  author: string;
}
export interface Page<T> {
  items: T[];
  next_cursor: number | null;
}
export interface Activity {
  seq: number;
  project_id: string;
  item_id: string | null;
  action: string;
  author: string;
  created_at: string;
  /** Name of the agent token that acted for the author. */
  via: string | null;
  /** E.g. `{from, to}` for `status_changed`. */
  detail?: { from?: string | null; to?: string; statuses?: string[] } | null;
}
export interface TokenEvent {
  seq: number;
  project_id: string;
  project_name: string;
  item_id: string | null;
  action: string;
  created_at: string;
}
export interface UploadStatus {
  id: string;
  offset: number;
  size: number;
  complete: boolean;
}
export interface Publication {
  kind: Kind;
  title: string;
  body: string;
  tags: string[];
  upload_ids: string[];
  base_version: number | null;
  origin: string | null;
}
export interface Published {
  id: string;
  version: number;
  uri: string;
}
export type Kind = 'file' | 'note' | 'paste' | 'artifact';

export interface TokenResult {
  token: string;
  expires_at: number;
}
export interface InviteInfo {
  project_name: string | null;
  role: 'editor' | 'reader';
  expires_at: number;
}
export interface UserMatch {
  id: string;
  username: string;
  display_name: string;
}
export interface Member {
  id: string;
  username: string;
  display_name: string;
  role: Project['role'];
}
export interface TokenInfo {
  id: string;
  label: string;
  scope: 'session' | 'read' | 'write';
  project_id: string | null;
  expires_at: number;
  created_at: string;
  current: boolean;
  last_used_at: number | null;
  last_ip: string | null;
  user_agent: string | null;
}
export interface AdminUser {
  id: string;
  username: string;
  display_name: string;
  admin: boolean;
  disabled: boolean;
  created_at: string;
  projects: number;
  last_seen: number | null;
  totp: boolean;
  email: string | null;
  email_verified: boolean;
}
export interface ServerStatus {
  reserved_bytes: number;
  budget_bytes: number;
  free_bytes: number;
  pending_uploads: number;
  users: number;
  last_backup: string | null;
  version: string;
}
export interface Instance {
  name: string;
  language: string;
  show_support: boolean;
  setup_required: boolean;
  version: string;
  max_file_size: number;
  /** The server can send email (verification, password recovery, digests). */
  email: boolean;
  /** Name of the single sign-on provider, when set up. */
  sso: string | null;
  /** Days behind cleanup suggestions. */
  cleanup: CleanupThresholds;
}
export interface CleanupThresholds {
  stale_days: number;
  idle_days: number;
  purge_days: number;
}

export interface SearchHit {
  id: string;
  project_id: string;
  project_name: string;
  kind: Kind;
  version: number;
  title: string;
  /** Title and text excerpt with matches between U+0001 and U+0002. */
  title_marked: string;
  snippet: string;
  tags: string[];
  author: string;
  updated_at: string;
}
export interface Share {
  id: string;
  version: number | null;
  created_by: string;
  created_at: string;
  expires_at: number | null;
  expired: boolean;
  has_password: boolean;
  views: number;
}
export interface SharedItem {
  title: string;
  body: string;
  tags: string[];
  kind: Kind;
  version: number;
  author: string;
  created_at: string;
  attachments: { id: string; name: string; size: number; media_type: string; sha256: string }[];
  expires_at: number | null;
  fixed_version: boolean;
  instance: string;
}
export interface Comment {
  id: string;
  item_id: string;
  version: number;
  author_id: string;
  author: string;
  username: string;
  body: string;
  created_at: string;
  edited_at: string | null;
  via: string | null;
}
export interface Notification {
  id: string;
  kind: string;
  project_id: string | null;
  project_name: string | null;
  item_id: string | null;
  item_title: string | null;
  actor: string | null;
  detail: string | null;
  created_at: string;
  read: boolean;
}
export interface AuditEntry {
  seq: number;
  created_at: string;
  action: string;
  actor: string | null;
  actor_id: string | null;
  target: string | null;
  target_name: string | null;
  ip: string | null;
  detail: string | null;
}
export interface Webhook {
  id: string;
  url: string;
  events: string[];
  active: boolean;
  failures: number;
  last_status: number | null;
  last_error: string | null;
  last_delivery_at: string | null;
  created_at: string;
}
export interface Delivery {
  event_seq: number;
  action: string;
  status: number | null;
  error: string | null;
  duration_ms: number;
  created_at: string;
}
export interface AdminProject {
  id: string;
  name: string;
  created_at: string;
  owner: string | null;
  members: number;
  items: number;
  used_bytes: number;
  quota_bytes: number | null;
}
export interface Identity {
  id: string;
  issuer: string;
  email: string | null;
  created_at: string;
}

export interface CleanupSuggestion {
  item_id: string;
  title: string;
  kind: string;
  reason: 'discarded' | 'duplicate' | 'idle' | 'trashed';
  /** The status name, or the title of the original for duplicates. */
  detail?: string;
  /** Unix seconds since the reason applies. */
  since: number;
  bytes: number;
}
export interface CleanupSuggestions {
  to_trash: CleanupSuggestion[];
  to_purge: CleanupSuggestion[];
  purge_bytes: number;
}
export interface CleanupProject {
  project_id: string;
  name: string;
  to_trash: number;
  to_purge: number;
  trash_bytes: number;
  purge_bytes: number;
}
