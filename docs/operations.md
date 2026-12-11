# Operations

## Health

- `GET /health` — process is up, with the version.
- `GET /ready` — the database answers (used by Docker and Railway health checks).
- `GET /api/aurora/health` — the checks behind it, for an external monitor (`AURORA_HEALTH_TOKEN`;
  see [configuration](configuration.md#health-checks)). It never restarts anything.
- **Admin → Overview** shows the storage budget, free disk, pending uploads and the last backup.

Logs include HTTP method, path and status — never request bodies, file contents or credentials.

An hourly maintenance task removes uploads abandoned for seven days, expired sessions, tokens,
invitations, reset codes and MCP tickets. Published versions are kept until an owner purges them
from the trash.

## Backups

`supersync-server snapshot --out EMPTY_DIR` writes a consistent copy: `supersync.sqlite`
(via `VACUUM INTO`), the referenced files under `blobs/`, and `manifest.json`. Inside the data
volume the files are hard links (no extra space); elsewhere they are copied. A file that vanished
while the snapshot ran (its project was just deleted) is left out with a warning and counted in
`manifest.json` as `missing_files`. The command uses the database as it is: it never migrates,
and refuses to run when its version does not match the schema.

The scheduled backup (see [configuration](configuration.md#backups)) writes that snapshot to
`DATA_DIR/.snapshot`, uploads it with restic, keeps 7 daily, 4 weekly and 6 monthly copies, and
removes the folder again.

Before applying new migrations the server copies the database to
`DATA_DIR/pre-migrate-<version>.sqlite` (the three most recent copies are kept); it does not start
if that copy cannot be made.

Snapshots contain user accounts and session hashes: treat them as private.

## Restore

1. Restore the chosen snapshot into a new folder:

   ```bash
   restic -r "$RESTIC_REPOSITORY" restore latest --target ./restored
   ```

2. The snapshot sits under its original path, e.g. `./restored/data/.snapshot` (older backups:
   `./restored/tmp/supersync-snapshot.*`). Check it contains `manifest.json`, `supersync.sqlite`
   and `blobs/`.
3. Start a test instance with that folder as `SUPERSYNC_DATA_DIR` on another port and check a few
   projects, versions and downloads.
4. For the real recovery, stop the service, keep a copy of the current data, put the restored files
   in the data volume and start the same (or newer) SuperSync version.
5. If the incident involved leaked credentials, revoke sessions and tokens afterwards.

Pending uploads are not part of backups; interrupted uploads must be started again.

## Updates

Back up first, then deploy the new image. Migrations run on start and are additive. Check `/ready`
and publish/download something. To roll back, deploy the previous image; if a migration already ran
and the old version refuses to start, restore the backup taken before the update, or stop the
service and put `pre-migrate-<version>.sqlite` back as `supersync.sqlite` (removing the `-wal` and
`-shm` files next to it); changes made since the update are lost either way.

## Accounts

- **New account:** Admin → Users → Invite. The link (`/invite#…`) works once for seven days.
- **Project access:** Project → Members → invite link (editor or reader), or add an existing user:
  type part of their username or name and pick them from the suggestions. An invitation never lowers
  someone's role.
- **Renaming people:** anyone can change their own username in Settings → Profile; administrators
  change anyone's name, username and email in Admin → Users.
- **Administrators** signed in on the web can open, change and delete any project, even ones they
  are not a member of. Each change there is recorded as `admin_override` in the audit log. Their
  agent tokens only reach the projects they belong to.
- **Forgotten password:** see [Lost access](#lost-access).
- **Agent tokens:** Settings → AI agents. 90 days; one project or all; read or
  read/write. A token for all projects follows the user's current memberships.
- **Remote MCP (`/mcp`):** requires `Authorization: Bearer`; the web cookie is not accepted. Upload
  and download tickets are single-use, expire in one hour, travel in the `X-SuperSync-Ticket` header
  and die with the token that issued them.

Secrets in invitation and reset links live in the URL fragment, which browsers never send to the
server. Storage is shared by all users; there are no per-user quotas yet.

## Freeing space

SuperSync never deletes publications on its own. Each project's **Cleanup** page (in the project
menu) suggests what could go to the trash and what has been in the trash long enough to delete for
good; owners also get a weekly notice. The Overview in Administration lists every project with
suggestions and how much space they would free. Adjust the day counts in Admin → Instance. Space
comes back when publications are deleted for good; the hourly maintenance then removes files no
other publication uses.

## Lost access

Every way of resetting a password ends the same way: a one-hour link `/reset#CODE` where the person
chooses a new password. Using it signs out every session of that account and revokes every agent
token (reconnect Claude and other agents afterwards) and is recorded as `password_reset` in the
audit log.

| Situation | What to do |
|---|---|
| Email is set up and the account has a verified address | The person uses **Forgot password?** on the sign-in page. |
| An administrator can still sign in | Admin → Users → ⋯ → **Reset password**, then send the link privately. |
| Nobody can sign in (single admin, no email) | Create the code from a shell on the server, below. |

From a shell on the server, inside the container:

```sh
# Docker Compose (service name from deploy/compose.yml)
docker compose exec supersync supersync-server reset USERNAME
# Plain docker
docker exec -it CONTAINER supersync-server reset USERNAME
```

It prints a code; open `https://YOUR-SERVER/reset#CODE` within an hour. The code is the secret:
don't paste it into chats or tickets, and run the command again if it expires.

Two-step verification recovery codes (Settings → Security) only replace the authenticator; they
don't reset a password. To avoid needing the server shell at all, set up [email](configuration.md#email-optional)
and keep a second administrator account for emergencies.
