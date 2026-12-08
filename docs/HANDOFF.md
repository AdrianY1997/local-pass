# HANDOFF — Continuidad del proyecto

## Contexto

Repositorio: AdrianY1997/local-pass, rama main. Nombre del producto provisional: Local PaaS. Objetivo: plataforma autohospedada estilo Netlify/Railway con núcleo Rust; WSL2 Ubuntu-PaaS ahora, Linux dedicado después.

- Código local: ~/projects/local-paas.
- Datos de desarrollo: /opt/local-paas/deployments (si se exporta PAAS_DATA_DIR).
- Token: /opt/local-paas/secrets/api-token (nunca publicar ni copiar al repo).
- API loopback 8080; gateway loopback 8081.
- Frontend: docs/FRONTEND_DESIGN.md, especialista externo. Mantener contratos v0.1 y coordinar cambios.
- Base de endurecimiento y GAP-007 validados por el operador en WSL2; ver `docs/VALIDATION_LOG.md`. GAP-011 está en desarrollo. No etiquetar v0.2.0 hasta cerrar sus criterios y validar el dashboard contra la API real.

## Estado actual

- PR #2 (hardening/zip-gateway-validation) fusionado en main; endurecimiento ZIP/gateway validado en CI y WSL2.
- PR #3 (hardening/crash-recovery-durability) fusionado en main; GAP-004 cerrado con alcance acotado. WSL2 confirmó flock, persistencia de current tras reinicio del proceso y gateway correcto; no se probó corte eléctrico.
- PR #4 (hardening/zip-streaming-duplicate-tests) fusionado en main, squash 5351b8dede1841b21971217906002a23b2b4a362; GAP-012 cerrado con alcance acotado. WSL2 27/27, fmt/check/Clippy/smoke y CI verdes.
- PR #5 (`hardening/storage-quotas-gc`) fusionado mediante squash `bd8965ce8385155f47dd088f05ea3e5af5d11cb4`; GAP-005 cerrado con alcance acotado. CI 36/36 y WSL2 36/36, fmt/check/Clippy, `/usage`, `/gc` y smoke aprobados.
- Valores iniciales: 512 MiB por sitio, 10 GiB global, 1 GiB de espacio libre reservado y hasta 5 releases retenidas por sitio. Son constantes del prototipo, no configuración de producción.
- PR #6 (GAP-010 systemd) integrado mediante squash `26dc31d370d6d189ce99f54a9474dedbc1bd0c7a`; CI y smoke WSL2 completo aprobados: usuario dedicado, restart, stop/start y persistencia.
- PR #7 (GAP-009) validado en CI (39/39) y WSL2: Host/Origin/Bearer smoke, deploy/history/rejected archive/rollback/gateway y systemd dedicado con restart/stop/start/persistencia. Cierre acotado: no se probó manualmente slow-upload ni timeout TCP/header; TLS queda diferido hasta ingress.
- GAP-007 completado con alcance acotado en PR #8 (`refactor/gap-007-modules-config-tracing`): módulos `config.rs`, `security.rs`, `archive.rs`, `storage.rs`, `api.rs`, `gateway.rs` y `observability.rs` extraídos; `main.rs` queda como bootstrap/estado compartido más pruebas. CI 40/40 y validación WSL2 completa, incluida observabilidad JSON, GC, apagado graceful, recuperación y `systemd-smoke.sh` con usuario dedicado, restart, stop/start y persistencia. Evidencia: `smoke-1796702678-441`. PR #8 integrado mediante squash en main: `b3f2b7ddff9a169fc42ab267976efc1a19ad132c`.
- GAP-011 en progreso en `feat/gap-011-sqlite-catalog`: módulo `catalog.rs`, migración `migrations/0001_create_projects.sql`, SQLite/SQLx en `PAAS_DATA_DIR/catalog.sqlite3`, reconciliación de sitios legacy y rutas autenticadas `/api/v1/projects`. Se añadieron pruebas de migración, reconciliación, symlink, metadatos, cursor y API. Pendiente regenerar Cargo.lock localmente, compilar, corregir lo que revele CI y validar WSL2/systemd.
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

### Bloqueo inmediato: Cargo.lock

La rama añade SQLx, por lo que `Cargo.lock` debe regenerarse con Cargo antes de que CI pueda validar `--locked`. En WSL2, desde `~/projects/local-paas`:

```bash
git fetch origin
git switch feat/gap-011-sqlite-catalog
git pull --ff-only origin feat/gap-011-sqlite-catalog

cargo fmt --all
cargo check
cargo fmt --all -- --check
cargo check --locked
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo build --locked
```

El primer `cargo check` debe actualizar `Cargo.lock`. Comprueba que solo contiene la resolución de dependencias esperada:

```bash
git status --short
git diff -- Cargo.lock
```

Después guarda y sube el lockfile:

```bash
git add Cargo.lock
git add -u
git commit -m "build: lock SQLx SQLite dependencies"
git push -u origin feat/gap-011-sqlite-catalog
```

No instalar esta rama sobre systemd todavía. Primero deben pasar CI, las pruebas locales y una revisión del diff. Para la validación final se usará un directorio temporal y después el directorio persistente del servicio, con copia de seguridad antes de cualquier cambio de datos.

### Criterios pendientes

1. Confirmar compilación y 48 pruebas esperadas (40 existentes + 8 nuevas).
2. Corregir cualquier fallo de API/SQLx/Clippy.
3. Confirmar CI verde con `--locked`.
4. Probar importación de sitios existentes y reinicio conservando SQLite y releases.
5. Ejecutar `scripts/smoke.sh`, `scripts/security-smoke.sh` y `scripts/systemd-smoke.sh`.
6. Actualizar `docs/VALIDATION_LOG.md` y cerrar GAP-011 con alcance acotado.

No etiquetar v0.2.0 hasta completar los criterios de aceptación. Mantener API/gateway en loopback; no exponer este prototipo a Internet.

Consultar ROADMAP.md, GAPS.md y GAP-011.md antes de modificar el alcance.

## GAP-010 — systemd

GAP-010 ya está integrado en `main`. El servicio usa `/var/lib/local-paas/deployments` y `/etc/local-paas/api-token`; no migra automáticamente `/opt/local-paas/deployments`. Validación WSL2 aprobada con `sudo bash scripts/systemd-smoke.sh` (sitio `smoke-1796696501-16319`).
