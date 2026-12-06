# Changelog

All notable changes are listed here. The project follows [semantic versioning](https://semver.org).

## [Unreleased]

### Security
- Dependency updates for published advisories: `lettre` 0.11.25 (SMTP command injection, STARTTLS
  reply injection and several crashes), `rustls-webpki`/`webpki-roots` (distrusted certificate
  authorities), `rmcp` 3.12 (unbounded buffering in the MCP transport), `tokio`, `url` and `cookie`.
  Test-only: `zip` 9 and `vitest` 5. Dependabot now groups minor and major updates per ecosystem.

### Added
- `GET /api/aurora/health` for external monitors in the Aurora Status format: overall `ok`,
  `degraded` or `down` for anyone, and with `AURORA_HEALTH_TOKEN` the checks behind it (database,
  disk, storage budget, hourly maintenance, last backup, SMTP, webhooks, uploads) and the deployed
  commit. `/ready` stays the platform health check.
- Projects get a look: a colour, one of 16 built-in abstract icons or a cover image (PNG, JPEG or
  WebP up to 5 MiB, stored resized and outside the project's storage). Owners set it under Project
  settings → Appearance; the home page is now a grid of project cards instead of jumping to the
  first project. API: `color` and `icon` on `PATCH /projects/{project}`, and
  `GET/PUT/DELETE /projects/{project}/cover`. Snapshots include the cover images.
- Adding members suggests people as you type part of their username or name (`GET /users?q=`,
  any signed-in person, never shows emails). Owners can add anyone on the server, not only people
  they already share a project with.
- People change their own username (Settings → Profile; `username` on `PATCH /me`), and
  administrators edit anyone's name, username and email (Administration → Users). Mentions written
  before keep the old name as text.
- Changing a verified email address now waits for the new one to be confirmed: the old address keeps
  working until the link is opened, then gets a notice (`pending_email` on `GET /me`,
  `DELETE /me/email` cancels).
- Administrators signed in on the web have full access to every project: the projects page lists the
  ones they are not a member of under "Other projects", and Administration → Projects can open or
  delete any project. Each change they make there is recorded as `admin_override` in the audit log.
  Their agent tokens keep only their own memberships.
- MCP `public_file_link` returns a preview the chat can show (a link block, Markdown with the
  images and a thumbnail of the first one), works for notes without files, and can follow the
  newest version (`latest`). Public link pages carry Open Graph tags (title, text, first image), so
  chat apps unfurl them; links with a password reveal nothing.
- Cleanup suggestions, never automatic: each project's **Cleanup** page lists publications that
  could go to the trash (in a discarded status for 30 days, exact copies of older ones, or 100 MiB
  and untouched for 180 days) and trashed ones that could be deleted for good (after 30 days). People
  pick what to act on, or hide a suggestion; deleting for good stays owner-only with a typed
  confirmation. Owners get a weekly notice when there is something to review, administrators see
  every project on the Overview, and the day counts are set in Administration → Instance. API:
  `GET /projects/{project}/cleanup`, `POST /projects/{project}/cleanup/dismiss`, `GET /admin/cleanup`;
  MCP: read-only `cleanup_suggestions`.
- Every project has a workflow. New projects choose a template (Basic: Draft, In review, Approved,
  Final, Discarded — or Social media) when they are created (`POST /projects` takes `workflow`);
  projects from before get Basic automatically on upgrade, with their publications in its first
  status and a note asking the owner to review it (`POST /projects/{project}/workflow/ack`). Moving
  a publication keeps a status with the same name in the target project. `GET /workflow/templates`
  lists the templates; `SUPERSYNC_DEFAULT_LOCALE` (`en`, `es`) names the statuses SuperSync picks.
- `supersync login --save` and `supersync save-token` keep the token in the user's settings; plain
  HTTP is accepted for Tailscale addresses as well as loopback.
- Workflows per project: owners pick a template and rename, recolor, reorder, add or remove statuses. Each status belongs to a fixed
  category (to do, in progress, done, discarded). A publication has one status, which changes
  without creating a version and shows in the catalog, the detail page and the activity
  (`status_changed`, also sent to webhooks). The catalog filters by status or "Pending" and moves
  a selection at once. API: `GET/PUT /projects/{project}/workflow`, `PUT /items/{item}/status`,
  `POST /projects/{project}/status`, and `status`/`stage` filters on the item list. MCP:
  `list_projects` shows each workflow, `search_items` filters by `status`/`stage`, and the new
  `set_status` tool moves publications and can leave a comment.
- Connect from the Claude desktop app and Cowork: `/mcp` now supports OAuth 2.1 (discovery,
  dynamic client registration, PKCE, refreshing tokens). Add a custom connector with the server's
  `/mcp` address, sign in, choose the project and permissions, and the app appears under Settings →
  AI agents → Connected apps, where it can be disconnected.
- MCP tools for clients without a terminal: `view_file` shows images and text to the model, and
  `public_file_link` returns public URLs of files for services that fetch media by URL (such as
  Buffer), when the person allowed public links.
- Full-text search (SQLite FTS5) of titles, text, tags and file names, across every project you
  can read (`GET /api/v1/search`), with highlighted matches; the command palette and the catalog
  use it. The catalog also filters by author and date.
- Public read-only links to a publication (always the latest or a fixed version), with optional
  expiry and password, view counts and revocation; visitors see it at `/s/{token}` without an
  account.
- Comments on publications with Markdown and @mentions, and notifications (a bell in the top bar)
  for comments, mentions, new versions of what you published and membership changes. Agents can
  comment through MCP (`add_comment`, `list_comments`).
- Download a version or a selection as one ZIP (streamed, nothing stored on the server); move a
  publication with its history to another project; add or remove tags on many at once.
- Two-step sign-in with an authenticator app and recovery codes; administrators can turn it off
  for someone locked out.
- Single sign-on with any OpenID Connect provider (PKCE), linked from Settings or creating
  accounts automatically for allowed email domains.
- Email over SMTP: confirmed addresses, "forgot password" links and notification digests.
- Signed webhooks per project with retries, a delivery log and test pings; private addresses are
  refused unless allowed.
- Storage limits per project, set by administrators and visible to members.
- An audit log of sign-ins, password, token, account and project changes for administrators, and a
  "Security activity" list for each person.
- The web app installs as a PWA and keeps opening without a connection, with an offline notice.
- Project lifecycle: members can leave a project, owners can hand it to another member (becoming
  editors) or delete it with everything in it after typing its name.
- Closing your own account from Settings → Security (password and username to confirm).
  Publications stay under "Deleted user"; projects only you belong to go with it; owners of shared
  projects hand them over first.
- Administrators can disable and re-enable accounts (signing them out everywhere), make or remove
  administrators and close accounts; the server always keeps one active administrator. The users
  list shows when each person was last active.
- Agent work is visible: activity says "via Claude Code" (the token's name) and each token has its
  own history in Settings → AI agents, where tokens can also be renamed and created for 7, 30, 90
  or 365 days.
- The catalog filters by tag (`?tag=`, also from a publication's tags), sorts by name, date or size
  on the server across every page, and lets you select cards in the grid view for bulk actions.
- Comparing versions marks the changed words, can show both versions side by side, collapses long
  unchanged stretches and lists added, removed and changed files with image thumbnails. Saving
  over a newer version first shows what the others changed.
- Keyboard shortcuts on a publication: `e` edit, `j`/`k` older/newer version, `c` compare, `d`
  download; a keyboard button in the top bar lists them all.
- First-run steps on the welcome screen (project, agents, team) and a "Connect an AI agent" action
  in empty projects.

### Changed
- Docs: a "Lost access" guide (every way to reset a password, including with no email and no other
  administrator) and a step-by-step email setup with Resend. `supersync-server reset` now says
  when no account has that name.
- SuperSync is now open source under the GNU Affero General Public License v3.0
  (AGPL-3.0-or-later), replacing the PolyForm Shield License.
- Night City look: red palette, square corners with chamfered HUD edges, corner brackets, `//`
  section labels and a brief glitch on hover (off with reduced motion). Chakra Petch for the UI,
  Inter for long documents and IBM Plex Mono for code, all self-hosted.
- Accessibility (WCAG 2.2 AA): 16px base text with every size in `rem`, so browser font settings
  and zoom scale the whole UI; larger controls and touch targets; text and control-border contrast
  checked by a unit test, and an axe audit of every screen (light, dark, mobile, 200% zoom) in the
  end-to-end tour.
- `GET /projects/{project}/events` accepts `order=desc` to page newest first.
- Agent uploads of any size: `prepare_upload` returns a command that sends the file in 8 MiB
  blocks (`PUT /api/v1/drop` with `Upload-Offset`/`Upload-Length`), so proxies that cap request
  bodies (16MB in the bundled Caddy, 100MB on Cloudflare) no longer get in the way. Running the
  command again after an interruption carries on from what the server has
  (`GET /api/v1/drop/status`).
- Uploads can send their SHA-256 with `finish` instead of up front, so clients hash while
  uploading.

- Web uploads start sending at once: the file is hashed while it uploads instead of before.
  Choosing the same file again after a reload or a dropped connection continues the earlier
  upload, and removing a file from the editor frees its space on the server
  (`DELETE /api/v1/uploads/{upload}`). The editor shows the server's size limit, refuses larger
  files before uploading, shows overall progress, and a file with the name of one already attached
  replaces it.
- When the session ends mid-use, a password prompt appears over the current screen; drafts and
  uploads in progress are kept. Changing the language no longer reloads the screen either.
- Leaving the editor with unsaved changes asks in the app's own dialog (tag and file changes now
  count too).
- Notifications stay while the pointer or focus is on them, so there is time to read or undo.
- Deleting from the trash forever asks you to type a word first, and changing a member's role asks
  for confirmation.
- File type icons use darker colours so their labels stay readable (WCAG AA).

### Fixed
- Video previews fit inside the preview panel whatever their shape (letterboxed), so tall or wide videos are no longer cut off and their controls stay visible.
- An unsaved draft restored in the editor no longer overwrites versions saved since it was
  written: it opens as a conflict, so the newer version can be reviewed first.
- "Save over latest" after a conflict keeps files added in the newer version (files the edit
  removed stay removed).
- Activity shows the most recent events; projects with more than 1,000 events showed only the
  oldest.
- The catalog's auto-refresh no longer trims a long list back to the first page, and a slow
  answer to an older search or version can no longer replace a newer one.
- Bulk restore, delete and undo report which items failed instead of a misleading success; a
  failed version comparison no longer blanks the whole page; restoring over a newer version
  explains the conflict and reloads the history.
- The command palette's spinner no longer spins forever, the pinned star in the breadcrumb follows
  pin changes, a proxy's "request too large" error is translated, and viewer errors appear in the
  chosen language.
- The hourly cleanup no longer stops at an interrupted agent upload, which also kept expired
  tokens, invites and download tickets around.
- Indexes for attachments, uploads, tokens and members, which item listings and cleanup scanned in
  full (migration `0004`).

- `GET /metrics` (Prometheus) behind `SUPERSYNC_METRICS_TOKEN`; `SUPERSYNC_LOG_FORMAT=json`; every
  request gets an `X-Request-Id` that appears in its log lines.
- `/ready` also checks that the data folder is writable and free space is above the reserve.
- Responses are compressed (gzip or Brotli) when no proxy does it; file downloads are sent as
  stored.
- Image thumbnails are made once, cached on disk and revalidated by ETag instead of being rebuilt
  on every view.
- Releases publish a GitHub Release with CLI builds for Linux (x86_64, ARM64), macOS and Windows
  plus checksums, and only after the full checks pass.

### Security
- Changing your password also revokes your agent tokens unless you untick the option, so a token
  made from a stolen session does not outlive the change.
- The per-account login limit counts only failed attempts and does not apply to addresses the
  account signed in from before, so guessing from many addresses can no longer lock the owner out.
- `SUPERSYNC_TRUSTED_PROXIES` limits forwarded headers to the listed proxy addresses; the public
  Compose file uses it and now runs as an unprivileged user with a read-only root filesystem, no
  capabilities and resource limits.
- Project owners can add existing accounts directly only if they already share a project with
  them (administrators can add anyone); otherwise they use an invitation link. Unknown and
  unrelated usernames get the same answer.
- Each person can hold at most four files' worth of unfinished uploads, and unfinished uploads
  expire after a day without progress, so nobody can reserve the whole storage budget.
- Invitation codes are checked before any password hashing, and agent uploads drop connections
  that stop sending data.
- Word documents preview inside a sandboxed frame that may not run scripts.
- Snapshots refuse to run on a database that fails SQLite's integrity check.
- Login rate limits can no longer be reset by flooding the limiter with made-up usernames: the
  per-address check runs first and counters over their limit are never evicted.
- IPv6 clients are rate-limited per /64 network instead of per address.

## [0.2.0]

A source-available release that anyone can deploy, with a redesigned interface.

### Added
- Source-available release under the PolyForm Shield License 1.0.0.
- One-click Railway deployment (`railway.json`), generic Docker Compose with optional Caddy HTTPS,
  and a multi-architecture image on GHCR.
- First-run setup: a single-use code in the logs and a `/setup` page, or
  `SUPERSYNC_ADMIN_USERNAME`/`SUPERSYNC_ADMIN_PASSWORD`.
- Configuration: `PORT`, `SUPERSYNC_PUBLIC_URL`, `SUPERSYNC_TRUST_PROXY`,
  `SUPERSYNC_CLIENT_IP_HEADER`, `SUPERSYNC_DISK_RESERVE`, `SUPERSYNC_STORAGE_BUDGET=auto`, sizes with
  units.
- Scheduled restic backups inside the server process.
- Instance settings (name, default language, support button) and `GET /api/v1/instance`.
- English and Spanish user interface (browser language, personal choice, or the instance default).
- Redesigned web app: new design system with light, dark and system themes, Inter typeface and
  Lucide icons; accessible menus, dialogs and tabs; visible keyboard focus everywhere.
- Command palette (Ctrl/⌘+K) to jump to projects and publications across projects, plus a
  keyboard shortcuts sheet (`?`).
- First-run `/setup` page, branded sign-in, and an admin console with overview, people and
  workspace settings (name, default language, support button).
- Catalog: search as you type, sortable table, multi-select with move to trash and undo, a trash
  view with restore and permanent delete, pinned projects.
- Publications: restore an old version, compare any two versions, copy link, download all files.
- Editor: tag chips, side-by-side Markdown preview, Ctrl+Enter to publish, local draft recovery,
  warning before leaving with unsaved changes.
- Settings: profile (display name), sessions with device, address and last use, agent tokens with
  last use, appearance.
- Activity grouped by day with filters.
- `PATCH /api/v1/me` to edit the display name; publications report whether they are in the trash.
- End-to-end browser test in CI.

### Security
- Rate limits per address and account (no global lockout), also on invitations, resets and setup.
- Security headers on every response, including HSTS for HTTPS deployments.
- Request timeout for non-streaming routes; graceful shutdown on SIGTERM.
- Token prefixes (`ss_pat_`, `ss_ses_`) for secret scanning.
- CI with `cargo deny`, `npm audit`, CodeQL and Dependabot; signed images with SBOM.

### Changed
- API error messages are in English with stable `code` values; the web app translates them.
- MCP tool descriptions and instructions are in English.

## 0.1.0

First private version: projects, members, versioned publications, previews, resumable uploads,
remote MCP and CLI.
