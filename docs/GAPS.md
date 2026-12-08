# GAPS — Registro de brechas

Fecha: 2026-12-08. Alcance: auditoría de v0.1, endurecimiento inicial y preparación de CI previo a v0.2.0.

Estados: PENDIENTE, IMPLEMENTADO / VALIDACIÓN PENDIENTE, CERRADO (evidencia registrada), CERRADO CON ALCANCE ACOTADO. El threat model vigente está en [THREAT_MODEL.md](THREAT_MODEL.md). Una revisión estática no sustituye pruebas ejecutadas.

| ID | Prioridad | Brecha | Estado | Criterio de cierre |
|---|---|---|---|---|
| GAP-001 | Alta | Autenticación después de extraer ZIP | CERRADO (pruebas locales) | Middleware previo a extracción; prueba con cuerpo sobredimensionado sin token devuelve 401 y no crea sitio. |
| GAP-002 | Alta | Concurrencia de deploy/rollback/history y admisión ilimitada | CERRADO CON ALCANCE ACOTADO | Límite global de 4 solicitudes administrativas; mutex de almacenamiento por proceso; pruebas de saturación y dos deploys concurrentes. La cancelación/desconexión robusta y exclusión multiproceso quedan en GAP-004. |
| GAP-003 | Media | Release huérfana al fallar activación | CERRADO (prueba local) | Si falla el reemplazo del puntero, se elimina la release no publicada; prueba de fallo inducido satisfactoria. Recuperación tras caída queda en GAP-004. |
| GAP-004 | Alta | Sin fsync, recuperación ni exclusión multiproceso | CERRADO CON ALCANCE ACOTADO | `flock` exclusivo por directorio de datos; fsync de archivos, árbol de directorios, renombres de release y puntero; recuperación al arrancar de staging/punteros temporales; puntero activo validado y fail-closed sin fallback arbitrario. CI 22/22 y validación WSL2: smoke, segunda instancia rechazada, mismo `current` tras reinicio y gateway correcto. No incluye prueba de corte eléctrico ni fallo físico del almacenamiento. |
| GAP-005 | Alta | Sin cuotas acumuladas, retención ni GC | CERRADO CON ALCANCE ACOTADO | 512 MiB por sitio, 10 GiB global, reserva de 1 GiB, retención de hasta 5 releases; GC manual y post-deploy; preserva activa, pendiente y releases bajo lease; /usage, /gc y HTTP 507. PR #5 integrado; CI y WSL2 36/36, fmt/check/Clippy y smoke aprobados. |
| GAP-006 | Alta | Cobertura de seguridad ZIP y gateway | CERRADO CON ALCANCE ACOTADO | Regresiones para ZIP malformado, traversal, symlink, archivos especiales, colisión archivo/directorio, CRC, límites, Host y gateway; CI y WSL2 validados. Estrés de archivos grandes y semántica de nombres duplicados cubiertos en GAP-012 integrado en main mediante PR #4. |
| GAP-007 | Media | Monolito sin módulos, configuración ni logs estructurados | PENDIENTE | Separar dominio, storage, API, gateway y servidor; configuración TOML; tracing sin secretos. |
| GAP-008 | Media | Sin CI reproducible | CERRADO (GitHub Actions + WSL2) | Workflow Cargo fmt/check/test/clippy/build y smoke HTTP verde; validación manual del lote ZIP/gateway en WSL2 con 17/17 pruebas, Clippy sin warnings y smoke correcto. Reinicio y persistencia tras caída quedan en GAP-004/010. |
| GAP-009 | Alta | Seguridad local y de red incompleta | IMPLEMENTADO / VALIDACIÓN WSL2 PENDIENTE | API Host allowlist y Origin same-origin; token Bearer comparado sin early-exit por byte; límite global 120 solicitudes admin/min + 4 en vuelo; timeout de lectura ZIP 60 s y dispatch gateway 10 s; gateway exige `:8081`; headers API no-store/nosniff/no-referrer; threat model. TLS queda diferido hasta fase de dominios/ingress: no exponer este servicio HTTP loopback. |
| GAP-010 | Media | Sin servicio systemd y pruebas de recuperación | CERRADO CON ALCANCE ACOTADO | Unidad endurecida con usuario dedicado, credencial systemd fuera del entorno, SIGTERM graceful, instalador y smoke de restart/stop/start con persistencia. PR #6 integrado mediante squash `26dc31d`; CI [run 47969100931](https://github.com/AdrianY1997/local-pass/actions/runs/47969100931) verde y WSL2 confirmó `sudo bash scripts/systemd-smoke.sh`: usuario dedicado, deploy/auth/history/rejected archive/rollback, restart, stop/start, release y gateway persistentes. No demuestra resistencia a corte eléctrico ni disponibilidad 24/7 de WSL2. |
| GAP-011 | Media | Sin catálogo global ni metadatos | PENDIENTE | Contrato de API versionado, SQLite, migraciones y compatibilidad frontend. |
| GAP-012 | Media | Falta prueba de carga ZIP y semántica de entradas duplicadas | CERRADO CON ALCANCE ACOTADO | Extracción streaming 3 MiB con buffer de 16 KiB; límite agregado; rechazo de nombres duplicados y cabeceras inconsistentes; preservación de release y limpieza de staging. PR #4 integrado; CI y WSL2 27/27, Clippy y smoke aprobados. |

## Evidencia existente

- WSL2 Ubuntu 24.04.5: systemd running, Docker Engine operativo según docker version.
- v0.1: cargo check, cargo test (2/2), smoke deploy/history/rejected archive/auth/rollback reportados OK por el operador.
- Primer lote validado por el operador en Ubuntu-PaaS: cargo check --locked OK, cargo test --locked 7/7, Clippy OK y smoke HTTP OK; también se verificó reinicio del proceso conservando los datos.
- Endurecimiento ZIP/gateway, PR #2: integrado en `main`; GitHub Actions verde y operador confirmó en WSL2 17/17 pruebas, Clippy con `-D warnings`, smoke y Host incorrecto rechazado. GAP-012 sigue pendiente.
- GAP-004: PR #3 integrado en `main`; GitHub Actions verde (22/22), fmt/check/Clippy/build/smoke. WSL2: recovery log limpio, smoke `smoke-1796689475-5614`, segunda instancia rechazada por `flock`, `current=06e893f8-73b6-4891-9304-46b36ef66b29` conservado tras reinicio y gateway sirviendo `version-1`. Sin prueba de corte eléctrico.
- El límite de cuatro es provisional y limita solicitudes administrativas, no conexiones TCP, tiempo de petición ni almacenamiento total. Una única instancia debe poseer el directorio de datos.
- No exponer a Internet. El gateway aloja HTML/JS no confiable; no guardar secretos en dominios de apps ni otorgar privilegios a builds.


- GAP-012, PR #4 (`hardening/zip-streaming-duplicate-tests`): integrado en `main` mediante squash merge `5351b8dede1841b21971217906002a23b2b4a362`; `zip 9.0.5` fijado en Cargo.lock. CI [run 47958251582](https://github.com/AdrianY1997/local-pass/actions/runs/47958251582) verde. WSL2: fmt/check, 27/27 tests, Clippy con `-D warnings` y `scripts/smoke.sh` correctos (`smoke-1796691269-8512`). GAP-012 cerrado con alcance acotado.

- GAP-005, PR #5 (`hardening/storage-quotas-gc`): integrado mediante squash `bd8965ce8385155f47dd088f05ea3e5af5d11cb4`. CI [run 47962210747](https://github.com/AdrianY1997/local-pass/actions/runs/47962210747) verde. WSL2 confirmó fmt/check/Clippy, 36/36 tests, `/usage`, `/gc` y smoke. GC informó 0 eliminaciones porque no había releases fuera de cuota/retención.

- GAP-010, PR #6 (`feat/systemd-service`): integrado mediante squash `26dc31d370d6d189ce99f54a9474dedbc1bd0c7a`. CI [run 47969100931](https://github.com/AdrianY1997/local-pass/actions/runs/47969100931) y prueba WSL2 aprobadas. Salida: `OK: dedicated user, systemd restart, stop/start and release persistence (smoke-1796696501-16319)`.

- GAP-009, PR #7 (`hardening/network-security`): implementación inicial con CI [run 47971536420](https://github.com/AdrianY1997/local-pass/actions/runs/47971536420) aprobada: 39/39 tests, fmt/check/Clippy/build, systemd unit validation, deployment smoke y `scripts/security-smoke.sh`. Host API limitado a `localhost:8080` y `127.0.0.1:8080`; Origin same-origin; comparación Bearer con `subtle`; rate limit global; timeout de lectura de upload y dispatch gateway; puerto gateway exacto. TLS y timeout de cabeceras TCP quedan diferidos hasta una fase de ingress/producción. Validación WSL2 pendiente.
