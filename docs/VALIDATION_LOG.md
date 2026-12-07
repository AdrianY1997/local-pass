# Registro de validación

Registro de evidencias confirmadas por el operador y GitHub Actions. No sustituye los criterios pendientes de `docs/GAPS.md`.

## 2026-12-07 — Base v0.1 y endurecimiento inicial

### Ubuntu-PaaS / WSL2

- `cargo fmt --all`: ejecutado.
- `cargo check --locked`: correcto.
- `cargo test --locked`: 7/7 pruebas correctas.
- `cargo clippy --locked --all-targets --all-features`: correcto.
- `scripts/smoke.sh`: correcto; identificador `smoke-1796685555-22173`.
- Reinicio del proceso Rust conservando `PAAS_DATA_DIR=/opt/local-paas/deployments`: correcto.
- Después del reinicio, el historial conserva dos releases y el mismo puntero activo `4d0c08e8-daeb-42f9-987e-698c5d062cd6`; el gateway responde HTTP 200 y sirve `<h1>version-1</h1>`.

Esta prueba valida reinicio del proceso, no reinicio de WSL/host ni corte eléctrico. No demuestra fsync, recuperación ante crash ni exclusión multiproceso.

### GitHub Actions — backend

- Commit `97557d4c91c478158d6c9fb313f89971c6bd0ed2`, workflow `Rust CI`: verde.
- Pasos confirmados: formato, check, tests, Clippy, build y smoke HTTP.

### GitHub Actions — frontend

- PR [#1](https://github.com/AdrianY1997/local-pass/pull/1), rama `feat/dashboard-prototype`: CI aprobada en el último commit observado.
- La integración manual contra el backend WSL2 sigue pendiente; PR permanece en borrador.

### Siguiente lote — ZIP y gateway

- PR [#2](https://github.com/AdrianY1997/local-pass/pull/2), rama `hardening/zip-gateway-validation`.
- Añade 10 pruebas y endurecimiento del parser Host / lectura ZIP.
- GitHub Actions en PR #2: formato, check, 17/17 tests, Clippy, build y smoke HTTP aprobados.
- Validación local WSL2 de la rama de hardening pendiente; mantener PR #2 en borrador hasta recibir evidencia.
