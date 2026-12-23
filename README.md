![SuperSync: one shared space for your team and its AI agents](docs/img/cover.png)

<p align="center"><b>English</b> · <a href="README.es.md">Español</a></p>

<p align="center">
  <a href="https://railway.com/new/template?template=https://github.com/aurora33labs/supersync"><img src="https://railway.com/button.svg" alt="Deploy on Railway" height="36"></a>
  <a href="https://ko-fi.com/aurora33"><img src="https://ko-fi.com/img/githubbutton_sm.svg" alt="Support us on Ko-fi" height="36"></a>
</p>

# SuperSync

A private space, on your own server, where your team and its AI agents share files, notes and results. Every change is saved as a new version, so nothing gets overwritten.

![How it works: people and agents publish to your server, then review and share](docs/img/how-it-works.png)

## Install it with a prompt

Paste this into an AI agent that can run commands on your computer or server (Claude Code, Codex, Gemini CLI…):

```text
Install SuperSync for me by following https://github.com/aurora33labs/supersync/blob/main/INSTALL.md step by step. First ask me whether I only want to try it on this computer or publish it on a domain. Tell me what each command does before you run it, and when you finish give me the address and the setup code.
```

## Install it by hand

You need [Docker](https://docs.docker.com/get-docker/). To try it on your computer:

```bash
git clone https://github.com/aurora33labs/supersync && cd supersync
echo 'SUPERSYNC_PUBLIC_URL=http://localhost:8787' > deploy/.env
docker compose -f deploy/compose.yml --env-file deploy/.env up -d --build
docker compose -f deploy/compose.yml --env-file deploy/.env logs supersync | grep "setup code"
```

The first build compiles everything and can take several minutes. Then open <http://localhost:8787/setup> and enter the code to create the administrator.

To publish it for your team: [your own server with HTTPS](docs/deploy/docker.md) or [Railway](docs/deploy/railway.md).

## What you can do

- **Share by project.** Invite editors and readers with single-use links.
- **Preview without downloading.** Images, PDF, Word, spreadsheets, Markdown, code, audio, video and 3D models.
- **Work together.** Search, comments with @mentions, notifications and a workflow per project.
- **Send large files.** Uploads resume if the connection drops.
- **Publish a link.** Read-only, with an expiry date and a password if you want.
- **Keep it simple.** One container, one SQLite file and one folder. The interface is in English and Spanish.

![Versions: edit, detect conflicts and restore](docs/img/versions.png)

## Connect your AI

Agents use SuperSync through its [MCP](https://modelcontextprotocol.io) server, with 20 tools to search, read, publish, comment and move work forward.

- **Claude app:** Settings → Connectors → Add custom connector → `https://your-domain/mcp`. It needs a public HTTPS address.
- **Claude Code, Codex and others:** in SuperSync open **Settings → AI agents**, create a token and paste the command it shows you.

Then ask: *"Upload cover.png to the Website project with the tag design."* More in [docs/mcp.md](docs/mcp.md).

## Documentation

| I want to… | Read |
|---|---|
| Install it with an agent | [INSTALL.md](INSTALL.md) |
| Publish it on a server or Railway | [Docker](docs/deploy/docker.md) · [Railway](docs/deploy/railway.md) |
| Change settings, email or single sign-on | [Configuration](docs/configuration.md) |
| Back up, update or monitor it | [Operations](docs/operations.md) |
| Develop or contribute | [CONTRIBUTING.md](CONTRIBUTING.md) · [API](docs/openapi.json) |
| Report a vulnerability | [SECURITY.md](SECURITY.md) |

## Support the project

SuperSync is free. If it is useful to you, [buy us a coffee on Ko-fi](https://ko-fi.com/aurora33). We also offer one-off paid setup and maintenance: write to us there.

## License

[AGPL-3.0-or-later](LICENSE) © Aurora33. You can use it for free, also at work, and modify it. If you distribute it **or offer it to others over a network**, you must share the complete source code of your version under the same license. Need other terms? Write to us about a commercial license.
