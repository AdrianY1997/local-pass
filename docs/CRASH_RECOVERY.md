# GAP-004 — Durabilidad y recuperación

Estado: CERRADO CON ALCANCE ACOTADO. CI 22/22 y validación manual WSL2 aprobadas: bloqueo multiproceso, reinicio normal con `current` conservado y gateway correcto. No se ha probado corte eléctrico ni fallo físico del almacenamiento.

## Exclusión de instancia

El proceso abre `PAAS_DATA_DIR/.local-paas.lock` y adquiere `flock(LOCK_EX | LOCK_NB)` antes de recuperar datos o abrir listeners. Si otro proceso mantiene el lock, el segundo arranque falla. El descriptor permanece abierto durante la vida del servidor y el kernel libera el lock al terminar el proceso, incluso si termina abruptamente.

El archivo de lock es permanente: no eliminarlo ni reemplazarlo mientras el servicio esté activo, porque otro proceso podría bloquear un inode distinto. Usar un filesystem Unix local (el filesystem Linux de WSL2, no una carpeta compartida de Windows ni NFS).

## Orden de publicación durable

1. Crear site, releases y staging; sincronizar el directorio padre tras cada creación.
2. Extraer el ZIP. Cada archivo se escribe y recibe `sync_all`.
3. Sincronizar los directorios del árbol staging de abajo hacia arriba.
4. Renombrar staging a `releases/<uuid>`.
5. Sincronizar el directorio del site y el directorio releases.
6. Escribir el UUID en un archivo temporal `.current-<uuid>`, sincronizar el archivo, renombrarlo a `current` y sincronizar el directorio del site.

El puntero anterior no se modifica hasta que la release nueva y sus directorios se han sincronizado. La activación del puntero sigue siendo un rename atómico dentro del mismo directorio.

Si falla el fsync del directorio después de renombrar el puntero, el servidor informa error porque no puede confirmar durabilidad, pero conserva la release nueva: eliminarla podría dejar `current` apuntando a contenido inexistente.

## Recuperación al arrancar

Después de adquirir el lock y antes de abrir puertos:

- Elimina directorios `.staging-<uuid>` abandonados.
- Elimina archivos regulares `.current-<uuid>` que quedaron antes del rename.
- Sincroniza el directorio del site tras limpiar.
- Comprueba que `current` sea un archivo regular con UUID válido y apunte a un directorio release real que contenga un `index.html` regular.

No selecciona una release por orden, fecha o nombre si `current` falta o está corrupto. En ese caso el site queda offline y se registra un aviso; no se borra el puntero ni las releases. Las releases huérfanas se conservan para inspección manual.

## Pruebas

La suite incluye pruebas para:

- Rechazar un segundo proceso que intente adquirir el mismo lock.
- Eliminar staging y punteros temporales abandonados.
- Conservar la release activa al limpiar y preservar releases huérfanas.
- No elegir arbitrariamente una release si falta el puntero.
- Mantener offline un site con puntero corrupto.
- Rechazar un puntero a una release incompleta.

## Validación WSL2 completada

El operador confirmó CI (22/22), arranque/recovery log, smoke (`smoke-1796689475-5614`), rechazo de una segunda instancia con `WouldBlock`, conservación de `current=06e893f8-73b6-4891-9304-46b36ef66b29` después de reiniciar el proceso y gateway sirviendo `version-1`. GAP-004 queda cerrado con alcance acotado.

En WSL2, detener el servidor anterior antes de actualizar:

```bash
cd ~/projects/local-paas
git fetch origin
git switch hardening/crash-recovery-durability
git pull --ff-only origin hardening/crash-recovery-durability

cargo fmt --all
cargo fmt --all -- --check
cargo check --locked
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings

export PAAS_TOKEN="$(cat /opt/local-paas/secrets/api-token)"
export PAAS_DATA_DIR=/opt/local-paas/deployments
cargo run --locked
```

En otra terminal, con el token exportado, ejecutar:

```bash
bash scripts/smoke.sh
```

Con el primer servidor todavía activo, comprobar el bloqueo entre procesos, arrancando una segunda instancia con el mismo `PAAS_DATA_DIR` (debe fallar sin abrir listeners):

```bash
PAAS_TOKEN="$PAAS_TOKEN" PAAS_DATA_DIR="$PAAS_DATA_DIR" cargo run --locked
```

Para verificar persistencia, ejecutar primero el smoke y guardar el ID del sitio y `current` en `/tmp` desde la segunda terminal. Después detener el primer servidor con Ctrl+C, volver a arrancarlo con el mismo directorio y consultar `current` desde la segunda terminal. Exigir que ambos valores sean no vacíos e idénticos; comprobar también el gateway. No comparar dos consultas consecutivas contra el mismo proceso.

Esta validación de reinicio normal no prueba pérdida de energía ni durabilidad física del dispositivo. Una prueba de corte abrupto controlado requiere un entorno descartable y una estrategia de inyección de fallos; no debe ejecutarse sobre los datos reales del usuario.
