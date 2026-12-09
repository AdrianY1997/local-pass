# Frontend — estado de implementación

Fecha: 2026-12-07. Alcance: primer prototipo de dashboard para la API v0.1.

## Entrega

- Código en apps/dashboard/: React, TypeScript, Vite, React Router, TanStack Query y Lucide.
- Tema claro/oscuro, responsive de escritorio/tablet/móvil y microcopy inicial en español.
- Proxy de desarrollo same-origin /api → 127.0.0.1:8080; Vite escucha en 127.0.0.1:5173.
- Cliente API aislado y adaptador de presentación separado del backend.
- Token solo en memoria; los únicos datos locales persistidos son tema y nombres de sitios conocidos.
- Vistas futuras etiquetadas como Demo/Futuro, sin acciones operativas aparentes.

## Integración v0.1

| Operación | Endpoint | Estado en frontend |
|---|---|---|
| Salud | GET /health | Integrado |
| Validación de token | GET /sites/{site}/deployments | Integrado; 404 distingue sitio inexistente de token inválido |
| Historial | GET /sites/{site}/deployments | Integrado |
| Despliegue | POST /sites/{site}/deployments | Integrado; ZIP binario |
| Rollback | POST /sites/{site}/rollback/{id} | Integrado con confirmación |

## Límites respetados

- No se añade endpoint de catálogo de sitios.
- No se muestran fechas, autor, commit, duración, métricas, logs ni SSE.
- El historial conserva el orden que devuelve el servidor (UUID lexicográficos); no se presenta como cronología.
- Los límites expandidos del ZIP y el contenido se validan en servidor.
- Un timeout de despliegue no repite el POST; primero solicita refrescar el historial.
- No se modifican Rust, Cargo.toml ni Cargo.lock.

## Validación

- CI Dashboard para a4a6d35: typecheck, lint, tests y build completados correctamente (runs 47945797513 y 47945805920).
- La integración real y los flujos manuales en WSL2 siguen pendientes; el CI no sustituye la prueba con el backend y el gateway locales.

## Validación manual pendiente

Ejecutar en Ubuntu/WSL2 desde apps/dashboard/:

    npm install
    npm run typecheck
    npm run lint
    npm test
    npm run build

Después probar manualmente contra el backend real: token válido/incorrecto, sitio inexistente (404), primer ZIP, actualización, ZIP rechazado, rollback, API detenida y timeout/desconexión. No marcar integración real como cerrada hasta registrar esta evidencia.

## Diseño futuro

Integraciones GitHub/webhooks, infraestructura/telemetría, dominios/TLS, variables/secretos, logs, runtime y equipos son solo vistas anticipadas. Requieren contratos y controles de seguridad backend antes de implementar acciones.


## Integración con GAP-011 — nueva etapa del PR #1

El catálogo remoto sustituye la lista local; no se hace una solicitud de historial por cada tarjeta. Listado paginado, filtro de páginas cargadas, detalle y PATCH de nombre/descripción. Login mediante catálogo autenticado, incluso vacío. Deploy/rollback refrescan detalle, historial y listado. El proxy fija el destino loopback y comprueba Host/Origin antes de reescribirlos; el prefijo /api de transporte se elimina exactamente una vez. No se modifican Rust ni sus protecciones. Se añaden pruebas del cliente API y política del proxy. CI y validación manual WSL2 pendientes para esta revisión. La sección inicial documenta el prototipo histórico, no el estado actual.

- Primer CI de integración (`48237838326`): typecheck detectó ausencia de tipos Node.js para el proxy. Se añade `@types/node` y se valida Host/Origin original antes de normalizar Origin en middleware; se rechazan cabeceras duplicadas. Nueva CI pendiente.
