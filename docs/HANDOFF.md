# HANDOFF — Continuidad del proyecto

## Contexto

Repositorio: AdrianY1997/local-pass, rama main. Nombre del producto provisional: Local PaaS. Objetivo: plataforma autohospedada estilo Netlify/Railway con núcleo Rust; WSL2 Ubuntu-PaaS ahora, Linux dedicado después.

- Código local: ~/projects/local-paas.
- Datos de desarrollo: /opt/local-paas/deployments (si se exporta PAAS_DATA_DIR).
- Token: /opt/local-paas/secrets/api-token (nunca publicar ni copiar al repo).
- API loopback 8080; gateway loopback 8081.
- Frontend: docs/FRONTEND_DESIGN.md, especialista externo. Mantener contratos v0.1 y coordinar cambios.
- Endurecimiento inicial validado por el operador: cargo check --locked OK, 7/7 pruebas, clippy OK y fmt ejecutado. Smoke del lote y reinicio todavía pendientes. No etiquetar v0.2.0.

## Estado actual

- PR #2 (hardening/zip-gateway-validation) fusionado en main; endurecimiento ZIP/gateway validado en CI y WSL2.
- PR #3 (hardening/crash-recovery-durability) fusionado en main; GAP-004 cerrado con alcance acotado. WSL2 confirmó flock, persistencia de current tras reinicio del proceso y gateway correcto; no se probó corte eléctrico.
- PR #4 (hardening/zip-streaming-duplicate-tests) fusionado en main, squash 5351b8dede1841b21971217906002a23b2b4a362; GAP-012 cerrado con alcance acotado. WSL2 27/27, fmt/check/Clippy/smoke y CI verdes.
- PR #5 (`hardening/storage-quotas-gc`) fusionado mediante squash `bd8965ce8385155f47dd088f05ea3e5af5d11cb4`; GAP-005 cerrado con alcance acotado. CI 36/36 y WSL2 36/36, fmt/check/Clippy, `/usage`, `/gc` y smoke aprobados.
- Valores iniciales: 512 MiB por sitio, 10 GiB global, 1 GiB de espacio libre reservado y hasta 5 releases retenidas por sitio. Son constantes del prototipo, no configuración de producción.
- PR #6 (GAP-010 systemd) integrado mediante squash `26dc31d370d6d189ce99f54a9474dedbc1bd0c7a`; CI y smoke WSL2 completo aprobados: usuario dedicado, restart, stop/start y persistencia.
- PR #7 (GAP-009) validado en CI (39/39) y WSL2: Host/Origin/Bearer smoke, deploy/history/rejected archive/rollback/gateway y systemd dedicado con restart/stop/start/persistencia. Cierre acotado: no se probó manualmente slow-upload ni timeout TCP/header; TLS queda diferido hasta ingress.
- GAP-007 en progreso en PR #8 (`refactor/gap-007-modules-config-tracing`): módulos `config.rs`, `security.rs`, `archive.rs`, `storage.rs`, `api.rs`, `gateway.rs` y `observability.rs` extraídos; `main.rs` queda como bootstrap/estado compartido más pruebas. `observability.rs` instala subscriber JSON de `tracing` para lifecycle, deploy, rollback, GC y errores de storage; no registrar tokens, credenciales ni cuerpos. CI [run 47979024705](https://github.com/AdrianY1997/local-pass/actions/runs/47979024705) verde: fmt/check, 40/40, Clippy `-D warnings`, build, systemd unit y smoke deploy/security. No se ha repetido aún la validación manual WSL2 sobre el refactor completo. PR sigue draft hasta esa validación.
- Después de GAP-007: GAP-011 (catálogo/SQLite).

## Validar en WSL2

Para validar GAP-007 antes de fusionar PR #8, detener cualquier instancia que ocupe los puertos 8080/8081. En WSL2:

```bash
cd ~/projects/local-paas
git fetch origin
git switch refactor/gap-007-modules-config-tracing
git pull --ff-only origin refactor/gap-007-modules-config-tracing
cargo fmt --all -- --check
cargo check --locked
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo build --locked
```

Para el smoke manual sin tocar los datos persistentes del servicio, exportar un token temporal y un directorio temporal:

```bash
export PAAS_TOKEN="$(openssl rand -hex 32)"
export PAAS_DATA_DIR="$(mktemp -d)"
printf 'export PAAS_TOKEN=%q\nexport PAAS_DATA_DIR=%q\n' "$PAAS_TOKEN" "$PAAS_DATA_DIR" > /tmp/local-paas-gap007.env
./target/debug/local-paas
```

En otra terminal del mismo WSL2:

```bash
source /tmp/local-paas-gap007.env
cd ~/projects/local-paas
bash scripts/smoke.sh
bash scripts/security-smoke.sh
```

Detener el binario con SIGTERM/Ctrl+C y revisar que aparezcan eventos JSON `process.started`, `storage.recovery.completed`, `server.listeners.bound`, `deployment.completed` y `process.stopped`. Al terminar, eliminar el directorio temporal y `/tmp/local-paas-gap007.env`. No copiar tokens a logs ni compartirlos. No instalar aún esta rama sobre systemd hasta completar el smoke manual.

## Próximo lote

1. Completar validación manual WSL2 de GAP-007 y revisar los eventos JSON.
2. GAP-011: catálogo SQLite, migraciones y contrato frontend.
3. Más adelante: TLS, dominios e ingress; antes de ello, completar pruebas manuales de slow-upload y timeouts TCP/header.

Consultar ROADMAP.md y GAPS.md antes de modificar el alcance.


## GAP-010 — systemd

GAP-010 ya está integrado en `main`. El servicio usa `/var/lib/local-paas/deployments` y `/etc/local-paas/api-token`; no migra automáticamente `/opt/local-paas/deployments`. Validación WSL2 aprobada con `sudo bash scripts/systemd-smoke.sh` (sitio `smoke-1796696501-16319`).
