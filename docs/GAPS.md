# GAPS — Registro de brechas

Fecha: 2026-12-07. Alcance: auditoría de v0.1 y primer lote de endurecimiento previo a v0.2.0.

Estados: PENDIENTE, IMPLEMENTADO / VALIDACIÓN PENDIENTE, CERRADO (evidencia registrada). Una revisión estática no sustituye pruebas ejecutadas.

| ID | Prioridad | Brecha | Estado | Criterio de cierre |
|---|---|---|---|---|
| GAP-001 | Alta | Autenticación después de extraer ZIP | IMPLEMENTADO / VALIDACIÓN PENDIENTE | Middleware previo a extracción; petición no autorizada sobredimensionada responde 401. |
| GAP-002 | Alta | Concurrencia de deploy/rollback/history y admisión ilimitada | IMPLEMENTADO / VALIDACIÓN PENDIENTE | Límite global de 4 peticiones admitidas; serialización en un proceso, 503 en saturación; probar concurrencia y desconexión. |
| GAP-003 | Media | Release huérfana al fallar activación | IMPLEMENTADO / VALIDACIÓN PENDIENTE | Limpiar release no publicada si falla rename del puntero; prueba de fallo inducido; recuperación tras caída queda en GAP-004. |
| GAP-004 | Alta | Sin fsync, recuperación ni exclusión multiproceso | PENDIENTE | Definir durabilidad, lock de proceso, recuperación de staging y releases tras reinicios, pruebas de fallo. |
| GAP-005 | Alta | Sin cuotas acumuladas, retención ni GC | PENDIENTE | Límites por sitio/host, reserva de disco y GC que preserve releases en uso. |
| GAP-006 | Alta | Cobertura ZIP y gateway insuficiente | PENDIENTE | Traversal, enlaces, duplicados, límites, CRC, HTTP, paths y cabeceras; pruebas de regresión y archivos grandes. |
| GAP-007 | Media | Monolito sin módulos, configuración ni logs estructurados | PENDIENTE | Separar dominio, storage, API, gateway y servidor; configuración TOML; tracing sin secretos. |
| GAP-008 | Media | Sin CI reproducible | PENDIENTE | Cargo locked, clippy, smoke y reinicio en CI; resultados registrados. |
| GAP-009 | Alta | Seguridad local y de red incompleta | PENDIENTE | Timeouts, comparación de token, Host/DNS rebinding, separación de orígenes/cookies, TLS, rate limits, permisos y threat model. |
| GAP-010 | Media | Sin servicio systemd y pruebas de recuperación | PENDIENTE | Unidad con usuario dedicado, secretos fuera del repositorio, arranque/parada/reinicio y smoke con datos persistentes. |
| GAP-011 | Media | Sin catálogo global ni metadatos | PENDIENTE | Contrato de API versionado, SQLite, migraciones y compatibilidad frontend. |

## Evidencia existente

- WSL2 Ubuntu 24.04.5: systemd running, Docker Engine operativo según docker version.
- v0.1: cargo check, cargo test (2/2), smoke deploy/history/rejected archive/auth/rollback reportados OK por el operador.
- Primer lote: cinco nuevas pruebas Rust incorporadas; no compiladas en el entorno de autoría.
- El límite de cuatro es provisional y limita solicitudes administrativas, no conexiones TCP, tiempo de petición ni almacenamiento total. Una única instancia debe poseer el directorio de datos.
- No exponer a Internet. El gateway aloja HTML/JS no confiable; no guardar secretos en dominios de apps ni otorgar privilegios a builds.

