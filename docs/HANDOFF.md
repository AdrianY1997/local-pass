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

- PR #2 (`hardening/zip-gateway-validation`) fusionado en `main` mediante squash, commit `fca0b8a`. Endurecimiento ZIP/gateway validado por GitHub Actions y el operador en WSL2: 17/17 tests, fmt, check, Clippy con `-D warnings`, smoke y rechazo de Host con puerto inesperado.
- GAP-004 en desarrollo en `hardening/crash-recovery-durability`: `flock` por directorio de datos, fsync ordenado, validación del puntero activo y limpieza fail-closed de staging/punteros temporales. Añade `libc` como dependencia directa ya presente en el lockfile. GitHub Actions verde (22/22 tests, fmt/check/Clippy/build/smoke); PR #3 sigue en borrador hasta validar WSL2.
- No se ha fusionado GAP-004; WSL2 pendiente. GAP-012 (ZIP grandes y nombres duplicados), GAP-010 (systemd) y el resto de brechas siguen abiertos.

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

1. Validar `hardening/crash-recovery-durability` en CI y WSL2: fmt, check, tests, Clippy, smoke, segundo proceso rechazado y reinicio conservando el `current`.
2. Si todo pasa, integrar GAP-004 y actualizar `GAPS.md`/`VALIDATION_LOG.md`.
3. GAP-012: prueba de ZIP multi-MiB y semántica de entradas duplicadas.
4. GAP-010: unidad systemd con usuario dedicado y arranque/parada/reinicio.
5. GAP-009: threat model, timeouts, secretos y seguridad de red.
6. GAP-007: modularización/configuración/tracing; después GAP-011 SQLite y contrato frontend.

Consultar ROADMAP.md y GAPS.md antes de modificar el alcance.
