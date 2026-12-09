# HANDOFF — Continuidad del proyecto

## Contexto

Repositorio: AdrianY1997/local-pass. `main` es la base estable e incluye GAP-011 integrado mediante squash de PR #9. Nombre del producto provisional: Local PaaS. Objetivo: plataforma autohospedada estilo Netlify/Railway con núcleo Rust; WSL2 Ubuntu-PaaS ahora, Linux dedicado después.

- Código local: ~/projects/local-paas.
- Datos de desarrollo: /opt/local-paas/deployments (si se exporta PAAS_DATA_DIR).
- Token: /opt/local-paas/secrets/api-token (nunca publicar ni copiar al repo).
- API loopback 8080; gateway loopback 8081.
- Frontend: docs/FRONTEND_DESIGN.md, especialista externo. Mantener contratos v0.1 y coordinar cambios.
- Base de endurecimiento y GAP-007 validados por el operador en WSL2; ver `docs/VALIDATION_LOG.md`. GAP-011 tiene validación funcional completa e integrado en `main` mediante squash. GAP-013 permanece sin iniciar por decisión del operador. No etiquetar v0.2.0 hasta validar el dashboard contra la API real.

## Estado actual

- PR #2 (hardening/zip-gateway-validation) fusionado en main; endurecimiento ZIP/gateway validado en CI y WSL2.
- PR #3 (hardening/crash-recovery-durability) fusionado en main; GAP-004 cerrado con alcance acotado. WSL2 confirmó flock, persistencia de current tras reinicio del proceso y gateway correcto; no se probó corte eléctrico.
- PR #4 (hardening/zip-streaming-duplicate-tests) fusionado en main, squash 5351b8dede1841b21971217906002a23b2b4a362; GAP-012 cerrado con alcance acotado. WSL2 27/27, fmt/check/Clippy/smoke y CI verdes.
- PR #5 (`hardening/storage-quotas-gc`) fusionado mediante squash `bd8965ce8385155f47dd088f05ea3e5af5d11cb4`; GAP-005 cerrado con alcance acotado. CI 36/36 y WSL2 36/36, fmt/check/Clippy, `/usage`, `/gc` y smoke aprobados.
- Valores iniciales: 512 MiB por sitio, 10 GiB global, 1 GiB de espacio libre reservado y hasta 5 releases retenidas por sitio. Son constantes del prototipo, no configuración de producción.
- PR #6 (GAP-010 systemd) integrado mediante squash `26dc31d370d6d189ce99f54a9474dedbc1bd0c7a`; CI y smoke WSL2 completo aprobados: usuario dedicado, restart, stop/start y persistencia.
- PR #7 (GAP-009) validado en CI (39/39) y WSL2: Host/Origin/Bearer smoke, deploy/history/rejected archive/rollback/gateway y systemd dedicado con restart/stop/start/persistencia. Cierre acotado: no se probó manualmente slow-upload ni timeout TCP/header; TLS queda diferido hasta ingress.
- GAP-007 completado con alcance acotado en PR #8 (`refactor/gap-007-modules-config-tracing`): módulos `config.rs`, `security.rs`, `archive.rs`, `storage.rs`, `api.rs`, `gateway.rs` y `observability.rs` extraídos; `main.rs` queda como bootstrap/estado compartido más pruebas. CI 40/40 y validación WSL2 completa, incluida observabilidad JSON, GC, apagado graceful, recuperación y `systemd-smoke.sh` con usuario dedicado, restart, stop/start y persistencia. Evidencia: `smoke-1796702678-441`. PR #8 integrado mediante squash en main: `b3f2b7ddff9a169fc42ab267976efc1a19ad132c`.
- GAP-011 integrado en `main` mediante squash de PR #9: `069221bfc31d92016eb549f916f0e7d78c77ab8b`. SQLite/SQLx, migración, reconciliación legacy y API autenticada `/api/v1/projects`. WSL2: fmt/check, 48/48 tests, Clippy `-D warnings`, build release, smoke HTTP/seguridad, importación legacy 6/6 y `systemd-smoke.sh` aprobados. CI del PR [run 47994373189](https://github.com/AdrianY1997/local-pass/actions/runs/47994373189) verde para HEAD `09f48b0`. Backup verificable creado; GAP-011 instalado en systemd; persistencia del catálogo y release activa confirmada tras restart y stop/start. CI post-merge de `main`: [run 47994795976](https://github.com/AdrianY1997/local-pass/actions/runs/47994795976).
- Diseño detallado: `docs/GAP-011.md`.

## Validación WSL2 — GAP-007 completada

La validación manual del refactor se completó. Evidencia detallada en `docs/VALIDATION_LOG.md`. Resultado de `sudo bash scripts/systemd-smoke.sh`: `OK: dedicated user, systemd restart, stop/start and release persistence (smoke-1796702678-441)`.

Para repetirla en el futuro, detener primero cualquier instancia manual que ocupe 8080/8081; no ejecutar el binario de desarrollo mientras systemd esté activo. La unidad utiliza `/etc/local-paas/api-token` y `/var/lib/local-paas/deployments`; las pruebas manuales deben usar token y directorio temporal distintos.

## Estado integrado — GAP-011

Rama de trabajo fusionada: `feat/gap-011-sqlite-catalog`; PR #9 cerrado y fusionado. Rama estable actual: `main`.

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

PR #9 fue fusionado mediante squash: https://github.com/AdrianY1997/local-pass/pull/9. Commit de integración en `main`: `069221bfc31d92016eb549f916f0e7d78c77ab8b`. CI pre-merge [run 47994373189](https://github.com/AdrianY1997/local-pass/actions/runs/47994373189) aprobada; CI post-merge [run 47994795976](https://github.com/AdrianY1997/local-pass/actions/runs/47994795976) lanzada para el commit de integración.

Los smoke tests WSL2 se ejecutaron con instancia temporal aislada: `scripts/smoke.sh` y `scripts/security-smoke.sh` aprobaron (`smoke-1796705836-16119`). La reconciliación legacy se probó sobre una copia consistente: `imported_sites: 6`; la API devolvió seis proyectos activos con dos releases cada uno; manifiesto SHA-256 antes/después idéntico; SQLite modo 0600 y propietario `paas:paas`. Antes de instalar se respaldaron datos, binario, unidad y token en `/var/backups/local-paas-gap011.f0E0s2`; `sha256sum -c` y comparación de datos aprobaron. GAP-011 se instaló en systemd; health respondió HTTP 200 y `scripts/systemd-smoke.sh` aprobó: usuario dedicado, deploy, historial, catálogo, ZIP rechazado, auth, rollback, restart, stop/start y persistencia de catálogo/release (`smoke-1796707154-17429`). PR #9 quedó fusionado mediante squash en `main` (`069221b`). Nunca apuntar una prueba temporal al directorio real del servicio.

### Criterios de aceptación verificados

1. Compilación, formato, Clippy y 48/48 pruebas confirmados en WSL2.
2. PR #9 listo para revisión; CI verde para HEAD `cca7bd6`: run `47993598816`.
3. `scripts/smoke.sh` y `scripts/security-smoke.sh` aprobados en WSL2 con directorio temporal aislado (`smoke-1796705836-16119`).
4. Importación legacy sobre copia aprobada: `imported_sites: 6`; seis proyectos activos y dos releases por proyecto; SHA-256 de releases/current sin diferencias; SQLite 0600 `paas:paas`.
5. Backup de datos, binario, unidad y token verificado (`/var/backups/local-paas-gap011.f0E0s2`); GAP-011 instalado mediante `scripts/install-systemd.sh`; health HTTP 200.
6. `sudo bash scripts/systemd-smoke.sh` aprobado (`smoke-1796707154-17429`): usuario dedicado, deploy/history/catalog, ZIP rechazado, auth, rollback, restart, stop/start y persistencia SQLite/release. Evidencia registrada en `docs/VALIDATION_LOG.md`.

GAP-011 está validado funcionalmente e integrado en `main` mediante PR #9. Antes de etiquetar v0.2.0 falta validar el dashboard contra la API real. GAP-013 permanece sin iniciar; no crear rama ni commits de esa etapa hasta nueva instrucción. Mantener API/gateway en loopback; no exponer este prototipo a Internet.

Consultar ROADMAP.md, GAPS.md y GAP-011.md antes de modificar el alcance.

## GAP-010 — systemd

GAP-010 ya está integrado en `main`. El servicio usa `/var/lib/local-paas/deployments` y `/etc/local-paas/api-token`; no migra automáticamente `/opt/local-paas/deployments`. Validación WSL2 aprobada con `sudo bash scripts/systemd-smoke.sh` (sitio `smoke-1796696501-16319`).


## Punto de parada — 2026-12-08

- GAP-011: validación funcional WSL2 completa e integrado en `main` por squash PR #9; commit `069221b`.
- CI del PR aprobada; CI post-merge registrada como run `47994795976`.
- GAP-013: NO INICIADO. No existe rama, commit ni implementación de esa etapa. Detener el trabajo aquí.


## Reanudación — integración del dashboard (PR #1)

Se retoma el prototipo existente en `feat/dashboard-prototype` sobre `main` con GAP-011 integrado. Catálogo real, metadatos, proxy local y pruebas de cliente. CI y validación de navegador WSL2 pendientes; PR permanece Draft. No instalar ni modificar systemd por esta etapa. GAP-013 como trabajo separado permanece sin iniciar, conforme al alcance acordado.


### WSL2 — dependencias del dashboard verificadas (2026-12-09)

Worktree independiente `~/projects/local-paas-dashboard-test`; preservar `apps/` del checkout original. Node 22.23.5/npm 10.9.9. Commit `83394b2` subido: React Router DOM 7.18.7, Vitest 5.1.2 y lockfile. Operador confirmó npm ci, typecheck, lint, 25/25, build y auditorías completa/producción con 0 vulnerabilidades. CI de dashboard aprobada para ese commit. Se configura npm ci y auditoría en CI y se alinea engines.node con Vitest. Pendiente validar proxy real y navegador contra systemd; no arrancar otro backend en 8080/8081. PR #1 sigue Draft; GAP-013 separado sin iniciar.


### Punto de control — validación real aprobada (2026-12-09)

Código probado: `f8fcd19`. CI Dashboard 48246536695 y Rust 48246536804 success. Proxy HTTP 8/8, navegador lectura 8/8, escritura 16/16, recuperación 6/6; persistencia tras restart verificada en `dashboard-smoke-1796800493` (current `3eecefad-c988-44c6-930d-79fdea2b90dc`, dos releases, metadatos y timestamps idénticos, gateway v1). Ocho sitios en catálogo tras prueba. Rollback requirió refrescar caché. Backend recuperado por operador; no reinstalar. Ver revisión y pendientes en FRONTEND_IMPLEMENTATION.md y VALIDATION_LOG.md: resultado incierto de mutaciones, PATCH concurrente, caché, timeout, UI paginada/vacía y preview. No declarar esas pruebas completas. PR Draft; no merge ni tag sin decisión explícita. GAP-013 separado no iniciado.
