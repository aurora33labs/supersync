# Deploy with Docker

## Docker Compose with automatic HTTPS

Requirements: a server with Docker, ports 80 and 443 open, and a DNS record pointing your domain to it.

```bash
git clone https://github.com/aurora33labs/supersync && cd supersync
cp deploy/.env.example deploy/.env
$EDITOR deploy/.env          # SUPERSYNC_PUBLIC_URL=https://files.example.com, SUPERSYNC_DOMAIN=files.example.com
docker compose -f deploy/compose.yml --env-file deploy/.env --profile caddy up -d
docker compose -f deploy/compose.yml --env-file deploy/.env logs supersync | grep "setup code"
```

Then open `https://files.example.com/setup`.

Data lives in the `supersync-data` volume. To use a host folder instead, replace the volume with a
bind mount such as `/srv/supersync:/data`; the container fixes its ownership on start.

## Behind your own proxy

Skip the `caddy` profile and forward your proxy to `127.0.0.1:8787`. Allow request bodies of at
least 16 MB, keep `SUPERSYNC_TRUST_PROXY=true` and pass `X-Forwarded-For`. Behind Cloudflare also
set `SUPERSYNC_CLIENT_IP_HEADER=CF-Connecting-IP`.

## Plain docker run

```bash
docker run -d --name supersync -p 127.0.0.1:8787:8787 -v supersync-data:/data \
  -e SUPERSYNC_PUBLIC_URL=https://files.example.com -e SUPERSYNC_TRUST_PROXY=true \
  ghcr.io/aurora33labs/supersync:latest
```

## Updating

```bash
docker compose -f deploy/compose.yml --env-file deploy/.env pull
docker compose -f deploy/compose.yml --env-file deploy/.env up -d
```

Database migrations run automatically on start and only add to the schema. Take a backup first
(see [operations.md](../operations.md)).
