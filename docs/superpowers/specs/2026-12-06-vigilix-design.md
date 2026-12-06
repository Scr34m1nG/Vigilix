# Vigilix — Design Document

Date: 2026-12-06
Status: Approved

## Intent

Vigilix is a self-hosted centralized monitoring dashboard for all websites hosted on the
owner's Coolify instance (`https://coolify.hityo.cloud`). It collects everything obtainable
from outside the target sites — uptime probes, access logs pulled through the Coolify API,
and coarse visitor telemetry — and centralizes it in one place. Target websites are never
modified: no login features, no scripts, no agents added to them.

## Goals

- Automatic discovery of applications on the Coolify instance (with per-app enable/disable).
- External HTTP probes: status, response time, up/down, SSL awareness.
- Log ingestion from Coolify (container/proxy logs) into a clean, searchable log store.
- Coarse visitor telemetry derived from access logs: request counts, errors, unique visitors
  (IP + user-agent hash), average response time.
- Dashboard page: at-a-glance grid of all monitored sites.
- Log page: per-site request log with filtering and search.
- SQL IDE page: run read-only SQL against the internal database.
- Single-user login protecting the dashboard (session cookie, argon2 password hashing).
- Local development and Coolify deployment use the exact same Docker image.

## Non-goals (future work)

- Beacon/analytics script embedded into target sites (approach "B" — schema is designed to
  accommodate it later).
- Alerting/notifications (Telegram/Discord) — future.
- Multi-user accounts.
- Any database other than SQLite.

## Constraints & Decisions (approved)

| Decision | Choice |
|---|---|
| Data source | Approach A: external probes + Coolify API pulls. Zero modification of target sites. Structure leaves room for approach B (beacon) later. |
| Repository | Single repo. `web/` (SvelteKit, static adapter) + `server/` (Rust, axum). One deploy, one container. |
| Frontend | SvelteKit with static adapter; Rust server serves the built static assets. |
| Backend | Rust + axum. |
| Database | SQLite via rusqlite, single file mounted as a volume. |
| Deploy | Multi-stage Dockerfile + docker-compose. Local dev uses the same image Coolify builds. |
| Retention | Full request logs: max 4 weeks age AND max 20 MB table size. Daily telemetry: max 8–12 weeks age AND max 10 MB. Prune oldest-first (FIFO) when over budget. |
| Auth | Session cookie + argon2 via `axum-login`, SQLite-backed sessions. Bootstrap user from env vars. No JWT. |
| Env vars | `VIGILIX_COOLIFY_URL`, `VIGILIX_COOLIFY_TOKEN`, `VIGILIX_USER`, `VIGILIX_PASSWORD`, `VIGILIX_DB_PATH`, `VIGILIX_BIND_ADDR` |
| Security | SQL IDE opens a `mode=ro` connection by default. No secrets in code or repo. |
| Git | GitFlow: work on `develop`, merge to `main` only when stable. Conventional Commits. SSH remote `git@github.com:Scr34m1nG/Vigilix.git`. |
| Code style | Self-documenting, minimal comments, no hardcoded config (constants/env only). Unit tests required for new logic. |

## Architecture

```
vigilix/
├── docs/superpowers/specs/   # this document
├── web/                      # SvelteKit app (adapter-static)
│   └── src/routes/           # dashboard/, logs/, sql/ pages
├── server/                   # Rust binary crate
│   └── src/
│       ├── main.rs           # bootstrap: config, db, router, poller spawn
│       ├── config.rs         # env loading (no hardcoded values)
│       ├── db.rs             # rusqlite pool, migrations
│       ├── auth.rs           # axum-login wiring
│       ├── api/              # HTTP endpoints
│       └── ingest/           # coolify client, prober, poller loop, retention
├── Dockerfile                # multi-stage: web build -> rust build -> slim runtime
├── docker-compose.yml        # local dev, same image as deployment
├── .env.example
└── .gitignore
```

Runtime shape: the Rust process serves the API under `/api/*` and the built SvelteKit static
assets for everything else. A tokio background task polls Coolify and probes sites on a
fixed interval, writes rows to SQLite, and a periodic retention job prunes old/oversized data.

## Data model (SQLite)

```sql
CREATE TABLE apps (
  id          TEXT PRIMARY KEY,        -- Coolify application uuid
  name        TEXT NOT NULL,
  url         TEXT NOT NULL,           -- primary FQDN
  enabled     INTEGER NOT NULL DEFAULT 1,
  created_at  INTEGER NOT NULL         -- unix seconds
);

CREATE TABLE probe_results (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  app_id        TEXT NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  ts            INTEGER NOT NULL,
  status_code   INTEGER,               -- NULL when unreachable
  response_ms   INTEGER,
  ok            INTEGER NOT NULL
);

CREATE TABLE request_logs (             -- full log, retention: 4 weeks / 20 MB
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  app_id        TEXT NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  ts            INTEGER NOT NULL,
  method        TEXT,
  path          TEXT,
  status        INTEGER,
  ip            TEXT,
  user_agent    TEXT
);

CREATE TABLE telemetry_daily (          -- telemetry, retention: 8-12 weeks / 10 MB
  app_id          TEXT NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  date            TEXT NOT NULL,       -- YYYY-MM-DD
  requests        INTEGER NOT NULL,
  errors          INTEGER NOT NULL,
  unique_visitors INTEGER NOT NULL,    -- distinct hash(ip || user_agent)
  avg_response_ms INTEGER,
  PRIMARY KEY (app_id, date)
);
```

`axum-login` manages its own sessions/users tables.

## API contract

All under `/api`, JSON, session-protected except `/api/login`.

| Endpoint | Method | Purpose |
|---|---|---|
| `/api/login` | POST | credentials in, session cookie out |
| `/api/logout` | POST | destroy session |
| `/api/overview` | GET | all apps: status, 24h/7d uptime %, last error, 7d telemetry summary |
| `/api/apps/:id/toggle` | POST | enable/disable monitoring for one app |
| `/api/apps/:id/logs` | GET | paginated request_logs; query params: `from`, `status`, `q` (path/ip/ua substring), `page` |
| `/api/apps/:id/telemetry` | GET | daily series; query param `days` (default 30) |
| `/api/query` | POST | SQL IDE; body `{"sql": "..."}`; executed on read-only connection |

## Retention rules

- `request_logs`: delete rows older than 28 days; additionally, if total table size
  exceeds 20 MB, delete oldest-first until under budget.
- `telemetry_daily`: delete rows older than 12 weeks (84 days); additionally cap at 10 MB
  the same way.
- Runs on a fixed interval (e.g. hourly) inside the poller loop.

## Approaches considered

1. **Postgres + separate Go/Rust poller service** — rejected: scale is tiny (30 MB caps),
   a second service contradicts the single-deploy constraint, and Postgres adds an extra
   container to Coolify for no benefit here.
2. **Next.js fullstack, no backend** — rejected by user preference; user chose
   Svelte + Rust to learn/own that stack.
3. **Chosen: SvelteKit static + Rust axum + SQLite in one container** — smallest complete
   system meeting every constraint, identical local/deploy parity via Docker.

## Left to the builder

- Exact Coolify API endpoints/DTOs used (list-applications, container logs).
- Access-log parsing details per proxy configuration.
- Chart component choice on the frontend.
- Polling/probe interval defaults (configurable via env).
