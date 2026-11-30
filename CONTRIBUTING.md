# Contributing

Thanks for helping! Bug reports, translations, docs and code are all welcome.

## Before you start

- For anything bigger than a small fix, open an issue first so we can agree on the approach.
- Security problems go through [SECURITY.md](SECURITY.md), never public issues.

## Development

```bash
cargo run -p supersync-server -- serve           # API on 127.0.0.1:8787
cd apps/web && npm install && npm run dev        # http://127.0.0.1:5173
```

Before sending a pull request:

```bash
cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test
python3 scripts/check_static.py
cd apps/web && npm test && npm run build         # type-checks with tsc --noEmit
```

Guidelines:

- Keep changes focused; match the style of the surrounding code.
- Add tests for behaviour changes (`crates/server/tests` for the API, `*.test.ts` for the web).
- Database migrations must be additive (new tables or columns), never destructive.
- UI text lives in `apps/web/src/i18n/`; add every new string in English and Spanish.
- Update `docs/openapi.json` when you change the API.

## Contributor license agreement

SuperSync is distributed under the GNU Affero General Public License v3.0 (AGPL-3.0), and its
maintainers also offer paid setup, maintenance and other licensing. To keep that possible, every
contribution needs this agreement. By
opening a pull request you confirm that:

1. You wrote the contribution, or have the right to submit it.
2. You grant the SuperSync maintainers (Aurora33) a perpetual, worldwide, non-exclusive, royalty-free,
   irrevocable license to use, modify, sublicense and distribute your contribution under the
   AGPL-3.0 or any other license, including commercial ones.
3. You keep the copyright of your contribution and may use it however you like.

Add this line to your pull request description:

> I agree to the SuperSync contributor license agreement in CONTRIBUTING.md.
