# GAPS — Registro de brechas

Fecha: 2026-12-07. Alcance: auditoría de v0.1, endurecimiento inicial y preparación de CI previo a v0.2.0.

Estados: PENDIENTE, IMPLEMENTADO / VALIDACIÓN PENDIENTE, CERRADO (evidencia registrada), CERRADO CON ALCANCE ACOTADO. Una revisión estática no sustituye pruebas ejecutadas.

| ID | Prioridad | Brecha | Estado | Criterio de cierre |
|---|---|---|---|---|
| GAP-001 | Alta | Autenticación después de extraer ZIP | CERRADO (pruebas locales) | Middleware previo a extracción; prueba con cuerpo sobredimensionado sin token devuelve 401 y no crea sitio. |
| GAP-002 | Alta | Concurrencia de deploy/rollback/history y admisión ilimitada | CERRADO CON ALCANCE ACOTADO | Límite global de 4 solicitudes administrativas; mutex de almacenamiento por proceso; pruebas de saturación y dos deploys concurrentes. La cancelación/desconexión robusta y exclusión multiproceso quedan en GAP-004. |
| GAP-003 | Media | Release huérfana al fallar activación | CERRADO (prueba local) | Si falla el reemplazo del puntero, se elimina la release no publicada; prueba de fallo inducido satisfactoria. Recuperación tras caída queda en GAP-004. |
| GAP-004 | Alta | Sin fsync, recuperación ni exclusión multiproceso | CERRADO CON ALCANCE ACOTADO | `flock` exclusivo por directorio de datos; fsync de archivos, árbol de directorios, renombres de release y puntero; recuperación al arrancar de staging/punteros temporales; puntero activo validado y fail-closed sin fallback arbitrario. CI 22/22 y validación WSL2: smoke, segunda instancia rechazada, mismo `current` tras reinicio y gateway correcto. No incluye prueba de corte eléctrico ni fallo físico del almacenamiento. |
| GAP-005 | Alta | Sin cuotas acumuladas, retención ni GC | PENDIENTE | Límites por sitio/host, reserva de disco y GC que preserve releases en uso. |
| GAP-006 | Alta | Cobertura de seguridad ZIP y gateway | CERRADO CON ALCANCE ACOTADO | Regresiones para ZIP malformado, traversal, symlink, archivos especiales, colisión archivo/directorio, CRC, límites, Host y gateway; CI y WSL2 validados. Estrés de archivos grandes y semántica de nombres duplicados cubiertos en GAP-012 (PR #4 validado; pendiente de merge). |
| GAP-007 | Media | Monolito sin módulos, configuración ni logs estructurados | PENDIENTE | Separar dominio, storage, API, gateway y servidor; configuración TOML; tracing sin secretos. |
| GAP-008 | Media | Sin CI reproducible | CERRADO (GitHub Actions + WSL2) | Workflow Cargo fmt/check/test/clippy/build y smoke HTTP verde; validación manual del lote ZIP/gateway en WSL2 con 17/17 pruebas, Clippy sin warnings y smoke correcto. Reinicio y persistencia tras caída quedan en GAP-004/010. |
| GAP-009 | Alta | Seguridad local y de red incompleta | PENDIENTE | Timeouts, comparación de token, Host/DNS rebinding, separación de orígenes/cookies, TLS, rate limits, permisos y threat model. |
| GAP-010 | Media | Sin servicio systemd y pruebas de recuperación | PENDIENTE | Unidad con usuario dedicado, secretos fuera del repositorio, arranque/parada/reinicio y smoke con datos persistentes. |
| GAP-011 | Media | Sin catálogo global ni metadatos | PENDIENTE | Contrato de API versionado, SQLite, migraciones y compatibilidad frontend. |
| GAP-012 | Media | Falta prueba de carga ZIP y semántica de entradas duplicadas | VALIDADO EN PR #4; PENDIENTE DE MERGE | Regresión de extracción streaming con payload pseudoaleatorio de 3 MiB (buffer de 16 KiB); límite total agregado; rechazo previo a extracción de nombres duplicados y cabeceras local/central inconsistentes; prueba API conserva release activa y limpia staging. CI y WSL2 27/27, Clippy, build y smoke verdes. |

## Evidencia existente

- WSL2 Ubuntu 24.04.5: systemd running, Docker Engine operativo según docker version.
- v0.1: cargo check, cargo test (2/2), smoke deploy/history/rejected archive/auth/rollback reportados OK por el operador.
- Primer lote validado por el operador en Ubuntu-PaaS: cargo check --locked OK, cargo test --locked 7/7, Clippy OK y smoke HTTP OK; también se verificó reinicio del proceso conservando los datos.
- Endurecimiento ZIP/gateway, PR #2: integrado en `main`; GitHub Actions verde y operador confirmó en WSL2 17/17 pruebas, Clippy con `-D warnings`, smoke y Host incorrecto rechazado. GAP-012 sigue pendiente.
- GAP-004: PR #3 integrado en `main`; GitHub Actions verde (22/22), fmt/check/Clippy/build/smoke. WSL2: recovery log limpio, smoke `smoke-1796689475-5614`, segunda instancia rechazada por `flock`, `current=06e893f8-73b6-4891-9304-46b36ef66b29` conservado tras reinicio y gateway sirviendo `version-1`. Sin prueba de corte eléctrico.
- El límite de cuatro es provisional y limita solicitudes administrativas, no conexiones TCP, tiempo de petición ni almacenamiento total. Una única instancia debe poseer el directorio de datos.
- No exponer a Internet. El gateway aloja HTML/JS no confiable; no guardar secretos en dominios de apps ni otorgar privilegios a builds.


- GAP-012, PR #4 (`hardening/zip-streaming-duplicate-tests`): `zip 9.0.5` fijado en Cargo.lock; CI [run 47958005922](https://github.com/AdrianY1997/local-pass/actions/runs/47958005922) verde. WSL2: fmt/check, 27/27 tests, Clippy con `-D warnings` y `scripts/smoke.sh` correctos (`smoke-1796691269-8512`). Incluye extracción de 3 MiB por bloques de 16 KiB, límite agregado, nombres duplicados, cabeceras inconsistentes y rechazo API preservando release activa/limpieza de staging. PR pendiente de integrar; no cerrar en `main` hasta merge.
