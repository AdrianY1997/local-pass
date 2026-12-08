# Cuotas, retención y Garbage Collector

Estado: implementado en PR #5; CI verde. Validación WSL2 pendiente.

## Defaults del prototipo

| Control | Valor | Alcance |
|---|---:|---|
| Cuota lógica por sitio | 512 MiB | Suma de bytes de archivos regulares de todas las releases del sitio |
| Cuota lógica global | 10 GiB | Suma de bytes de archivos regulares de todas las releases |
| Reserva mínima libre | 1 GiB | Espacio disponible del filesystem que contiene PAAS_DATA_DIR |
| Retención | 5 releases | Máximo habitual por sitio, más la activa y la que se está publicando |

Son constantes de prototipo en src/main.rs, no variables configurables. La configuración central se abordará con GAP-007.

## API administrativa

- GET /usage: requiere Authorization: Bearer ...; devuelve uso global, cuota global, espacio libre, reserva, cuota por sitio y desglose por sitio.
- POST /gc: requiere Bearer; ejecuta una limpieza manual y devuelve releases eliminadas, bytes liberados y sitios que siguen por encima de cuota.
- POST /sites/{site}/deployments: valida el tamaño declarado del ZIP y el espacio libre antes de extraer; extrae a staging; antes de activar ejecuta GC y comprueba cuotas. Si no cabe, devuelve HTTP 507 y conserva el puntero activo anterior.

## Orden y protección

1. La retención conserva las cinco releases más recientes según el mtime del directorio de release.
2. La release activa y la release pendiente de publicación siempre se conservan.
3. Para sitios cuyo puntero current falta o no es válido, se conservan todas las releases: el GC no adivina cuál sería la activa.
4. Si la cuota del sitio se supera, se eliminan primero releases inactivas más antiguas.
5. Si la cuota global se supera, se eliminan releases inactivas más antiguas entre todos los sitios.
6. El GC se coordina con el gateway mediante un RwLock: el gateway mantiene un lease de lectura hasta que ServeDir abre el archivo; GC y cambios de puntero toman el lease exclusivo. Un descriptor ya abierto sigue siendo legible en Linux aunque se elimine el nombre del archivo.

El GC se ejecuta durante un deploy y después de la activación para completar la retención. También puede invocarse manualmente con POST /gc.

## Contabilidad y límites

- La cuota suma bytes lógicos de archivos regulares dentro de releases/<uuid>; no suma bloques físicos, metadatos del filesystem, logs, token ni staging.
- Symlinks y archivos especiales dentro de una release hacen fallar el escaneo de forma conservadora.
- La reserva se comprueba con statvfs antes y después de extraer. Es una comprobación de mejor esfuerzo: otro proceso puede escribir en el mismo filesystem de forma concurrente.
- La reserva y las cuotas no sustituyen backups, monitorización ni aislamiento multiusuario.
- Si el GC no puede cumplir la cuota porque solo quedan releases activas/protegidas, el deploy nuevo se rechaza con 507.
- WSL2 sirve para validar el flujo; no es un entorno de producción 24/7. Mantener API/gateway en loopback y no exponer el prototipo a Internet.

## Validación

CI PR #5: 36/36 tests, fmt/check/Clippy/build/smoke verdes. Validación manual WSL2 pendiente; consultar docs/VALIDATION_LOG.md.
