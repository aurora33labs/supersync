# Deploy on Railway

SuperSync runs as a single Railway service with a volume.

## One-click template

1. Use the **Deploy on Railway** button in the README.
2. Keep the volume mounted at **`/data`** (the service refuses to deploy without it).
3. Variables:

   | Variable | Value |
   |---|---|
   | `SUPERSYNC_PUBLIC_URL` | `https://${{RAILWAY_PUBLIC_DOMAIN}}` (or your custom domain) |
   | `SUPERSYNC_TRUST_PROXY` | `true` |
   | `SUPERSYNC_STORAGE_BUDGET` | `auto` |

4. When the deploy is healthy, open **Deployments → View logs**, copy the setup code and visit
   `https://<your-domain>/setup`.

Railway injects `PORT`; SuperSync listens on it automatically. The health check is `/ready`.

## From your fork

1. Fork the repository and create a Railway project from it. `railway.json` selects
   `deploy/Dockerfile`, the health check and the restart policy.
2. Add a volume mounted at `/data` and the variables above.
3. Generate a domain under **Settings → Networking**.

Building from source takes several minutes (Rust release build). To deploy faster, create the
service from the prebuilt image `ghcr.io/aurora33labs/supersync:latest` instead of the repository.

## Sizing

- **Volume:** the storage budget `auto` uses the whole volume minus a 256 MiB reserve. Grow the
  volume in Railway and redeploy to raise it.
- **Memory:** 512 MB is enough for small teams; thumbnails of very large images use the most.
- **Max file size:** `SUPERSYNC_MAX_FILE_SIZE` (default `1GiB`).

## Backups

Enable Railway's volume backups, and for an off-site copy add the restic variables from
[configuration.md](../configuration.md#backups) (for example a Cloudflare R2 or Backblaze B2
bucket). The server backs up once a day.

## Publishing the template (maintainers)

1. In Railway, **Templates → New template**, source: this repository (or the GHCR image).
2. Add the volume at `/data` and the variables above, with `SUPERSYNC_PUBLIC_URL` defaulting to
   `https://${{RAILWAY_PUBLIC_DOMAIN}}` and a generated domain.
3. Publish, then replace the button link in `README.md` and `README.es.md` with the template URL.
