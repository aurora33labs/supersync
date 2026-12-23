# Installing SuperSync: a guide for AI agents

Written for an AI agent that can run shell commands. People can follow it too.

**Goal:** SuperSync running in Docker, its administrator created by the user and, if they want, their AI connected.

## Rules for the agent

1. Talk to the user in their language and say in one sentence what each command does before running it.
2. Never ask the user for a password in the chat. They create the administrator themselves in the browser.
3. Don't print the contents of `deploy/.env` or tokens.
4. Never run `docker compose down -v` or delete the `supersync_supersync-data` volume: it holds all the user's files.
5. Check every step before going on.

## 1. Check the requirements

```bash
docker info --format '{{.ServerVersion}}'
docker compose version
git --version
```

If Docker is missing or stopped, ask the user to install or open it (<https://docs.docker.com/get-docker/>). The first build compiles Rust: allow several minutes, about 4 GB of memory for Docker and several GB of free disk space.

## 2. Ask where it will run

- **A. Only on this computer**, to try it: continue with 3A.
- **B. On a server with a domain**, for a team: ask for the domain and continue with 3B. The domain's DNS must already point to the server, with ports 80 and 443 open.
- **C. On Railway:** follow [docs/deploy/railway.md](docs/deploy/railway.md) with the user instead.

## 3. Download and configure

```bash
git clone https://github.com/aurora33labs/supersync && cd supersync
```

If the folder already exists, go into it and don't overwrite `deploy/.env`.

**3A. This computer**

```bash
echo 'SUPERSYNC_PUBLIC_URL=http://localhost:8787' > deploy/.env
```

If port 8787 is busy, add `SUPERSYNC_PORT=8788` to that file and use the same port in the URL.

**3B. A server with a domain**

```bash
cp deploy/.env.example deploy/.env
```

Edit `deploy/.env`: set `SUPERSYNC_PUBLIC_URL=https://<domain>` and `SUPERSYNC_DOMAIN=<domain>`.

## 4. Start it

Run every command from the `supersync` folder.

```bash
# 3A
docker compose -f deploy/compose.yml --env-file deploy/.env up -d --build
# 3B: also starts Caddy, which gets the HTTPS certificate
docker compose -f deploy/compose.yml --env-file deploy/.env --profile caddy up -d --build
```

**Check:** `curl -fsS http://127.0.0.1:8787/ready` answers without an error.

## 5. Create the administrator

```bash
docker compose -f deploy/compose.yml --env-file deploy/.env logs supersync | grep "setup code"
```

Give the user the code and ask them to open `/setup` at their address (`http://localhost:8787/setup` or `https://<domain>/setup`). The code works once; a restart prints a new one until setup is done.

## 6. Connect their AI (optional)

1. The user opens **Settings → AI agents** in SuperSync and creates a token.
2. They paste the command shown on that screen in their own terminal. For Claude Code it looks like this:

   ```bash
   claude mcp add --transport http --scope user supersync http://localhost:8787/mcp \
     --header "Authorization: Bearer ss_pat_…"
   ```

3. They restart the AI app.

The Claude desktop and web apps connect without a token, but only to a public HTTPS address. Details: [docs/mcp.md](docs/mcp.md).

## 7. Tell the user

- The address of their SuperSync.
- How to stop it: `docker compose -f deploy/compose.yml --env-file deploy/.env stop`. The same command with `start` turns it on again.
- That their files are in the Docker volume `supersync_supersync-data`, and that backups are explained in [docs/operations.md](docs/operations.md).

## Update

Take a backup first, then:

```bash
git pull
docker compose -f deploy/compose.yml --env-file deploy/.env up -d --build
```

Add `--profile caddy` before `up` if you installed it with a domain.

## Troubleshooting

| Problem | What to do |
|---|---|
| `Set SUPERSYNC_PUBLIC_URL` | `--env-file deploy/.env` is missing from the command, or the variable is missing from the file. |
| The build stops with `Killed` or exit code 137 | Docker ran out of memory. Give it more in Docker Desktop → Settings → Resources and repeat. |
| Port 8787 is busy | Use `SUPERSYNC_PORT` as in step 3A. |
| No setup code in the logs | An administrator already exists: open the address and sign in. |
| No HTTPS certificate | Check that the DNS points to this server and that 80 and 443 are open, then read `… logs caddy`. |
