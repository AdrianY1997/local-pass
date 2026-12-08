# Seguridad — prototipo local

**No apto para exposición pública ni multiusuario.** API y gateway deben seguir en loopback; no abrir puertos de router/firewall. WSL2 es desarrollo, no frontera de aislamiento de producción.

## Modelo de confianza

Un operador confiable controla el token, host y almacenamiento. El ZIP puede ser malicioso y su contenido HTML/JS se ejecuta en el navegador, no como proceso del servidor. El directorio de datos no puede ser modificable por aplicaciones ni usuarios no confiables. Una sola instancia debe usarlo.

## Controles actuales y límites

- GC (PR #5 integrado): calcula bytes de archivos regulares sin seguir symlinks; aplica retención por mtime y cuotas de sitio/host. Nunca borra la release activa ni la pendiente; si falta o es inválido el puntero current, preserva todas las releases del sitio y reporta sobrecuota. GET /usage y POST /gc requieren Bearer. CI y WSL2 36/36 más smoke aprobados.
- Protección de uso concurrente (PR #5 integrado): el gateway mantiene un lease de lectura hasta que ServeDir abre el archivo; GC y cambios de puntero toman lease exclusivo. En Linux, el descriptor abierto mantiene legible el archivo aunque se desvincule el nombre. CI y WSL2 validan esta regresión.
- La reserva de 1 GiB se comprueba mediante statvfs antes y después de extraer. Es una protección de mejor esfuerzo, no una reserva física frente a escrituras externas concurrentes. El contador de cuota suma bytes lógicos de archivos de releases, no bloques del filesystem, logs, staging ni metadatos.

- Bearer token alfanumérico de 32+ caracteres, sin registro del valor. Middleware antes de extracción; comparación actual no diseñada como constante en tiempo.
- Cuatro operaciones administrativas admitidas simultáneamente; serialización de storage local al proceso. No limita sockets ni duración de peticiones.
- GAP-005 integrado: cuotas lógicas de releases de 512 MiB por sitio y 10 GiB por host; reserva mínima de 1 GiB libre; retención de hasta cinco releases por sitio. Son defaults fijos del prototipo.
- GAP-010 en PR #6: el servicio corre como usuario dedicado `local-paas`, recibe el token por `LoadCredential` (no por Environment), restringe escritura al directorio de estado y no obtiene capabilities. La unidad sigue en validación WSL2; el producto no debe exponerse a Internet.
- Límites ZIP de 32 MiB comprimidos, 128 MiB expandidos, 5000 entradas. Validación de rutas y tipos, rechazo de enlaces/special files, extracción por streaming y staging. GAP-012 está integrado en main: zip 9.0.5, validación de cabeceras y nombres duplicados; pruebas CI y WSL2 aprobadas.
- Rama `hardening/crash-recovery-durability`: bloqueo exclusivo `flock` sobre `.local-paas.lock` para impedir dos procesos sobre el mismo directorio local; el kernel libera el lock al terminar el proceso. No borrar el archivo de lock mientras el servicio está ejecutándose. Requiere filesystem Unix local; no asumir garantías sobre `/mnt/c` ni NFS.
- La misma rama añade `sync_all` de archivos extraídos, fsync bottom-up de directorios, fsync de ambos padres tras publicar la release y escritura/fsync/rename/fsync del puntero. En el arranque limpia staging y punteros temporales conocidos. Un puntero inválido o una release incompleta deja el sitio offline; nunca se elige una release arbitrariamente. Releases huérfanas se conservan para inspección.
- Si el rename del puntero ocurre pero falla el fsync del directorio, la operación puede responder 500 aunque el cambio ya sea visible; la release se conserva para evitar un puntero colgante. La implementación está validada por GitHub Actions (22/22 tests, fmt/check/Clippy/build/smoke) y por WSL2 (lock multiproceso, reinicio normal y gateway). Estas pruebas no demuestran resistencia real a corte eléctrico.
- Gateway separado de API, no-cache y nosniff. La rama `hardening/zip-gateway-validation` sustituye el parseo parcial de Host por `Authority`, rechaza userinfo, puertos inesperados y autoridades malformadas; CI y WSL2 aprobados. No compartir cookies de dominio con aplicaciones, no guardar token en localStorage/URL, no habilitar CORS indiscriminado.
- Antes de permitir GitHub/builds: webhooks autenticados, cola durable, ejecución aislada y sin secretos o Docker socket en builds no confiables. Acceso al daemon equivale a privilegios elevados.
- Antes de producción: TLS, separación de orígenes, validación Host detrás de cualquier proxy, rate limits/timeouts, configuración de cuotas, backup/restore, dependencias auditadas, RBAC y pruebas de aislamiento.

Pendientes y evidencias: docs/GAPS.md. Reportar vulnerabilidades sin divulgar credenciales.
