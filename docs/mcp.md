# AI agents and MCP

SuperSync exposes a remote [Model Context Protocol](https://modelcontextprotocol.io) server at
`/mcp` (Streamable HTTP, stateless). Clients authenticate with OAuth (the Claude apps) or with a
token in a header (Claude Code, Codex, scripts).

## Claude desktop app and Cowork

1. In Claude open **Settings → Connectors → Add custom connector**.
2. Paste `https://files.example.com/mcp` (your server's address; SuperSync shows it in
   **Settings → AI agents**).
3. Claude opens a SuperSync page: sign in, choose one project or all of them, read or read and
   write, and whether Claude may create public links to files (needed to hand images and videos to
   services such as Buffer). Click **Allow**.

The connection appears in **Settings → AI agents → Connected apps**, where you can disconnect it at
any time. Under the hood this is OAuth 2.1 with PKCE and dynamic client registration; access tokens
last an hour and refresh themselves. `SUPERSYNC_PUBLIC_URL` must be set.

### Example: scheduling posts in Buffer

Use the **Social media** workflow for the project (choose it when creating the project, or later in
**Project settings → Workflow → Start from a template**: New, In review, Approved, Scheduled,
Published, Discarded; rename them as you like). Every project has a workflow. The status is not a
tag: changing it never creates a version, and every project's statuses belong to fixed categories,
so "what is still pending" works whatever the names are.

With the SuperSync and Buffer connectors both enabled, give Claude (for example as the
instructions of a Claude project) a routine like this:

> In the SuperSync project "Social", list publications with status "Approved" (`search_items`
> with `status`). For each one, read it with `read_item` and look at its images with `view_file`.
> Write the post for each network from the text, get public URLs of the media with
> `public_file_link`, and schedule it in Buffer with those URLs. Then move it to "Scheduled" with
> `set_status`, with a comment listing the networks, dates and Buffer links. Never schedule
> anything that is not "Approved".

To ask what is still to do, Claude uses `search_items` with `stage: "open"` (every status in the
*To do* and *In progress* categories).

Public file links expire (30 days by default), long after Buffer has copied the media.

To show a result to someone, ask Claude to create a public link and post it as a comment (for
example *"make a public link to the final cover and add it as a comment on the brief"*): it calls
`public_file_link` and then `add_comment` with the page link. Chat apps such as Slack or WhatsApp
unfurl that page with the publication's title and first image.

## Connect with a token

Create a token in **Settings → AI agents**. The screen shows the exact command
or configuration for each client:

- **Claude Code**

  ```bash
  claude mcp add --transport http --scope user supersync https://files.example.com/mcp \
    --header "Authorization: Bearer ss_pat_…"
  ```

- **Codex** (`~/.codex/config.toml`)

  ```toml
  [mcp_servers.supersync]
  url = "https://files.example.com/mcp"
  http_headers = { Authorization = "Bearer ss_pat_…" }
  ```

- **Other clients:** see [mcp.example.json](mcp.example.json).

## Tools

| Tool | What it does |
|---|---|
| `whoami` | User and token scope |
| `list_projects` | Projects with id, role and workflow statuses (name, category, count) |
| `search_items` | Search a project (text, kind, author, tag, workflow `status` or `stage`, trash), newest first |
| `read_item` | Title, text, tags, version and files of a publication |
| `read_text_file` | Inline content of a text attachment up to 256 KiB |
| `list_versions` | Version history |
| `list_activity` | Project activity |
| `list_members` | Members and roles |
| `create_note` | Publish Markdown |
| `update_item` | New version of title, text or tags, with conflict detection |
| `prepare_upload` | Single-use shell command that uploads a local file of any size in 8 MiB blocks with `curl` (new item or new version); running it again after an interruption carries on |
| `download_link` | Single-use `curl` command to download an attachment without overwriting local files |
| `view_file` | Shows an image (resized to at most 1568 px) or text file to the model directly, without a terminal |
| `public_file_link` | Public link to a note or its files with a preview: page URL, direct file URLs for services that fetch media by URL, Markdown with the images, a link block and a thumbnail the chat can show. `latest: true` follows the newest version (needs permission to create public links) |
| `set_status` | Move publications to a workflow status by name (no new version), optionally with a comment |
| `list_comments` / `add_comment` | Read and write comments; `@username` notifies members |
| `trash_item` / `restore_item` | Move to or out of the trash |

Uploads never depend on how large a request your proxy accepts: the command reads the file in
8 MiB blocks and sends each one as its own request, and the server verifies the SHA-256 of the
whole file before publishing. It needs a POSIX shell with `curl`, `tail` and `head` (Linux, macOS,
WSL or Git Bash on Windows). The ticket stays valid while blocks keep arriving.

The server also sends usage instructions on connect (search before publishing, use `base_version`
for updates, never paste binary content into a tool).

## Permissions

Tools act with the token's permissions: a read token cannot publish, and a project token cannot see
other projects. Revoking the token disconnects the agent and voids its pending tickets.

## Local alternative

`supersync mcp serve --root /path/to/outputs` runs a stdio MCP server from the CLI. It reads and
writes files directly, but only inside the given roots. Configure `SUPERSYNC_SERVER` and
`SUPERSYNC_TOKEN` for it.
