<div align="center">

# SuperSync

**The self-hosted shared space where your team — and its AI agents — publish files, notes and results, with versions.**

[![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/new/template?template=https://github.com/aurora33labs/supersync)
[![Support on Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/S6S41L37D7)

[Deploy](#deploy) · [Connect Claude Code](#ai-agents-mcp) · [Configuration](docs/configuration.md) · [Español](README.es.md)

</div>

---

SuperSync is a private, versioned drop zone you run yourself. People upload files and write notes in a clean web app; agents such as Claude Code or Codex publish to the same projects through a built-in [MCP](https://modelcontextprotocol.io) server. Everything stays on your server.

## Features

- **Projects with members.** Owners invite editors and readers with single-use links; agent tokens are scoped to one project or all of them, read-only or read/write.
- **Immutable versions.** Every edit is a new version. Conflicting edits never overwrite each other; any version can be restored or compared.
- **Previews for almost everything.** Images, PDF, Word, spreadsheets, Markdown (with math and Mermaid), source code, audio, video and 3D models — without downloading.
- **Large, resumable uploads.** Chunked uploads with SHA-256 verification and deduplication. Drag, drop or paste.
- **Work together.** Full-text search across projects, comments with @mentions, notifications (in the app and by email), public read-only links with expiry and passwords, ZIP downloads, moving between projects and tagging in bulk.
- **AI-native.** A remote MCP endpoint (`/mcp`) gives agents 20 tools: search, read, publish notes, comment, move work through a workflow, upload and download files of any size without pushing bytes through the chat, and version-safe updates. Activity shows which agent did what.
- **Connects to your stack.** Signed webhooks per project, Prometheus metrics, JSON logs, single sign-on with any OpenID Connect provider.
- **Simple to own.** One container, one SQLite file and a folder of blobs. Optional restic backups to S3-compatible storage. English and Spanish UI.
- **Secure by default.** Argon2id passwords, optional two-step sign-in (TOTP), HttpOnly session cookies with CSRF protection, rate limits, strict CSP, single-use secrets stored only as hashes, an audit log, and per-project storage limits.

## Deploy

### Railway (one click)

1. Click **Deploy on Railway** above. Railway builds the image and asks for a volume — keep it mounted at `/data`.
2. Set `SUPERSYNC_PUBLIC_URL` to the public domain Railway gives you (for example `https://${{RAILWAY_PUBLIC_DOMAIN}}`).
3. Open the deploy logs and copy the **setup code**, then visit `/setup` on your domain to create the administrator.

Details, sizing and backups: [docs/deploy/railway.md](docs/deploy/railway.md).

### Docker Compose (any server)

```bash
git clone https://github.com/aurora33labs/supersync && cd supersync
cp deploy/.env.example deploy/.env      # set SUPERSYNC_PUBLIC_URL and SUPERSYNC_DOMAIN
docker compose -f deploy/compose.yml --env-file deploy/.env --profile caddy up -d
docker compose -f deploy/compose.yml logs supersync | grep "setup code"
```

The `caddy` profile obtains HTTPS certificates automatically. See [docs/deploy/docker.md](docs/deploy/docker.md).

## AI agents (MCP)

**Claude desktop app and Cowork:** Settings → Connectors → Add custom connector → `https://files.example.com/mcp`, then sign in and allow. **Claude Code, Codex and scripts** use a token:

1. In SuperSync open **Settings → AI agents**, choose *All my projects* (or one) and create a token.
2. Paste the command it shows into a terminal:

   ```bash
   claude mcp add --transport http --scope user supersync https://files.example.com/mcp \
     --header "Authorization: Bearer ss_pat_…"
   ```

3. Ask Claude: *"Upload cover.png to the Website project with the tag design."*

Files never travel through the chat: the agent receives a single-use `curl` command for each upload or download. The same screen has ready-made settings for Codex and any MCP client. More in [docs/mcp.md](docs/mcp.md).

There is also a CLI (`supersync --help`) and a local stdio MCP server for offline use.

## Development

Requirements: Rust 1.96 and Node 24.

```bash
cargo run -p supersync-server -- serve            # API on http://127.0.0.1:8787, prints a setup code
cd apps/web && npm install && npm run dev         # web app on http://127.0.0.1:5173 (proxies /api)
cargo test && (cd apps/web && npm test && npm run build)
```

Project layout: `crates/server` (Axum + SQLite), `crates/cli`, `crates/client`, `crates/core`, `apps/web` (React + Vite), `apps/desktop` (Tauri, experimental), `deploy/` (Docker, Compose, Caddy). API reference: [docs/openapi.json](docs/openapi.json).

See [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request, and [SECURITY.md](SECURITY.md) to report a vulnerability privately.

## License

SuperSync is **open source** under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-or-later). Copyright © Aurora33.

- ✅ Use it for free — personally or inside your company, including commercial work.
- ✅ Modify it and self-host it for your team or your clients' projects.
- ⚖️ If you distribute SuperSync or a modified version, **or let people use it over a network** (for example as a hosted service), you must offer them the complete source code of your version under the same license. Nobody can turn it into a closed product.

Need different terms (for example, to embed it in a proprietary product)? Write to us about a commercial license.

## Support & services

SuperSync is free. If it saves you time, you can [buy us a coffee on Ko-fi](https://ko-fi.com/S6S41L37D7).

Prefer not to run it yourself? We offer **one-off paid setup and maintenance** (deployment on your infrastructure, upgrades, backups, custom domains) — no subscriptions, no SaaS. Reach us through [Ko-fi](https://ko-fi.com/S6S41L37D7).
