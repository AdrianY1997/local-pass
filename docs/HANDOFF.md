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
- PR #5 (hardening/storage-quotas-gc) abierto como borrador. Implementa cuotas, reserva de disco, retención y GC; CI run 47962041440 verde, 36/36 tests, fmt/check/Clippy/build/smoke. WSL2 pendiente. No fusionar hasta validación manual y revisión de la semántica de GC.
- Valores iniciales: 512 MiB por sitio, 10 GiB global, 1 GiB de espacio libre reservado y hasta 5 releases retenidas por sitio. Son constantes del prototipo, no configuración de producción.
- Próxima brecha después de GAP-005: GAP-010 (systemd), GAP-009 (seguridad de red), GAP-007 (modularización/configuración/tracing) y GAP-011 (catálogo/SQLite).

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

1. GAP-005: completar validación WSL2, revisar GC y fusionar PR #5.
2. GAP-010: unidad systemd con usuario dedicado y arranque/parada/reinicio.
3. GAP-009: threat model, timeouts, secretos y seguridad de red.
4. GAP-007: modularización/configuración/tracing.
5. GAP-011: catálogo SQLite, migraciones y contrato frontend.

Consultar ROADMAP.md y GAPS.md antes de modificar el alcance.
