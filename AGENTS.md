# AGENTS.md

- Objetivo y estado: leer docs/HANDOFF.md, docs/ROADMAP.md y docs/GAPS.md antes de trabajar. Para frontend leer docs/FRONTEND_DESIGN.md.
- Mantener backend Rust, compatible con Linux/WSL2, y API v0.1 hasta acordar cambios. Frontend React/TS en apps/dashboard/; mantenerlo desacoplado y no cambiar contratos Rust sin coordinación.
- Para frontend, leer docs/FRONTEND_DESIGN.md y docs/FRONTEND_IMPLEMENTATION.md; validar con npm run typecheck, npm run lint, npm test y npm run build desde apps/dashboard/.
- Trabajar con cambios pequeños; documentar decisión, GAP asociado, pruebas ejecutadas y bloqueos. No marcar pruebas como ejecutadas sin evidencia.
- Ejecutar cargo fmt, cargo check --locked, cargo test --locked, cargo clippy y smoke cuando corresponda. No actualizar Cargo.lock sin motivo.
- Nunca guardar tokens, datos de despliegues, credenciales ni logs sensibles en Git. No exponer el prototipo fuera de loopback. No ejecutar builds de terceros directamente en el host ni proporcionarles el socket Docker.
- No borrar datos o versiones del operador. Mantener rollback, contratos HTTP y compatibilidad de almacenamiento; documentar migraciones.
- Mantener HANDOFF y GAPS actualizados; no publicar etiquetas de versión sin criterios verificados.
