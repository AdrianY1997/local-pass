# GAPS — Registro de brechas

Fecha: 2026-12-07. Alcance: auditoría de v0.1, endurecimiento inicial y preparación de CI previo a v0.2.0.

Estados: PENDIENTE, IMPLEMENTADO / VALIDACIÓN PENDIENTE, CERRADO (evidencia registrada), CERRADO CON ALCANCE ACOTADO. Una revisión estática no sustituye pruebas ejecutadas.

| ID | Prioridad | Brecha | Estado | Criterio de cierre |
|---|---|---|---|---|
| GAP-001 | Alta | Autenticación después de extraer ZIP | CERRADO (pruebas locales) | Middleware previo a extracción; prueba con cuerpo sobredimensionado sin token devuelve 401 y no crea sitio. |
| GAP-002 | Alta | Concurrencia de deploy/rollback/history y admisión ilimitada | CERRADO CON ALCANCE ACOTADO | Límite global de 4 solicitudes administrativas; mutex de almacenamiento por proceso; pruebas de saturación y dos deploys concurrentes. La cancelación/desconexión robusta y exclusión multiproceso quedan en GAP-004. |
| GAP-003 | Media | Release huérfana al fallar activación | CERRADO (prueba local) | Si falla el reemplazo del puntero, se elimina la release no publicada; prueba de fallo inducido satisfactoria. Recuperación tras caída queda en GAP-004. |
| GAP-004 | Alta | Sin fsync, recuperación ni exclusión multiproceso | IMPLEMENTADO / VALIDACIÓN PENDIENTE | `flock` exclusivo por directorio de datos; fsync de archivos, árbol de directorios, renombres de release y puntero; recuperación al arrancar de staging/punteros temporales; puntero activo validado y fail-closed sin fallback arbitrario. CI 22/22 y smoke WSL2 aprobados. Falta probar bloqueo entre dos procesos y comparar `current` antes/después de un reinicio real del proceso; no equivale a corte eléctrico real. |
| GAP-005 | Alta | Sin cuotas acumuladas, retención ni GC | PENDIENTE | Límites por sitio/host, reserva de disco y GC que preserve releases en uso. |
| GAP-006 | Alta | Cobertura de seguridad ZIP y gateway | CERRADO CON ALCANCE ACOTADO | Regresiones para ZIP malformado, traversal, symlink, archivos especiales, colisión archivo/directorio, CRC, límites, Host y gateway; CI y WSL2 validados. Estrés de archivos grandes y semántica de nombres duplicados quedan en GAP-012. |
| GAP-007 | Media | Monolito sin módulos, configuración ni logs estructurados | PENDIENTE | Separar dominio, storage, API, gateway y servidor; configuración TOML; tracing sin secretos. |
| GAP-008 | Media | Sin CI reproducible | CERRADO (GitHub Actions + WSL2) | Workflow Cargo fmt/check/test/clippy/build y smoke HTTP verde; validación manual del lote ZIP/gateway en WSL2 con 17/17 pruebas, Clippy sin warnings y smoke correcto. Reinicio y persistencia tras caída quedan en GAP-004/010. |
| GAP-009 | Alta | Seguridad local y de red incompleta | PENDIENTE | Timeouts, comparación de token, Host/DNS rebinding, separación de orígenes/cookies, TLS, rate limits, permisos y threat model. |
| GAP-010 | Media | Sin servicio systemd y pruebas de recuperación | PENDIENTE | Unidad con usuario dedicado, secretos fuera del repositorio, arranque/parada/reinicio y smoke con datos persistentes. |
| GAP-011 | Media | Sin catálogo global ni metadatos | PENDIENTE | Contrato de API versionado, SQLite, migraciones y compatibilidad frontend. |
| GAP-012 | Media | Falta prueba de carga ZIP y semántica de entradas duplicadas | PENDIENTE | Añadir regresión de extracción por streaming con payload superior al buffer y un archivo representativo multi-MiB; verificar límites efectivos, limpieza tras error y comportamiento de la versión de `zip` ante nombres duplicados. No elevar límites de producción sin medir memoria/tiempo. |

## Evidencia existente

- WSL2 Ubuntu 24.04.5: systemd running, Docker Engine operativo según docker version.
- v0.1: cargo check, cargo test (2/2), smoke deploy/history/rejected archive/auth/rollback reportados OK por el operador.
- Primer lote validado por el operador en Ubuntu-PaaS: cargo check --locked OK, cargo test --locked 7/7, Clippy OK y smoke HTTP OK; también se verificó reinicio del proceso conservando los datos.
- Endurecimiento ZIP/gateway, PR #2: integrado en `main`; GitHub Actions verde y operador confirmó en WSL2 17/17 pruebas, Clippy con `-D warnings`, smoke y Host incorrecto rechazado. GAP-012 sigue pendiente.
- GAP-004: implementación en rama `hardening/crash-recovery-durability`; GitHub Actions verde con 22/22 tests, fmt/check/Clippy/build/smoke. WSL2: arranque/recovery log y smoke aprobados (`smoke-1796689475-5614`), gateway sirve `version-1`. Bloqueo real entre procesos y persistencia a través de un reinicio posterior al deploy siguen pendientes; el BEFORE/AFTER informado no incluyó reinicio intermedio.
- El límite de cuatro es provisional y limita solicitudes administrativas, no conexiones TCP, tiempo de petición ni almacenamiento total. Una única instancia debe poseer el directorio de datos.
- No exponer a Internet. El gateway aloja HTML/JS no confiable; no guardar secretos en dominios de apps ni otorgar privilegios a builds.

