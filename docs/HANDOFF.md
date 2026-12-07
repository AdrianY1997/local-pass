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

Primer lote aborda GAP-001 a GAP-003: middleware de auth/admisión, mutex de storage en proceso, cleanup de release no activada. El operador confirmó 7/7 tests y check/clippy/fmt. Añade cabecera nosniff. Workflow CI en `.github/workflows/ci.yml`; esperar su primera ejecución. No se han añadido dependencias ni modificado Cargo.lock, puertos, rutas ni JSON.

## Validar en WSL2

Detener el cargo run anterior con Ctrl+C antes de probar una nueva versión. En el repositorio:

```bash
git pull --ff-only origin main
cargo fmt --all
cargo check --locked
cargo test --locked
cargo clippy --locked --all-targets --all-features
export PAAS_TOKEN="$(cat /opt/local-paas/secrets/api-token)"
export PAAS_DATA_DIR=/opt/local-paas/deployments
cargo run --locked
```

Otra terminal: exportar el mismo token, ejecutar `bash scripts/smoke.sh`. Después detener el servidor con Ctrl+C, volver a arrancarlo con el mismo `PAAS_DATA_DIR`, y comprobar que el sitio de prueba sigue sirviendo y que GET history conserva el current. Reportar resultados sin tokens. Cargo fmt puede generar un diff; revisarlo antes de commit.

## Próximo lote

1. Ejecutar smoke y prueba manual de reinicio/persistencia en WSL2; revisar primera ejecución de GitHub Actions.
2. GAP-006: ampliar pruebas de ZIP/gateway (symlink, duplicados, tamaño, CRC, path, cabeceras).
3. GAP-004/010: fsync, recuperación de staging, lock de proceso y servicio systemd.
4. GAP-009: threat model, validación Host, límites de tiempo, secretos y seguridad de red.
5. GAP-007: modularización/configuración/tracing; después GAP-011 SQLite y contrato frontend.

Consultar ROADMAP.md y GAPS.md antes de modificar el alcance.
