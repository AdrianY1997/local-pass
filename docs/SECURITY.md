# Seguridad — prototipo local

**No apto para exposición pública ni multiusuario.** API y gateway deben seguir en loopback; no abrir puertos de router/firewall. WSL2 es desarrollo, no frontera de aislamiento de producción.

## Modelo de confianza

Un operador confiable controla el token, host y almacenamiento. El ZIP puede ser malicioso y su contenido HTML/JS se ejecuta en el navegador, no como proceso del servidor. El directorio de datos no puede ser modificable por aplicaciones ni usuarios no confiables. Una sola instancia debe usarlo.

## Controles actuales y límites

- Bearer token alfanumérico de 32+ caracteres, sin registro del valor. Middleware antes de extracción; comparación actual no diseñada como constante en tiempo.
- Cuatro operaciones administrativas admitidas simultáneamente; serialización de storage local al proceso. No limita sockets, duración de peticiones ni disco acumulado.
- Límites ZIP de 32 MiB comprimidos, 128 MiB expandidos, 5000 entradas. Validación de rutas y tipos, rechazo de enlaces/special files, extracción por streaming y staging. La rama `hardening/zip-gateway-validation` añade regresiones de ZIP malformado, CRC, symlink, archivos especiales, colisión archivo/directorio, tamaño y cantidad; CI y WSL2 aprobados. Stress ZIP grande y semántica de nombres duplicados pendientes (GAP-012).
- Puntero atómico y versiones inmutables; sin fsync ni recuperación de crash. Cleanup de errores manejados no equivale a recuperación de apagón.
- Gateway separado de API, no-cache y nosniff. La rama `hardening/zip-gateway-validation` sustituye el parseo parcial de Host por `Authority`, rechaza userinfo, puertos inesperados y autoridades malformadas; CI y WSL2 aprobados. No compartir cookies de dominio con aplicaciones, no guardar token en localStorage/URL, no habilitar CORS indiscriminado.
- Antes de permitir GitHub/builds: webhooks autenticados, cola durable, ejecución aislada y sin secretos o Docker socket en builds no confiables. Acceso al daemon equivale a privilegios elevados.
- Antes de producción: TLS, separación de orígenes, validación Host detrás de cualquier proxy, rate limits/timeouts, cuotas, backup/restore, dependencias auditadas, RBAC y pruebas de aislamiento.

Pendientes y evidencias: docs/GAPS.md. Reportar vulnerabilidades sin divulgar credenciales.
