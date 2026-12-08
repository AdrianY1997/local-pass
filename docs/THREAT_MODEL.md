# Threat model — Local PaaS v0.1

Status: living document for the single-admin, loopback-only prototype. This is not a production security certification.

## Scope and security objective

Local PaaS accepts ZIP archives, stores immutable static releases, selects an active release, and serves files through a local gateway. The current deployment model is one trusted administrator on one Linux host. API and gateway bind to `127.0.0.1`; WSL2 is a development/test environment, not a production isolation boundary.

The objective is to prevent an untrusted site archive or browser origin from crossing into the host's administrative API or persistent storage, and to preserve release integrity when requests fail.

## Assets

1. **Admin Bearer token** — grants deploy, rollback, history, usage and garbage-collection operations.
2. **Deployment data** — release files, active `current` pointers, staging directories and process lock.
3. **Host integrity** — the `local-paas` service account, executable, systemd unit and filesystem permissions.
4. **Availability** — API/gateway responsiveness, disk capacity and the active release.
5. **Browser origin boundary** — separation between hosted, untrusted HTML/JavaScript and the local admin API.

## Trust boundaries

- **Operator → service:** operator controls token, service installation and filesystem. Treat token and root-owned service files as secrets/trusted configuration.
- **Browser → API:** browser content is untrusted. A malicious hosted app must not be able to use DNS rebinding, Host confusion, ambient cookies or permissive CORS to reach administrative actions.
- **ZIP → storage:** every uploaded archive is untrusted input. Extraction must validate names, types, sizes, duplicate entries and CRC before publication.
- **Service → filesystem:** service runs as the dedicated `local-paas` account. Applications cannot write the data directory or service configuration.
- **Future ingress → service:** not implemented. Any future reverse proxy becomes a new trust boundary and must be explicitly configured as trusted.

## Threats and current mitigations

| Threat | Current mitigation | Residual risk |
| --- | --- | --- |
| DNS rebinding / hostile Host reaches API | API accepts only `localhost:8080` or `127.0.0.1:8080`; duplicate or malformed Host rejected. Gateway accepts only a valid `<site>.localhost:8081` authority and requires port 8081. | Browser, resolver and proxy behavior must be retested when adding a dashboard, custom domains or reverse proxy. |
| Cross-origin browser request / CSRF | API rejects any supplied Origin that is not the exact same HTTP origin. No CORS allowlist and no cookie authentication; admin routes require Bearer token. | Requests without Origin are accepted for CLI use; Bearer token must never be embedded in hosted app code, URLs or browser storage. |
| Token guessing / timing observation | Bearer token comparison does not exit on the first mismatching byte; startup accepts 32–128 ASCII alphanumeric characters; admin attempts limited globally to 120/minute and four in flight. | Rate limit is in-memory, global and per process, not per-user or distributed. Restart resets it; all local clients share it. |
| Slow or abandoned ZIP body | ZIP body collection has a 60-second timeout and 32 MiB compressed limit before deploy side effects begin. | TCP header-read/connection-level slowloris protection is not implemented; loopback-only binding is part of the security boundary. |
| Slow gateway dispatch | Gateway request dispatch is limited to 10 seconds; only GET/HEAD is served. | Timeout does not cap the lifetime of a response body once streaming begins. |
| ZIP traversal, links, bombs, malformed data | Entry count, compressed/unpacked size, CRC, path/type, duplicate-name and header consistency validation; streaming extraction to staging; release published only after validation. | Parser and filesystem regressions remain possible; continue fuzzing and dependency review. |
| Data corruption / concurrent writers | Exclusive process lock, durable fsync/rename publication, fail-closed recovery, immutable releases and coordinated gateway/GC leases. | WSL2 tests do not simulate physical disk failure or power loss. Filesystem guarantees vary; do not assume NFS or `/mnt/c` semantics. |
| Compromised service process | systemd dedicated user, root-owned credential delivered through `LoadCredential`, restricted writable state path, no Linux capabilities and systemd hardening. | A service compromise can still modify all deployments and serve malicious content; kernel/host compromise is out of scope. |
| Malicious hosted HTML/JS | Gateway is separate from API; nosniff and no-cache headers; site selection by validated hostname. | Hosted content executes in visitors' browsers. Do not share sensitive cookies with `localhost` apps; do not place admin credentials in sites. |

## Deliberate non-goals for this milestone

- Public Internet exposure, multi-user access, tenant isolation or a production SLA.
- TLS inside the Rust process. The API and gateway remain HTTP on IPv4 loopback only.
- Connection-level header/read timeouts and a distributed/per-IP rate limiter.
- Custom domains, trusted proxy headers, public DNS, certificates or ACME automation.
- Running arbitrary build commands, Docker/Podman workloads, GitHub Actions or customer code on the host.
- Protecting against a malicious local administrator or a fully compromised host.

## TLS and future ingress decision

TLS is intentionally deferred until the domain/ingress phase. Before any public access:

1. Terminate TLS with a maintained reverse proxy such as Caddy; do not implement TLS primitives in this application.
2. Keep the Rust listeners private on loopback or a Unix socket; never expose the API port directly.
3. Restrict proxy-to-service access and trust forwarded headers only from explicitly configured proxy addresses.
4. Validate the external Host against configured domains; do not derive a tenant solely from an untrusted `X-Forwarded-Host`.
5. Add connection/header/body timeouts and rate limits at ingress as well as application-level controls.
6. Separate customer site origins from the control-plane dashboard/API. Never share admin cookies or tokens with customer sites.
7. Add TLS renewal, backup/restore, audit logs, RBAC and isolation tests before declaring production readiness.

## Validation checklist

- [x] CI: formatting, check, 39 tests, Clippy with `-D warnings`, build, systemd unit validation, deployment smoke and `scripts/security-smoke.sh` (run 47972085918).
- [x] WSL2: API rejects hostile Host (421) and cross-origin Origin (403); same-origin and Bearer-authenticated CLI requests work; invalid Bearer returns 401.
- [x] CI: constant-time Bearer comparison (including altered/short values), admin rate limit 429/Retry-After and gateway authority/port regression tests.
- [ ] WSL2: oversized/slow upload timeout tested end-to-end before deployment side effects; this remains a manual follow-up, not claimed by the smoke output.
- [x] WSL2: valid `<site>.localhost:8081` gateway serves deployed content; CI covers invalid gateway authority/port. A separate WSL2 negative gateway probe remains optional follow-up.
- [x] WSL2: systemd smoke confirms dedicated service user, restart, stop/start and release persistence; final `systemctl status` reports `active (running)`.

## Review triggers

Revisit this document whenever adding a dashboard, cookies, CORS, custom domains, TLS termination, reverse proxies, remote agents, GitHub webhooks, build workers, containers, multi-user access or a non-loopback listener.
