# HANDOFF — Continuidad del proyecto

## Contexto

Repositorio: AdrianY1997/local-pass, rama main. Nombre del producto provisional: Local PaaS. Objetivo: plataforma autohospedada estilo Netlify/Railway con núcleo Rust; WSL2 Ubuntu-PaaS ahora, Linux dedicado después.

- Código local: ~/projects/local-paas.
- Datos de desarrollo: /opt/local-paas/deployments (si se exporta PAAS_DATA_DIR).
- Token: /opt/local-paas/secrets/api-token (nunca publicar ni copiar al repo).
- API loopback 8080; gateway loopback 8081.
- Frontend: docs/FRONTEND_DESIGN.md, especialista externo. Mantener contratos v0.1 y coordinar cambios.
- v0.1 validada por el operador; nueva modificación aún no validada. No etiquetar v0.2.0.

## Estado actual

Primer lote aborda GAP-001 a GAP-003: middleware de auth/admisión, mutex de storage en proceso, cleanup de release no activada. Añade pruebas y cabecera nosniff del gateway. No se han añadido dependencias ni modificado Cargo.lock, puertos, rutas ni JSON.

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

Otra terminal: exportar el mismo token, ejecutar bash scripts/smoke.sh. Reiniciar servidor conservando PAAS_DATA_DIR y verificar historial y URL del sitio de prueba. Reportar resultados sin tokens. Cargo fmt puede generar un diff; revisarlo antes de commit.

## Próximo lote

1. Registrar evidencia de pruebas y corregir fallos.
2. GAP-006: ampliar pruebas de ZIP/gateway y reinicios.
3. GAP-008: CI; después GAP-007: modularización/configuración/logs.
4. Completar GAP-004/009/010 antes de automatizar despliegues.
5. GAP-011: catálogo SQLite y contrato frontend, sin mezclar cambios de UI.

Consultar ROADMAP.md y GAPS.md antes de modificar el alcance.
