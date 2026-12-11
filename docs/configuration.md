# Configuration

SuperSync is configured with environment variables (or the matching `supersync-server` flags; run
`supersync-server --help`). Sizes accept units: `512MiB`, `10GiB`, `1.5GB` or plain bytes.

| Variable | Default | Purpose |
|---|---|---|
| `SUPERSYNC_PUBLIC_URL` | — | Public address, e.g. `https://files.example.com`. Used in links for agents and emails, and to enable HSTS. **Set it in production.** |
| `SUPERSYNC_DATA_DIR` | `/data` in the image, `data` otherwise | Database, files and temporary uploads. Mount a persistent volume here. |
| `PORT` | `8787` in the image | Port to listen on (all interfaces). Injected by Railway, Render, Fly… |
| `SUPERSYNC_BIND` | — | Exact listen address (`0.0.0.0:8787`); overrides `PORT`. Without either, `127.0.0.1:8787`. |
| `SUPERSYNC_TRUST_PROXY` | `false` | Trust `X-Forwarded-For/Host/Proto` from the reverse proxy in front. Enable **only** behind a proxy (Railway, Caddy, nginx, Cloudflare Tunnel). |
| `SUPERSYNC_TRUSTED_PROXIES` | — | Comma-separated addresses or ranges (`10.0.0.0/8,fd00::/8`) of the proxies allowed to set forwarded headers; requests from anywhere else are taken at face value. Setting it also turns on `SUPERSYNC_TRUST_PROXY`. Recommended whenever the server port can be reached without the proxy. |
| `SUPERSYNC_CLIENT_IP_HEADER` | — | Header with the real client address behind the proxy, e.g. `CF-Connecting-IP`. By default the last `X-Forwarded-For` hop is used. |
| `SUPERSYNC_STORAGE_BUDGET` | `10GiB` | Total size all uploads may use. `auto` = size of the data volume minus the reserve. |
| `SUPERSYNC_MAX_FILE_SIZE` | `1GiB` | Largest single file. |
| `SUPERSYNC_DEFAULT_LOCALE` | `en` | Language of names the server picks itself, such as the default workflow given to projects from before workflows were required (`en` or `es`). |
| `SUPERSYNC_DISK_RESERVE` | `256MiB` | Free space uploads must never consume, so the database can always write. |
| `SUPERSYNC_WEB_DIR` | bundled in the image | Built web app to serve at `/`. Without it only the API runs. |
| `SUPERSYNC_ADMIN_USERNAME` / `SUPERSYNC_ADMIN_PASSWORD` | — | Create the first administrator at startup when there are no accounts yet (instead of the setup code). Remove them afterwards. |
| `RUST_LOG` | `supersync_server=info,tower_http=info` | Log filter. |
| `SUPERSYNC_LOG_FORMAT` | text | `json` writes one JSON object per line, for log collectors. Every request carries an `X-Request-Id` (kept from the proxy when present) that appears in its log lines. |
| `AURORA_HEALTH_TOKEN` | — | Adds the individual checks to `GET /api/aurora/health` for requests with `Authorization: Bearer <token>`. Without it the endpoint only ever says `ok`, `degraded` or `down`. |
| `SUPERSYNC_METRICS_TOKEN` | — | Turns on `GET /metrics` (Prometheus format: accounts, projects, publications, storage, free disk, unfinished uploads, responses by status) for requests with `Authorization: Bearer <token>`. Use at least 16 characters. |

## First administrator

On the first start without accounts, the server logs a line like:

```
No accounts yet. Open https://files.example.com/setup and enter the setup code K7QD-M2XP-9RTA to create the administrator.
```

Open `/setup`, type the code, and choose the administrator's username and password, the instance
name and the default language. The code works once; a new one is printed on every restart until
setup is done. To skip this step (for scripted installs) set `SUPERSYNC_ADMIN_USERNAME` and
`SUPERSYNC_ADMIN_PASSWORD`.

From a shell inside the container you can also run `supersync-server create-admin NAME` (password on
stdin), `supersync-server invite` (new-account link code) and `supersync-server reset NAME`
(password reset code).

## Backups

The image includes [restic](https://restic.net). When these variables are set, the server makes a
consistent snapshot (database plus referenced files) and backs it up every day:

| Variable | Purpose |
|---|---|
| `RESTIC_REPOSITORY` | Where backups go: `s3:https://s3.amazonaws.com/bucket/supersync`, `b2:bucket:path`, a local path… |
| `RESTIC_PASSWORD` (or `RESTIC_PASSWORD_FILE`) | Encryption password. **Keep a copy elsewhere**: without it backups cannot be restored. |
| `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY` | Credentials for S3-compatible storage (AWS, Cloudflare R2, Backblaze, MinIO…). |
| `SUPERSYNC_BACKUP_INIT` | `true` creates the repository on first use. |
| `SUPERSYNC_BACKUP_INTERVAL_HOURS` | Default `24`. |
| `SUPERSYNC_BACKUP_SCHEDULE` | `off` disables the in-process schedule (for example when a sidecar runs `supersync-backup`). |

Retention keeps 7 daily, 4 weekly and 6 monthly snapshots. Once a week the backup also reads back
5% of the stored data (`restic check --read-data-subset=5%`); a problem there is logged without
failing the backup. The admin console shows the time of the last successful backup. Restoring is described in [operations.md](operations.md).

## Email (optional)

With SMTP set, people can confirm an email address, reset a forgotten password from the sign-in
page and get notification digests. Links in emails use `SUPERSYNC_PUBLIC_URL`.

| Variable | Purpose |
|---|---|
| `SUPERSYNC_SMTP_URL` | `smtps://user:password@smtp.example.com:465` (TLS) or `smtp://user:password@smtp.example.com:587?tls=required` (STARTTLS). |
| `SUPERSYNC_SMTP_FROM` | Sender, e.g. `SuperSync <files@example.com>`. |

Administration → Instance has a "Send test email" button.

Without SMTP the "Forgot password?" link is hidden and only an administrator (or a shell on the
server) can reset passwords; see [Lost access](operations.md#lost-access). Setting up email early is
the easiest way to make sure nobody gets locked out.

### Example: Resend

Any SMTP provider works. With [Resend](https://resend.com), the SMTP password is an API key, so
SMTP over TLS is as safe as their HTTP API:

1. **Verify your domain:** Resend → Domains → Add domain. Add the DNS records it shows (a DKIM `TXT`
   record, plus `MX` and `TXT` records on the `send` subdomain) and wait until it says *Verified*.
   On Cloudflare, leave these records DNS-only (grey cloud). Unverified domains get rejected or land
   in spam.
2. **Create a narrow key:** API Keys → Create, with **Sending access** only, restricted to that
   domain. A leaked key then can only send mail from it, not read or change your Resend account.
3. **Set the variables** (the SMTP user is literally `resend`; keys only use letters, digits and
   `_`, so nothing needs escaping):

   ```env
   SUPERSYNC_SMTP_URL=smtps://resend:re_xxxxxxxx@smtp.resend.com:465
   SUPERSYNC_SMTP_FROM=SuperSync <no-reply@example.com>
   ```

4. **Restart the server** so it reads them (`docker compose up -d` recreates the container), then
   use **Send test email**. If it times out, check that your host allows outgoing connections to
   port 465; some providers block SMTP ports.
5. **Ask everyone to confirm their address** in Settings → Account. Reset links only go to verified
   addresses.

Keep the key out of the repository and out of your shell history: put it in a `.env` file readable
only by its owner (`chmod 600 .env`, edited with an editor rather than `echo … >> .env`), or in your
platform's secret variables (Railway → Variables). In YAML, quote the sender:
`SUPERSYNC_SMTP_FROM: "SuperSync <no-reply@example.com>"`.

## Single sign-on (optional)

Any OpenID Connect provider works (Google, Microsoft Entra, Authentik, Keycloak, Okta…). Register
SuperSync as a web application with the redirect URI `https://<your domain>/api/v1/auth/oidc/callback`.

| Variable | Default | Purpose |
|---|---|---|
| `SUPERSYNC_OIDC_ISSUER` | — | The provider's issuer URL, e.g. `https://accounts.google.com`. |
| `SUPERSYNC_OIDC_CLIENT_ID` / `SUPERSYNC_OIDC_CLIENT_SECRET` | — | The client registered at the provider. |
| `SUPERSYNC_OIDC_NAME` | `single sign-on` | Shown on the button: "Sign in with …". |
| `SUPERSYNC_OIDC_AUTO_CREATE` | `false` | Create accounts for new people whose email the provider has verified. Otherwise people link the provider from Settings → Security after signing in with their password. |
| `SUPERSYNC_OIDC_ALLOWED_DOMAINS` | — | With auto-create, only these comma-separated email domains. |
| `SUPERSYNC_OIDC_SCOPES` | `openid email profile` | Scopes to request. |

## Webhooks

Project owners add webhooks under Project settings. Each activity event is POSTed as JSON with
`X-SuperSync-Event`, `X-SuperSync-Delivery` and `X-SuperSync-Signature: sha256=<HMAC-SHA256 of the
body with the webhook's secret>`. Failed deliveries are retried with growing pauses, in order; after
50 failures in a row the webhook pauses and its owner is notified.

Webhooks may only reach public HTTPS addresses. Set `SUPERSYNC_WEBHOOKS_ALLOW_PRIVATE=true` to allow
HTTP and private or local addresses, for receivers inside your own network.

## Health checks

- `GET /health`: the process is up (always `200` with the version).
- `GET /ready`: ready for traffic. Answers `503` with a reason when the database does not respond,
  the data folder is not writable or free space is below `SUPERSYNC_DISK_RESERVE`. The image's
  `HEALTHCHECK` uses it.
- `GET /api/aurora/health`: internal state for an external monitor such as Aurora Status
  (https://status.aurora33.org/healthcheck). Anyone gets `{"status": "ok" | "degraded" | "down"}`,
  `503` only for `down` (the database does not answer). With `AURORA_HEALTH_TOKEN` it also lists the
  checks: database, disk, storage budget, hourly maintenance, last backup, SMTP (probed at most once
  a minute), failing webhooks and unfinished uploads, plus `version.commit` and `deployedAt`. Each
  check has a three-second limit and nothing is written. Keep platform health checks on `/ready`.

## Security notes

- Serve SuperSync over HTTPS only. Session cookies are `Secure` whenever `SUPERSYNC_PUBLIC_URL`
  starts with `https://`.
- Leave `SUPERSYNC_TRUST_PROXY` off when clients reach the server directly; otherwise anyone could
  fake their address to dodge rate limits.
- Tokens start with `ss_pat_` (agents) or `ss_ses_` (sessions) so secret scanners can find leaked
  ones. Revoke them in **Settings**.
