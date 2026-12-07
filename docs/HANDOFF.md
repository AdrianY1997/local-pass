# HANDOFF — Continuidad del proyecto

## Contexto

Repositorio: AdrianY1997/local-pass, rama main. Nombre del producto provisional: Local PaaS. Objetivo: plataforma autohospedada estilo Netlify/Railway con núcleo Rust; WSL2 Ubuntu-PaaS ahora, Linux dedicado después.

- Código local: ~/projects/local-paas.
- Datos de desarrollo: /opt/local-paas/deployments (si se exporta PAAS_DATA_DIR).
- Token: /opt/local-paas/secrets/api-token (nunca publicar ni copiar al repo).
- API loopback 8080; gateway loopback 8081.
- Diseño frontend: docs/FRONTEND_DESIGN.md. Prototipo React/TS en apps/dashboard/, rama feat/dashboard-prototype; no modificar contratos v0.1 ni Rust sin coordinación.
- Endurecimiento inicial validado por el operador: cargo check --locked OK, 7/7 pruebas, clippy OK y fmt ejecutado. GitHub Actions en el commit 97557d4 pasó fmt/check/test/clippy/build y smoke. La prueba manual de reinicio/persistencia con PAAS_DATA_DIR sigue pendiente. No etiquetar v0.2.0.

## Estado actual

Primer lote aborda GAP-001 a GAP-003: middleware de auth/admisión, mutex de storage en proceso, cleanup de release no activada. El operador confirmó 7/7 tests y check/clippy/fmt. Añade cabecera nosniff. Workflow Rust CI en `.github/workflows/ci.yml`; la primera ejecución del commit 2560ce5 falló en formato, corregido por el commit 97557d4. La ejecución 47943181328 pasó fmt/check/test/clippy/build y smoke. No se modificaron Cargo.lock, puertos, rutas ni JSON.

Prototipo de dashboard en `feat/dashboard-prototype`: React/TS/Vite en apps/dashboard, con conexión v0.1, historial, ZIP, rollback, estados de error y pantallas futuras etiquetadas. Añade CI frontend en `.github/workflows/dashboard.yml`. El CI de dashboard pasó en el commit inicial 2d5104f y en el ajuste a4a6d35 (typecheck/lint/tests/build). Rust CI también pasó en el PR. Pruebas manuales WSL2 pendientes; no se ha fusionado a main.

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

1. Corregir formato Rust y conseguir CI verde; ejecutar smoke y prueba manual de reinicio/persistencia en WSL2.
2. Validar el dashboard en su rama: npm install, typecheck, lint, tests, build y pruebas manuales contra API real.
3. GAP-006: ampliar pruebas de ZIP/gateway (symlink, duplicados, tamaño, CRC, path, cabeceras).
4. GAP-004/010: fsync, recuperación de staging, lock de proceso y servicio systemd.
5. GAP-009: threat model, validación Host, límites de tiempo, secretos y seguridad de red.
6. GAP-007: modularización/configuración/tracing; después GAP-011 SQLite y contrato frontend.

Consultar ROADMAP.md y GAPS.md antes de modificar el alcance.
