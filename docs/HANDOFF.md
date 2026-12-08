# HANDOFF — Continuidad del proyecto

## Contexto

Repositorio: AdrianY1997/local-pass. `main` sigue como base estable; GAP-011 está en `feat/gap-011-sqlite-catalog`, PR #9 listo para revisión. Nombre del producto provisional: Local PaaS. Objetivo: plataforma autohospedada estilo Netlify/Railway con núcleo Rust; WSL2 Ubuntu-PaaS ahora, Linux dedicado después.

- Código local: ~/projects/local-paas.
- Datos de desarrollo: /opt/local-paas/deployments (si se exporta PAAS_DATA_DIR).
- Token: /opt/local-paas/secrets/api-token (nunca publicar ni copiar al repo).
- API loopback 8080; gateway loopback 8081.
- Frontend: docs/FRONTEND_DESIGN.md, especialista externo. Mantener contratos v0.1 y coordinar cambios.
- Base de endurecimiento y GAP-007 validados por el operador en WSL2; ver `docs/VALIDATION_LOG.md`. GAP-011 tiene validación funcional completa y PR #9 listo para revisión, aún sin merge. GAP-013 permanece sin iniciar por decisión del operador. No etiquetar v0.2.0 hasta validar el dashboard contra la API real.

## Estado actual

- PR #2 (hardening/zip-gateway-validation) fusionado en main; endurecimiento ZIP/gateway validado en CI y WSL2.
- PR #3 (hardening/crash-recovery-durability) fusionado en main; GAP-004 cerrado con alcance acotado. WSL2 confirmó flock, persistencia de current tras reinicio del proceso y gateway correcto; no se probó corte eléctrico.
- PR #4 (hardening/zip-streaming-duplicate-tests) fusionado en main, squash 5351b8dede1841b21971217906002a23b2b4a362; GAP-012 cerrado con alcance acotado. WSL2 27/27, fmt/check/Clippy/smoke y CI verdes.
- PR #5 (`hardening/storage-quotas-gc`) fusionado mediante squash `bd8965ce8385155f47dd088f05ea3e5af5d11cb4`; GAP-005 cerrado con alcance acotado. CI 36/36 y WSL2 36/36, fmt/check/Clippy, `/usage`, `/gc` y smoke aprobados.
- Valores iniciales: 512 MiB por sitio, 10 GiB global, 1 GiB de espacio libre reservado y hasta 5 releases retenidas por sitio. Son constantes del prototipo, no configuración de producción.
- PR #6 (GAP-010 systemd) integrado mediante squash `26dc31d370d6d189ce99f54a9474dedbc1bd0c7a`; CI y smoke WSL2 completo aprobados: usuario dedicado, restart, stop/start y persistencia.
- PR #7 (GAP-009) validado en CI (39/39) y WSL2: Host/Origin/Bearer smoke, deploy/history/rejected archive/rollback/gateway y systemd dedicado con restart/stop/start/persistencia. Cierre acotado: no se probó manualmente slow-upload ni timeout TCP/header; TLS queda diferido hasta ingress.
- GAP-007 completado con alcance acotado en PR #8 (`refactor/gap-007-modules-config-tracing`): módulos `config.rs`, `security.rs`, `archive.rs`, `storage.rs`, `api.rs`, `gateway.rs` y `observability.rs` extraídos; `main.rs` queda como bootstrap/estado compartido más pruebas. CI 40/40 y validación WSL2 completa, incluida observabilidad JSON, GC, apagado graceful, recuperación y `systemd-smoke.sh` con usuario dedicado, restart, stop/start y persistencia. Evidencia: `smoke-1796702678-441`. PR #8 integrado mediante squash en main: `b3f2b7ddff9a169fc42ab267976efc1a19ad132c`.
- GAP-011 validado funcionalmente en `feat/gap-011-sqlite-catalog`, PR #9 listo para revisión (abierto, no Draft y sin merge). SQLite/SQLx, migración, reconciliación legacy y API autenticada `/api/v1/projects`. WSL2: fmt/check, 48/48 tests, Clippy `-D warnings`, build release, smoke HTTP/seguridad, importación legacy 6/6 y `systemd-smoke.sh` aprobados. CI [run 47993598816](https://github.com/AdrianY1997/local-pass/actions/runs/47993598816) verde para HEAD `cca7bd6`. Backup verificable creado; GAP-011 instalado en systemd; persistencia del catálogo y release activa confirmada tras restart y stop/start. No hay reviews ni reviewer solicitado todavía; falta revisión/aprobación antes del merge.
- Diseño detallado: `docs/GAP-011.md`.

## Validación WSL2 — GAP-007 completada

La validación manual del refactor se completó. Evidencia detallada en `docs/VALIDATION_LOG.md`. Resultado de `sudo bash scripts/systemd-smoke.sh`: `OK: dedicated user, systemd restart, stop/start and release persistence (smoke-1796702678-441)`.

Para repetirla en el futuro, detener primero cualquier instancia manual que ocupe 8080/8081; no ejecutar el binario de desarrollo mientras systemd esté activo. La unidad utiliza `/etc/local-paas/api-token` y `/var/lib/local-paas/deployments`; las pruebas manuales deben usar token y directorio temporal distintos.

## Estado actual — GAP-011

Rama: `feat/gap-011-sqlite-catalog`.

Implementación inicial en el repositorio:
- SQLx 0.8.6 y SQLite, base `PAAS_DATA_DIR/catalog.sqlite3`, WAL y synchronous FULL.
- Migración embebida `migrations/0001_create_projects.sql`.
- `src/catalog.rs`: inicialización/migraciones, reconciliación de sitios legacy, CRUD de metadatos y paginación.
- `src/storage.rs`: resumen seguro de releases por sitio.
- `src/api.rs`: `GET /api/v1/projects`, `GET /api/v1/projects/{slug}` y `PATCH /api/v1/projects/{slug}`.
- Deploy y rollback actualizan el catálogo sin convertir un fallo de metadatos posterior a la activación en un falso fallo de despliegue.
- Pruebas nuevas de migración, persistencia, reconciliación, symlink, metadatos, cursor y endpoints.
- Contrato y decisiones: `docs/GAP-011.md` y sección GAP-011 en `docs/FRONTEND_DESIGN.md`.

### Validación local WSL2 — aprobada

Commit de implementación/lockfile validado en WSL2: `7307b6416e7076e5dbefaa5d6de77e54530fc660`. HEAD actual de la rama (incluye el registro final de evidencias): `cca7bd60f9dd32ab8fd25455b391ecf39dd87ca7`.

El operador ejecutó en `~/projects/local-paas`, rama `feat/gap-011-sqlite-catalog`:
- `cargo fmt --all` y `cargo fmt --all -- --check`: correctos.
- `cargo check --locked`: correcto.
- `cargo test --locked`: 48/48, 0 fallos.
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: correcto.
- `cargo build --release --locked`: correcto.
- `git diff --check`: correcto.
- `Cargo.lock` y el formato de los cuatro módulos se consolidaron en el commit anterior; push confirmado.
- `apps/` permanece sin seguimiento y fuera de los commits. El stash `backup-local-catalog-before-gap011-fix` contiene la prueba Tokio antigua; no aplicarlo.

PR #9 abierto y listo para revisión: https://github.com/AdrianY1997/local-pass/pull/9. GitHub Actions [run 47993598816](https://github.com/AdrianY1997/local-pass/actions/runs/47993598816) completó en verde para HEAD `cca7bd6`: validación shell/systemd, fmt, check, tests, Clippy, build, validación de unidad systemd y API smoke test. PR mergeable; no hay reviews registradas ni reviewer solicitado.

Los smoke tests WSL2 se ejecutaron con instancia temporal aislada: `scripts/smoke.sh` y `scripts/security-smoke.sh` aprobaron (`smoke-1796705836-16119`). La reconciliación legacy se probó sobre una copia consistente: `imported_sites: 6`; la API devolvió seis proyectos activos con dos releases cada uno; manifiesto SHA-256 antes/después idéntico; SQLite modo 0600 y propietario `paas:paas`. Antes de instalar se respaldaron datos, binario, unidad y token en `/var/backups/local-paas-gap011.f0E0s2`; `sha256sum -c` y comparación de datos aprobaron. GAP-011 se instaló en systemd; health respondió HTTP 200 y `scripts/systemd-smoke.sh` aprobó: usuario dedicado, deploy, historial, catálogo, ZIP rechazado, auth, rollback, restart, stop/start y persistencia de catálogo/release (`smoke-1796707154-17429`). PR #9 está listo para revisión y sigue sin fusionar. Nunca apuntar una prueba temporal al directorio real del servicio.

### Criterios de aceptación verificados

1. Compilación, formato, Clippy y 48/48 pruebas confirmados en WSL2.
2. PR #9 listo para revisión; CI verde para HEAD `cca7bd6`: run `47993598816`.
3. `scripts/smoke.sh` y `scripts/security-smoke.sh` aprobados en WSL2 con directorio temporal aislado (`smoke-1796705836-16119`).
4. Importación legacy sobre copia aprobada: `imported_sites: 6`; seis proyectos activos y dos releases por proyecto; SHA-256 de releases/current sin diferencias; SQLite 0600 `paas:paas`.
5. Backup de datos, binario, unidad y token verificado (`/var/backups/local-paas-gap011.f0E0s2`); GAP-011 instalado mediante `scripts/install-systemd.sh`; health HTTP 200.
6. `sudo bash scripts/systemd-smoke.sh` aprobado (`smoke-1796707154-17429`): usuario dedicado, deploy/history/catalog, ZIP rechazado, auth, rollback, restart, stop/start y persistencia SQLite/release. Evidencia registrada en `docs/VALIDATION_LOG.md`.

La validación funcional de GAP-011 está completa con alcance acotado; el PR #9 está listo para revisión, sin aprobación registrada y sin merge. Antes de etiquetar v0.2.0 falta revisión/aprobación, merge y validar el dashboard contra la API real. GAP-013 permanece sin iniciar; no crear rama ni commits de esa etapa. Mantener API/gateway en loopback; no exponer este prototipo a Internet.

Consultar ROADMAP.md, GAPS.md y GAP-011.md antes de modificar el alcance.

## GAP-010 — systemd

GAP-010 ya está integrado en `main`. El servicio usa `/var/lib/local-paas/deployments` y `/etc/local-paas/api-token`; no migra automáticamente `/opt/local-paas/deployments`. Validación WSL2 aprobada con `sudo bash scripts/systemd-smoke.sh` (sitio `smoke-1796696501-16319`).


## Punto de parada — 2026-12-08

- GAP-011: validación funcional WSL2 y CI completas; PR #9 listo para revisión, aún no fusionado.
- No hay aprobación formal registrada ni reviewer solicitado. No simular aprobación ni fusionar hasta que la revisión requerida esté satisfecha.
- GAP-013: NO INICIADO. No existe rama, commit ni implementación de esa etapa. Detener el trabajo aquí.
