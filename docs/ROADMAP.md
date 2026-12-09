# Hoja de ruta y decisiones iniciales

Objetivo: PaaS propia, con núcleo en Rust, primero en WSL2 y después Linux dedicado. No construir un hipervisor ni un motor de contenedores desde cero.

| Fase | Alcance | Criterio de cierre |
| --- | --- | --- |
| 0 | Hosting estático, API local, artefactos, rollback | `cargo test` y smoke test correctos en WSL2; persistencia tras reinicio |
| 1 | SQLite/SQLx, migraciones, proyectos, estados, CLI Clap y panel básico | Metadatos persistentes, logs, CLI y UI usan la misma API |
| 2 | GitHub App, webhooks HMAC, cola durable y builds aislados | Un push produce una versión; un build fallido conserva la anterior |
| 3 | Runtime Docker/Podman (Bollard), health checks, gateway dinámico | Despliegue de backend y frontend; rollback de imagen; límites de CPU/RAM |
| 4 | Dominios, TLS, previews, secretos, backups y monitorización | Instalación reproducible en servidor, restauración probada, rutas y certificados correctos |
| 5 | Equipos, RBAC, cuotas, agentes de nodo, programación multi-host | Aislamiento verificado, autenticación y autorización por proyecto, scheduling y auditoría |

## Decisiones

- Rust + Axum + Tokio para API. Módulos primero; separar procesos al necesitar fronteras de confianza.
- SQLite inicial; PostgreSQL si concurrencia/operación multinodo lo justifican. En 0.1 solo filesystem para validar el flujo.
- Usar BuildKit y Docker/Podman para ejecución de aplicaciones, no ejecutar comandos de repositorios directamente en el host. Workers aislados, sin socket Docker en builds, sin montaje del host ni secretos de producción en PR no confiables. El acceso al daemon equivale a privilegios elevados según su configuración.
- Gateway estático con tower-http; evaluar Pingora o proxy maduro para tráfico dinámico y TLS. Caddy/ACME puede ser una integración de transición; no diseñar TLS propio.
- Guardar artefactos e imágenes como versiones inmutables; desplegar antes de mover tráfico, comprobar health checks y conservar una versión anterior.
- WSL2 es entorno de desarrollo, no servicio 24/7. Para producción considerar conectividad (CGNAT, IP pública o túnel), DNS, firewall, discos, energía, actualizaciones y recuperación.

## Pendientes inmediatos

- Validado en WSL2 y GitHub Actions: 17/17 pruebas, formato, check, Clippy, smoke de despliegue/historial/rechazo/auth/rollback y Host del gateway. Evidencia en `docs/VALIDATION_LOG.md`.
- GAP-004 cerrado con alcance acotado e integrado en `main`: CI 22/22; WSL2 confirmó `flock`, reinicio conservando `current` y gateway. No hay prueba de corte eléctrico.
- GAP-012: cerrado con alcance acotado e integrado en `main` mediante PR #4; CI y WSL2 27/27, streaming 3 MiB, duplicados, límites, rechazo y limpieza.
- GAP-005: cerrado con alcance acotado e integrado en `main` mediante PR #5; CI y WSL2 36/36, fmt/check/Clippy, `/usage`, `/gc` y smoke aprobados.
- GAP-010: CERRADO e integrado en `main` mediante PR #6 (squash `26dc31d`); CI y prueba real WSL2 confirmaron usuario dedicado, instalación, restart/stop/start y persistencia de releases.
- GAP-009: CERRADO CON ALCANCE ACOTADO e integrado en `main` mediante PR #7; CI 39/39 y smoke de seguridad, deploy y systemd validados en WSL2. TLS y controles de ingress quedan para fase de dominios.
- GAP-007 cerrado con alcance acotado: PR #8 separa configuración, seguridad, ZIP, storage/GC, API, gateway y observabilidad en módulos. `observability.rs` instala un subscriber `tracing` JSON para lifecycle/deploy/rollback/GC/storage, sin secretos. CI 40/40 y validación WSL2 completa, incluido systemd restart/stop/start y persistencia.
- GAP-011: validación funcional completa en WSL2 e integrado en `main` mediante squash PR #9, commit `069221b`. fmt/check, 48/48 tests, Clippy, build release, smoke HTTP/seguridad, reconciliación legacy 6/6 con SHA-256 intacto, backup verificable, instalación systemd y `systemd-smoke.sh` aprobados. Persistencia de SQLite y release confirmada tras restart y stop/start. CI pre-merge [run 47994373189](https://github.com/AdrianY1997/local-pass/actions/runs/47994373189) verde; CI post-merge [run 47994795976](https://github.com/AdrianY1997/local-pass/actions/runs/47994795976). Mantener loopback.
- GAP-013: NO INICIADO por decisión del operador. No crear rama, commits ni implementación hasta nueva instrucción.
- No publicar este prototipo en Internet.

## Seguimiento

Consultar [GAPS.md](GAPS.md) para los identificadores y criterios de cierre, [HANDOFF.md](HANDOFF.md) para reanudar, y [FRONTEND_DESIGN.md](FRONTEND_DESIGN.md) para el contrato de diseño. La próxima versión sigue siendo v0.2.0; no etiquetar una release hasta verificar sus criterios.

- Integración del MVP dashboard en PR #1: en curso sobre el catálogo GAP-011; compilación y 25/25 tests WSL2 aprobados, npm ci reproducible y 0 vulnerabilidades reportadas; CI reproducible verde, proxy 8/8, lectura 8/8, escritura 16/16, recuperación 6/6 y persistencia real aprobadas. Revisión final identifica pendientes de robustez de mutaciones/PATCH concurrentes, caché y casos de prueba no ejercitados; consultar FRONTEND_IMPLEMENTATION.md. PR Draft. No etiquetar v0.2.0 todavía.
