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

## 2026-12-09 — dependencias y reproducibilidad

- CI de la corrección del proxy `61cd6f9`: Dashboard [48237986591](https://github.com/AdrianY1997/local-pass/actions/runs/48237986591) y Rust [48237986589](https://github.com/AdrianY1997/local-pass/actions/runs/48237986589) correctas.
- WSL2 en worktree independiente: Node 22.23.5, npm 10.9.9. Auditoría inicial: 5 vulnerabilidades, incluidas 2 críticas en el árbol de desarrollo.
- React Router DOM actualizado explícitamente a 7.18.7 y Vitest a 5.1.2; Vite permanece en 7.3.8. Sin `--force` ni `--legacy-peer-deps`.
- Operador confirmó `npm ci`, typecheck, lint, 25/25 tests, build, diff --check y ambas auditorías con 0 vulnerabilidades reportadas. Commit `83394b2` subido con package.json y package-lock.json. CI Dashboard [48246310999](https://github.com/AdrianY1997/local-pass/actions/runs/48246310999) aprobada.
- Se alinea engines.node con Vitest 5 y se sincroniza la misma restricción en la raíz del lockfile. CI usa npm ci y audita dependencias completas y de producción; resultado de esta configuración pendiente de nueva ejecución.
- ESLint 9.39.5 emite aviso de deprecación; actualización de tooling pendiente, no se cambia en este lote.
- Backend systemd activo y health correcto según el operador. Pendiente: prueba del proxy real y flujos de navegador. PR #1 permanece Draft.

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
