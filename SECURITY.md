# Security policy

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately through
[GitHub security advisories](https://github.com/aurora33labs/supersync/security/advisories/new).

Include the version (`/health` shows it), how to reproduce the problem and its impact. We answer
within 5 working days and agree on a disclosure date with you once a fix is ready. We are happy to
credit you in the release notes.

## Supported versions

Security fixes go into the latest release. Self-hosters should update promptly; migrations are
additive and run automatically.

## Scope

In scope: the server (`crates/server`), the web app (`apps/web`), the CLI and the container image.
Out of scope: issues that need a compromised host or administrator account, missing hardening of a
specific deployment (for example a proxy without HTTPS), and denial of service by exhausting the
storage you allowed.

## Hardening built in

Argon2id password hashing · HttpOnly, SameSite=Strict session cookies plus a CSRF header ·
per-address and per-account rate limits · strict Content-Security-Policy · single-use invitation,
reset, setup and transfer codes stored only as SHA-256 hashes · user files served as downloads in a
sandbox unless they are safe media · dependency audits (`cargo deny`, `npm audit`) in CI.
