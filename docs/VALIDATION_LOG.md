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

### Endurecimiento ZIP y gateway — PR #2

- Rama `hardening/zip-gateway-validation`; 10 regresiones nuevas (17 pruebas totales).
- GitHub Actions: formato, check, 17/17 tests, Clippy, build y smoke HTTP aprobados.
- Validación manual del operador en WSL2: `cargo fmt --all -- --check`, `cargo check --locked`, `cargo test --locked` (17/17), `cargo clippy --locked --all-targets --all-features -- -D warnings`: todo correcto.
- Servidor ejecutado con `PAAS_DATA_DIR=/opt/local-paas/deployments`; `scripts/smoke.sh` correcto, identificador `smoke-1796687533-25037`.
- Prueba manual del gateway con `Host: smoke-1796685555-22173.localhost:8080`: HTTP 404 esperado.
- Alcance pendiente: stress de archivos ZIP grandes y semántica explícita de entradas con nombres duplicados (GAP-012). No se ha probado corte eléctrico ni recuperación tras crash (GAP-004).


## 2026-12-08 — GAP-004, durabilidad y recuperación

### GitHub Actions — PR #3

- Rama `hardening/crash-recovery-durability`, commit `c13cce05151eb2fda0667b3a83e717c5d3edf383`.
- Workflow [Rust CI](https://github.com/AdrianY1997/local-pass/actions/runs/47950713823): verde.
- `cargo fmt --all -- --check`, `cargo check --locked`, `cargo test --locked` (22/22), Clippy con `-D warnings`, build y smoke HTTP: correctos.
- Smoke: `OK: deploy, history, rejected archive, auth, rollback`.
- Validación manual en WSL2, bloqueo real entre procesos y reinicio con el directorio persistente: pendientes del operador. No fusionar todavía.

### WSL2 — primera validación manual parcial (7 dic 2026)

- El operador arrancó el servidor con `PAAS_DATA_DIR=/opt/local-paas/deployments`; el log de recuperación indicó 0 staging abandonados, 0 punteros temporales y 0 sitios offline.
- `scripts/smoke.sh`: correcto, sitio `smoke-1796689475-5614`; deploy, history, ZIP rechazado, auth y rollback.
- El operador consultó `current` y obtuvo `06e893f8-73b6-4891-9304-46b36ef66b29`; el gateway mostró `<h1>version-1</h1>`.
- **No cuenta como prueba de persistencia tras reinicio:** el transcript no muestra una parada y un segundo arranque entre las lecturas BEFORE y AFTER; ambas consultas se realizaron mientras el servidor seguía arriba.
- **Pendiente:** intentar una segunda instancia con el mismo directorio de datos y comprobar que falla por `flock`; guardar BEFORE, detener/reiniciar el servidor y consultar AFTER en el proceso nuevo.

### WSL2 — validación manual completada por el operador

- Arranque con `PAAS_DATA_DIR=/opt/local-paas/deployments`: recuperación informó 0 staging abandonados, 0 punteros temporales y 0 sitios offline.
- `scripts/smoke.sh`: correcto, sitio `smoke-1796689475-5614`; deploy, history, ZIP rechazado, auth y rollback.
- Exclusión multiproceso: segunda instancia ejecutada con el mismo directorio de datos terminó con `WouldBlock: another local-paas process already owns PAAS_DATA_DIR`; el operador confirmó `OK: segunda instancia rechazada`.
- Persistencia tras reinicio del proceso: el operador guardó `current=06e893f8-73b6-4891-9304-46b36ef66b29`, reinició el proceso y obtuvo el mismo UUID; comparación no vacía aprobada.
- Gateway tras el reinicio: HTTP respondió `<h1>version-1</h1>`.
- Alcance: reinicio normal del proceso y exclusión de instancia validados. No es una prueba de corte eléctrico, pérdida abrupta de energía ni fallo físico del almacenamiento.


## 2026-12-08 — GAP-012, streaming ZIP y entradas duplicadas

### WSL2 — validación del operador

- Dependencia fijada: `zip 9.0.5` en `Cargo.lock`.
- `cargo fmt --all -- --check`: correcto.
- `cargo check --locked`: correcto.
- `cargo test --locked`: 27/27 pruebas correctas.
- `cargo clippy --all-targets --all-features --locked -- -D warnings`: correcto.
- `scripts/smoke.sh`: correcto, `smoke-1796691269-8512`; deploy, history, ZIP rechazado, auth y rollback.
- El operador confirmó el resultado en WSL2; no se compartieron tokens.

### Cobertura añadida en PR #4

- Extracción streaming de un payload pseudoaleatorio de 3 MiB y verificación byte a byte; tamaño superior al buffer de 16 KiB.
- Límite total descomprimido agregado entre entradas.
- Rechazo de nombres duplicados y de metadatos/cabeceras locales y centrales inconsistentes antes de extraer.
- Prueba de API: un ZIP duplicado se rechaza, la release activa permanece igual y el directorio staging se limpia.
- GitHub Actions [run 47958005922](https://github.com/AdrianY1997/local-pass/actions/runs/47958005922): formato, check, tests, Clippy, build y smoke aprobados.
- Rama `hardening/zip-streaming-duplicate-tests`, commit `d2222b25403c4d6661c7c9491de3086c900dcbec`. PR #4 validado; pendiente de merge. GAP-012 no se considera integrado en `main` hasta fusionar el PR.


## 2026-12-08 — GAP-005, cuotas y Garbage Collector

### GitHub Actions — PR #5

- Rama `hardening/storage-quotas-gc`, commit `e91437486616b1e366b35af7e9c7d50648b1e03d`.
- Workflow [run 47962041440](https://github.com/AdrianY1997/local-pass/actions/runs/47962041440): verde.
- `cargo fmt --all -- --check`, `cargo check --locked`, 36/36 tests, Clippy con `-D warnings`, build y smoke HTTP: correctos.
- Smoke CI: `OK: deploy, history, rejected archive, auth, rollback`, sitio `smoke-1796692651-780`.

### Cobertura añadida

- Cálculo de bytes lógicos de releases sin seguir symlinks; rechazo de entradas especiales.
- Retención de hasta cinco releases, preservando la activa aunque esté fuera de la ventana.
- Cuota por sitio y global; GC elimina primero releases inactivas más antiguas.
- Si el puntero `current` falta o es inválido, preserva todas las releases del sitio.
- Lease de lectura del gateway hasta abrir el archivo y lease exclusivo de GC; prueba que un body ya abierto sigue legible después de desvincular la release.
- `GET /usage`, `POST /gc`, preflight de espacio libre y respuesta 507 cuando no hay capacidad.

### Validación pendiente del operador

- Ejecutar fmt/check/test/Clippy y smoke en WSL2 con el filesystem Linux de desarrollo.
- Probar `GET /usage` y `POST /gc` autenticados; comprobar que el uso y el espacio libre se informan.
- Confirmar que el GC preserva el sitio activo y que la reserva de espacio libre se comporta correctamente en el disco WSL2.
- GAP-005 no se cierra ni se fusiona hasta completar esta validación.


## 2026-12-08 — GAP-005 validación manual WSL2 y merge

- Operador cambió a `hardening/storage-quotas-gc`, commit `44490ee4705e7acf8a5724bb95ccf26decf774de`; working tree solo tenía `apps/` sin seguimiento, preservado.
- `cargo fmt --all -- --check`, `cargo check --locked`, `cargo test --locked` (36/36) y `cargo clippy --locked --all-targets --all-features -- -D warnings`: aprobados.
- `GET /usage`: 911 bytes contabilizados, 1 TiB aproximadamente libres, cuotas 512 MiB/sitio y 10 GiB/host; lista de sitios y releases reportada.
- `POST /gc`: éxito, 0 releases eliminadas, 0 bytes liberados, sin sitios sobre cuota (resultado esperado dado el uso actual).
- `bash scripts/smoke.sh`: aprobado (`smoke-1796694978-13109`).
- PR #5 fusionado por squash: `bd8965ce8385155f47dd088f05ea3e5af5d11cb4`.

## 2026-12-08 — GAP-010, servicio systemd

- Rama `feat/systemd-service`: unidad endurecida, usuario dedicado, `LoadCredential=api-token`, soporte `CREDENTIALS_DIRECTORY/api-token`, SIGTERM graceful, instalador y smoke de restart/stop/start con comprobación de release persistente.
- Validación automática y WSL2 pendientes; consultar `docs/SYSTEMD.md`.

### GitHub Actions — PR #6

- Commit `5d03104236ea41a79ae071aea4a321c3dde288f2`.
- Workflow [run 47968040091](https://github.com/AdrianY1997/local-pass/actions/runs/47968040091): verde.
- `bash -n` de ambos scripts, `systemd-analyze verify`, fmt, check, 36/36 tests, Clippy, build y smoke HTTP aprobados.
- Validación manual de instalación, identidad del servicio, credencial systemd y persistencia en WSL2 pendiente.

## GAP-011 — reconciliación de sitios legacy sobre copia aislada

- El operador creó una copia consistente de `/var/lib/local-paas/deployments` en `/var/tmp/local-paas-gap011-legacy.tWzA1C` deteniendo systemd durante `cp -a`; `diff -qr` entre origen y copia no mostró diferencias. Servicio restaurado a `active`.
- Inspección previa: 6 sitios elegibles, 12 releases completas (2 por sitio) y 6 punteros `current` válidos.
- Arranque de `target/release/local-paas` con `PAAS_DATA_DIR` apuntando exclusivamente a la copia: log `catalog.reconciliation.completed`, `imported_sites: 6`.
- API autenticada `GET /api/v1/projects?limit=100`: devolvió los seis slugs esperados, todos `active`, cada uno con `release_count: 2`; los `current_release` coincidieron con los punteros inspeccionados. La paginación devolvió `next_cursor: null`.
- Manifiesto SHA-256 antes/después de los archivos `*/current` y `*/releases/*`: `diff -u` sin diferencias. La reconciliación no alteró releases ni punteros.
- SQLite creada en la copia: modo `0600`, propietario `paas:paas`.
- Tras el smoke de reconciliación, `systemctl is-active` mostró `inactive`; el operador inició manualmente el servicio y confirmó `active (running)`, PID 4585, ejecutable `/usr/local/bin/local-paas`. El servicio estable está restaurado.
- Alcance: validación de importación legacy en copia aprobada. Todavía no se ha instalado GAP-011 en systemd ni se ha validado persistencia de la base SQLite durante restart/stop/start del servicio. La copia se conserva como evidencia/backup; no borrar.

## GAP-011 — CI y smoke HTTP/seguridad WSL2 aprobados

### GitHub Actions — PR Draft #9

- PR: [#9](https://github.com/AdrianY1997/local-pass/pull/9), rama `feat/gap-011-sqlite-catalog`.
- Workflow [Rust CI, run 47990237576](https://github.com/AdrianY1997/local-pass/actions/runs/47990237576): completado con conclusión `success`.
- Job `Validate Rust and deployment smoke test`: todos los pasos ejecutados terminaron `success`: validación shell/systemd, fmt, check, unit tests, Clippy, build, systemd unit, API smoke test. El paso de log en fallo se omitió como corresponde.
- PR permanece Draft, abierto y sin fusionar.

### WSL2 — validación manual del operador

- Se detuvo temporalmente `local-paas.service` y se ejecutó `target/release/local-paas` con un `PAAS_DATA_DIR` recién creado bajo `/tmp/local-paas-gap011.*` y un token efímero.
- SQLite aplicó correctamente la migración embebida y arrancó con WAL/FULL; log `catalog.reconciliation.completed` informó `imported_sites: 0`, esperado porque el directorio temporal estaba vacío.
- `scripts/smoke.sh`: correcto; identificador `smoke-1796705836-16119`. Cobertura reportada: deploy, history, catálogo, ZIP rechazado, auth y rollback.
- `scripts/security-smoke.sh`: correcto. Host allowlist, same-origin, Bearer auth y códigos HTTP de seguridad.
- El proceso temporal recibió Ctrl+C y registró `process.stopped` tras graceful shutdown.
- El operador volvió a iniciar `local-paas.service` y confirmó `active (running)`.
- Alcance: smoke aislado y restauración del servicio estable aprobados. Esto **no** prueba la importación de sitios legacy ni la persistencia de la nueva SQLite durante el ciclo systemd, ya que la prueba se realizó en un directorio temporal vacío y no se instaló la rama sobre el servicio estable.

### Siguiente validación requerida

- Hacer una copia consistente del directorio persistente de datos (detener servicio durante la copia o usar el procedimiento de backup documentado).
- Probar reconciliación de sitios legacy exclusivamente sobre la copia; verificar que se importan solo sitios con releases completas y que no se alteran releases ni `current`.
- Después, con backup verificable y ventana de mantenimiento, validar persistencia SQLite y releases en restart/stop/start de systemd.
- No apuntar el binario temporal ni scripts de prueba al directorio real de producción/desarrollo persistente.

## GAP-011 — validación local WSL2 de compilación y regresión

- Rama: `feat/gap-011-sqlite-catalog`.
- Commit consolidado y subido: `7307b6416e7076e5dbefaa5d6de77e54530fc660`.
- `git diff --check`: correcto antes del commit.
- `cargo fmt --all` y `cargo fmt --all -- --check`: correctos.
- `cargo check --locked`: correcto.
- `cargo test --locked`: 48/48 pruebas, 0 fallos, 0 ignoradas.
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: correcto.
- `cargo build --release --locked`: correcto.
- Commit `7307b64` incluye `Cargo.lock` actualizado y formato de `src/api.rs`, `src/catalog.rs`, `src/main.rs` y `src/storage.rs`.
- `apps/` quedó sin seguimiento y fuera del commit. El stash `backup-local-catalog-before-gap011-fix` conserva la versión anterior síncrona de la prueba de permisos; no se aplicó.
- CI aún no ejecutado: `.github/workflows/ci.yml` escucha `push` a `main` y `pull_request`, no pushes a ramas feature. Se requiere PR Draft para dispararlo.
- Pendiente: `scripts/smoke.sh`, `scripts/security-smoke.sh`, reconciliación legacy sobre copia de datos y persistencia SQLite/release a través de systemd. No se ha instalado GAP-011 en el servicio ni modificado el directorio de datos estable.

## 2026-12-07 — GAP-007, validación completa WSL2

### Compilación, pruebas y observabilidad

- Rama `refactor/gap-007-modules-config-tracing`, commit validado inicialmente `a050ae6c0e7a5d693f29acf5d0213a0102248ae5`.
- `cargo fmt --all -- --check`, `cargo check --locked`, `cargo test --locked` (40/40), `cargo clippy --locked --all-targets --all-features -- -D warnings` y `cargo build --locked`: correctos.
- `scripts/smoke.sh`: deploy, historial, ZIP rechazado, autenticación y rollback correctos (`smoke-1796702187-25256`).
- `scripts/security-smoke.sh`: Host allowlist, same-origin, Bearer y códigos de seguridad correctos.
- Logs JSON observados: `process.started`, `storage.recovery.completed`, `server.listeners.bound`, `deployment.completed` (dos despliegues), `deployment.rollback.completed`, `storage.gc.completed` y `process.stopped`. El subscriber no mostró tokens ni cuerpos HTTP.
- GC manual correcto: 0 releases eliminadas y 0 bytes liberados; resultado esperado sin releases excedentes.

### Recuperación de proceso

- Se detuvo el proceso de prueba con Ctrl+C; Axum completó graceful shutdown y se registró `process.stopped`.
- Se reinició con el mismo `PAAS_DATA_DIR` temporal; `storage.recovery.completed` indicó 0 staging eliminados, 0 punteros temporales y 0 sitios inválidos.
- El operador confirmó que el historial y el gateway respondían tras el reinicio.

### Instalación y validación systemd

- `cargo build --release --locked`: correcto.
- `sudo bash scripts/install-systemd.sh`: instalado y activo como usuario dedicado `local-paas`.
- `GET /usage` autenticado con la credencial systemd: correcto.
- Un primer `systemd-smoke.sh` chocó con una instancia manual que todavía ocupaba los puertos 8080/8081; se identificó y detuvo esa instancia. No se modificó el código por ese incidente.
- Repetición de `sudo bash scripts/systemd-smoke.sh`: correcta. Salida final: `OK: dedicated user, systemd restart, stop/start and release persistence (smoke-1796702678-441)`.
- Se verificaron deploy, historial, ZIP rechazado, auth, rollback, restart, stop/start y conservación del release activo y del gateway.
- Alcance: validación de proceso y ciclo de vida systemd en WSL2. No prueba corte eléctrico, fallo físico de almacenamiento ni disponibilidad 24/7 del host.


## GAP-011 — instalación systemd y persistencia SQLite/release aprobadas

### Backup previo a la instalación

- Commit local actualizado a `15af05c`; `cargo build --release --locked` correcto; `apps/` permaneció sin seguimiento y fuera de los commits.
- Backup creado en `/var/backups/local-paas-gap011.f0E0s2`.
- `sudo sha256sum -c "$BACKUP/SHA256SUMS"`: binario anterior, unidad systemd y token administrativo, todos `OK`.
- `sudo diff -qr /var/lib/local-paas/deployments "$BACKUP/deployments"`: sin diferencias. Servicio restaurado a `active` tras la copia.

### Instalación y health

- `sudo bash scripts/install-systemd.sh`: correcto; instalador informó servicio activo como usuario dedicado `local-paas`.
- Primera consulta de health ocurrió inmediatamente tras el inicio (systemd mostraba 18 ms) y recibió conexión rechazada; al repetir después de la inicialización, ambos puertos estaban escuchando en loopback y `GET /health` respondió HTTP 200 con `{"status":"ok"}`. No se requirió cambio de código ni reinstalación.

### Smoke systemd completo

- Operador ejecutó `sudo bash scripts/systemd-smoke.sh`.
- Resultado final: `OK: dedicated user, systemd restart, stop/start and catalog/release persistence (smoke-1796707154-17429)`.
- Smoke interno: deploy, historial, catálogo, ZIP inválido rechazado, autenticación y rollback.
- Ciclo de servicio: usuario dedicado, `systemctl restart`, `systemctl stop` y `systemctl start`.
- Persistencia comprobada por el script: el mismo release activo y el mismo `current_release` del catálogo antes/después de restart y stop/start; gateway siguió sirviendo el contenido esperado.
- El smoke terminó correctamente y dejó el servicio en funcionamiento.
- CI para el commit de implementación/documentación previo a este registro: [Rust CI run 47992560131](https://github.com/AdrianY1997/local-pass/actions/runs/47992560131), conclusión `success`, commit `15af05c`.
- PR #9 continúa abierto en Draft y no se ha fusionado. GAP-011 tiene su validación funcional WSL2 completa con alcance acotado; falta revisión final y merge del PR antes de considerar integrado el cambio en `main`.



## 2026-12-08 — GAP-011, estado final y preparación para revisión

- Revisión interna de consistencia del PR #9: diff de 18 archivos, rama al día con `main` (0 commits detrás), PR mergeable, sin comentarios ni threads de revisión pendientes. No se detectaron bloqueos en la inspección realizada.
- GitHub Actions [Rust CI run 47993598816](https://github.com/AdrianY1997/local-pass/actions/runs/47993598816): `success` para HEAD `cca7bd60f9dd32ab8fd25455b391ecf39dd87ca7`; todos los pasos ejecutados completaron correctamente.
- Validación funcional WSL2 previa: 48/48 tests, fmt/check/Clippy/build, smoke HTTP y seguridad, reconciliación legacy 6/6 sobre copia sin diferencias SHA-256, backup verificable e instalación systemd.
- Smoke final del operador: `OK: dedicated user, systemd restart, stop/start and catalog/release persistence (smoke-1796707154-17429)`.
- PR #9 pasa de Draft a Ready for review. No hay aprobación formal registrada ni reviewer solicitado; el merge queda pendiente de la revisión requerida. Esta inspección interna no se registra como aprobación de GitHub.
- Punto de parada solicitado: GAP-013 permanece NO INICIADO; no se creó rama, commit ni implementación para esa etapa.


## 2026-12-08 — GAP-011 integrado en main

- El operador autorizó explícitamente el merge del PR #9.
- GitHub fusionó PR #9 mediante squash: [PR #9](https://github.com/AdrianY1997/local-pass/pull/9).
- Commit de integración en `main`: `069221bfc31d92016eb549f916f0e7d78c77ab8b`; padre: `b3f2b7ddff9a169fc42ab267976efc1a19ad132c`.
- Verificación posterior: PR cerrado y `merged=true`; HEAD de `main` coincide con el commit de integración.
- CI pre-merge para HEAD `09f48b0`: [run 47994373189](https://github.com/AdrianY1997/local-pass/actions/runs/47994373189), success.
- CI post-merge para el commit `069221b`: [run 47994795976](https://github.com/AdrianY1997/local-pass/actions/runs/47994795976); estaba en ejecución al registrar esta nota.
- GAP-011 queda integrado y cerrado con alcance acotado. GAP-013 permanece NO INICIADO, sin rama, commits ni implementación.


## 2026-12-09 — dashboard, compilación y dependencias en WSL2

- PR #1, rama `feat/dashboard-prototype`. Operador usa worktree independiente, sin modificar `apps/` del checkout anterior.
- Commit `61cd6f9`: CI frontend y Rust verde. WSL2: Node 22.23.5, npm 10.9.9, typecheck/lint/25 tests/build correctos. Auditoría inicial reportó 5 vulnerabilidades (2 moderadas, 1 alta, 2 críticas).
- Actualización explícita de React Router DOM 7.18.7 y Vitest 5.1.2, sin forzar resolución. Operador confirmó instalación reproducible mediante npm ci, typecheck, lint, 25/25 tests, build, git diff --check, npm audit y npm audit --omit=dev con 0 vulnerabilidades.
- Push confirmado: `83394b26a0e60559e73d5a663e172b3af9a715e5`, package.json y package-lock.json. CI Dashboard [48246310999](https://github.com/AdrianY1997/local-pass/actions/runs/48246310999) correcta.
- Servicio backend systemd activo, health HTTP OK. No se ha modificado ni reiniciado el backend durante esta etapa.
- Pendiente validar nueva CI con npm ci y auditorías, proxy HTTP real y flujos de navegador. ESLint 9.39.5 advierte deprecación; no bloquea las pruebas. No cerrar PR #1 ni etiquetar v0.2.0 todavía.

## 2026-12-09 — validación funcional real del dashboard (PR #1)

Versión probada: `f8fcd19`, WSL2, Vite en 127.0.0.1:5173, backend systemd en 8080 y gateway en 8081. Evidencia facilitada por el operador; no es ejecución directa del asistente.

- CI final de código: [Dashboard 48246536695](https://github.com/AdrianY1997/local-pass/actions/runs/48246536695) y [Rust 48246536804](https://github.com/AdrianY1997/local-pass/actions/runs/48246536804), success; npm ci y auditorías incluidas en Dashboard.
- Proxy HTTP: health 200, sin token 401, token incorrecto 401, Host externo 403 en Vite (respuesta explícita de allowedHosts), Host externo 421 en Rust, Origin externo 403, same-origin 200, catálogo autenticado 200 con siete sitios. No se relajó ninguna protección.
- Navegador, lectura 8/8: login correcto/incorrecto, resumen, listado, filtro, detalle, historial y enlace gateway.
- Navegador, escritura 16/16: primer ZIP, catálogo de ocho sitios, metadatos, recarga con nueva sesión, actualización ZIP, historial de dos releases, rechazo ZIP sin index.html, versión activa intacta tras rechazo, rollback y contenido v1 confirmado tras refrescar caché. No se modificaron los siete sitios previos.
- Persistencia tras restart: proyecto `dashboard-smoke-1796800493`, nombre Dashboard Smoke Test, descripción Validación funcional del dashboard, dos releases, 64 bytes, current `3eecefad-c988-44c6-930d-79fdea2b90dc`. JSON de detalle e historial idénticos antes/después; systemd activo, health OK, gateway devolvió `<h1>Local PaaS - Version 1</h1>`.
- Stop/start y recuperación en navegador 6/6: desconexión detectada, mensaje comprensible, catálogo no confundido con vacío, recuperación de conexión, ocho sitios, metadatos e historial disponibles.
- No se han probado específicamente timeout con resultado de mutación incierto, catálogo realmente vacío, paginación de más de 25 proyectos en UI ni proxy de preview 4173 mediante HTTP real. No confundir las pruebas unitarias con esa evidencia manual.

### Revisión final: pendientes antes de recomendar merge

- `ProjectMetadata.save` envía los dos campos incluso si solo se editó uno; `Catalog::update_project` lee la fila antes de escribir ambos campos. PATCH concurrentes pueden perder cambios de campos omitidos. Recomendación: actualización SQL atómica y PATCH selectivo; probar concurrencia y preservación de campos.
- `DeployDialog.publish` solo clasifica como inciertos los errores no ApiError y status 0; también puede existir resultado incierto ante 5xx o respuesta 2xx ilegible. Rollback y PATCH permiten nuevos intentos sin reconciliación confirmada. Reforzar tratamiento de resultados ambiguos y bloqueo de reenvío, con tests de timeout; no reintentar automáticamente mutaciones.
- Gateway ya emite Cache-Control: no-cache. El operador confirmó v1 tras refrescar caché. Revisar validadores condicionales (por ejemplo Last-Modified/304 entre releases) y política de caché con prueba específica; causa exacta del episodio no medida. No se cambia gateway en esta revisión.
- ESLint 9.39.5 está deprecado; mantenimiento diferido. Mantener loopback, no publicar a Internet.

PR #1 permanece Draft. No se modifica código funcional en este registro, no se fusiona ni etiqueta v0.2.0. GAP-013 separado sigue sin iniciar.
