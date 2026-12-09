# Local PaaS — Diseño UX/UI y desarrollo frontend

**Versión 1.0 · 7 de diciembre de 2026**  
Documento para diseño e implementación. Repositorio: [AdrianY1997/local-pass](https://github.com/AdrianY1997/local-pass). Nombre comercial, marca y logotipo aún por definir.

## 1. Visión del producto

Diseñar e implementar una consola web de gestión de aplicaciones, inspirada en la claridad de Netlify y Vercel y la amplitud operativa de Railway. Debe tener identidad propia, ser rápida, profesional y permitir operar un servidor sin recurrir constantemente a la terminal.

Local PaaS (nombre de trabajo) es una plataforma self-hosted con backend Rust, Axum y Tokio. Se desarrolla en Ubuntu 24.04 / WSL2 con Docker Engine disponible, y se migrará a Linux dedicado. El núcleo v0.1 pasó cargo check, dos pruebas unitarias y el smoke test de despliegue, historial, rechazo de ZIP, autenticación y rollback.

| Ahora: integración real | Después: diseño anticipado |
|---|---|
| Hosting estático por ZIP; historial de versiones; activación y rollback; health de API; token administrativo. | Proyectos persistentes, GitHub, builds aislados, Docker, dominios y TLS, secretos, logs, recursos, equipos y nodos. |

**Usuarios:** administrador de infraestructura y desarrollador que despliega sus propias aplicaciones. En el MVP es un único operador. El producto debe contestar tres preguntas en segundos: ¿qué está publicado?, ¿funciona?, ¿qué puedo hacer si algo falla?

Principios:
- Primero los proyectos y sus despliegues; infraestructura y configuración en segundo plano.
- Operaciones peligrosas explícitas, estados verificables y recuperación fácil.
- Sin métricas inventadas ni acciones aparentes: distinguir demo, disponible y no implementado.

## 2. Arquitectura de información

La navegación debe crecer con el producto sin obligar a cambiar la estructura base del dashboard.

| Ruta propuesta | Pantalla y propósito | Entrega |
|---|---|---|
| `/login` | Acceso local con token; estado de conexión. | MVP |
| `/` | Resumen de API, sitios conocidos, últimas acciones verificables. | MVP parcial |
| `/projects` | Buscar/abrir sitios; crear mediante primer ZIP. | MVP parcial |
| `/projects/:site` | Resumen, enlace público, versión activa, acción de desplegar. | MVP |
| `/projects/:site/deployments` | Historial, detalle por UUID, rollback y errores. | MVP |
| `/projects/:site/settings` | Configuración, dominios, secretos y variables. | Futuro |
| `/integrations` | Conectar GitHub, repositorios y webhooks. | Futuro |
| `/infrastructure` | Nodos, contenedores, CPU/RAM/disco, servicios. | Futuro |
| `/settings` | Preferencias; usuarios, permisos y auditoría posteriores. | Parcial / futuro |

### Shell de aplicación

Sidebar izquierda de 232–256 px en escritorio, colapsable, con marca, proyectos, integraciones e infraestructura; los módulos futuros no ejecutan acciones. Topbar con breadcrumb, estado de conexión, selector de tema y sesión. Área central con título, contexto y CTA primario; filtros cerca de tablas. En móvil, navegación tipo drawer y acciones accesibles sin hover.

### Wireframe de referencia — lista de proyectos

```text
Local PaaS          | Proyectos / Nuevo despliegue
Resumen             | Conexión API: operativa | Modo local
Proyectos •         | Buscar sitio... [Abrir por nombre] [+ Desplegar ZIP]
Integraciones       |
Infraestructura     | demo       Activa       Abrir ↗
Configuración       | release: 3c4…            Ver despliegues
                    |
                    | Sitios conocidos localmente; sin listado global aún.
```

Boceto de jerarquía, no un diseño final ni datos reales. Las rutas del frontend no son rutas del backend.

### Comportamiento responsive

Diseñar a 1440, 1024 y 390 px. A 1024 px compactar sidebar; en 390 px apilar tarjetas, convertir filas en fichas y mantener acciones esenciales visibles. Tablas y logs pueden tener scroll horizontal propio, no de toda la página.

## 3. Flujos esenciales del MVP

El primer entregable debe funcionar sobre el backend existente, incluso antes de que haya catálogo de proyectos o base de datos.

| Flujo | Interacción requerida |
|---|---|
| 01 · Conectar | Introducir token en campo de contraseña; probar `/health`; validar autorización con una consulta de historial. Salud de API no equivale a autenticación. Si aún no hay sitio, distinguir 404 de 401 y explicar el paso siguiente. |
| 02 · Primer despliegue | Elegir nombre de sitio y ZIP, validar formato y tamaño; mostrar URL prevista; confirmar “Publicar”. Enviar el ZIP como cuerpo binario; bloquear doble envío. Mostrar UUID y URL solo tras respuesta exitosa. |
| 03 · Ver sitio | Mostrar versión activa desde `current`, enlace externo a la aplicación y copiar URL. Consultar historial al abrir/recargar. Si no existe, ofrecer primer despliegue. |
| 04 · Actualizar | Subir nuevo ZIP sobre el mismo sitio. Mantener la última versión activa visible durante la operación. Si falla, refrescar historial y mostrar el error real; no afirmar que el estado cambió. |
| 05 · Rollback | Seleccionar versión inactiva, mostrar UUID actual y objetivo, explicar que cambia la publicación activa. Confirmar, ejecutar y refrescar historial. Deshabilitar rollback sobre la versión activa. |
| 06 · Recuperar conexión | Si API inaccesible o token inválido, mostrar estado separado, conservar contexto no sensible y permitir reintentar. No repetir automáticamente POST; consultar historial primero. |

### Estados obligatorios

Diseñar pantalla normal, vacía, carga, error de validación, 401, 404, fallo de servidor, desconexión y respuesta incierta tras timeout. Durante carga inicial usar skeleton; en acciones usar progreso indeterminado si no hay medición real. Los mensajes deben explicar qué ocurrió y cómo continuar.

### Detalle de un despliegue

Cabecera con nombre del sitio, UUID abreviado con copia del identificador completo, indicador de versión activa/inactiva, URL del sitio y acción de rollback. Historial en tabla con resaltado de la versión actual. No mostrar fecha, duración, autor, commit ni orden cronológico sin datos del backend.

**Regla de negocio:** el ZIP debe contener `index.html` en la raíz; máximo 32 MiB comprimidos, 128 MiB expandidos y 5.000 entradas. Los límites de contenido se verifican en el servidor.

## 4. Diseño de la plataforma futura

Diseñar estas vistas en alta fidelidad como alcance de producto, no como funcionalidades ya disponibles. Implementarlas solo tras acordar sus contratos.

| Módulo | Pantallas / contenido | Acciones esperadas |
|---|---|---|
| Dashboard | Proyectos activos, salud, uso de recursos, actividad y alertas; separar host y app. | Abrir proyecto, filtrar alertas. |
| Nuevo proyecto | Asistente: ZIP, GitHub o imagen; framework, rama, build, directorio, puerto, recursos. | Validar configuración y desplegar. |
| Deployments | Timeline, commit, ambiente, tiempos, estados, artefactos, preview. | Reintentar, cancelar, promover, rollback. |
| Logs | Build/runtime; búsqueda, niveles, timestamps, seguimiento en vivo. | Pausar autoscroll, copiar, descargar. |
| Dominios y TLS | Dominio, DNS esperado, verificación, estado de certificado, vencimiento. | Añadir, verificar, renovar según capacidad. |
| Variables y secretos | Nombre, ambiente, alcance; valor enmascarado, sin exposición por defecto. | Crear, rotar y eliminar con confirmación. |
| Servicios y recursos | Contenedores, bases de datos, volúmenes, salud, consumo y límites. | Reiniciar, detener, respaldar/restaurar. |
| GitHub / equipos | Instalación GitHub App, repos permitidos, eventos; miembros y roles futuros. | Conectar, desconectar, invitar, revocar. |

### Máquina de estados futura

En cola → Compilando → Publicando → Verificando → Activo. Alternativas: Fallido, Cancelado y Archivado. Separar estado del despliegue, del runtime, del dominio y de la API. Un build fallido no debe confundirse con una caída de la versión que está sirviendo tráfico.

### Vista de proyecto: pestañas

Resumen · Despliegues · Logs · Dominios · Variables · Configuración.

La vista central prioriza enlace público, estado, versión activa, último evento y acciones relevantes; las pestañas no disponibles se identifican como futuras en prototipos.

Todos los gráficos, logs y datos de ejemplo deben llevar una etiqueta “Demo” en el modo de prototipo.

## 5. Sistema visual y componentes

Dirección creativa propuesta: consola técnica contemporánea, sobria, de alta densidad controlada. No copiar una marca existente.

| Token | Tema claro | Tema oscuro |
|---|---|---|
| Fondo / superficie | #F6F8FB / #FFFFFF | #0B1220 / #111B2B |
| Texto / secundario | #102039 / #526174 | #E7EDF5 / #A9B7C8 |
| Borde | #DCE3EC | #2A384C |
| Acento / acción | #176B70 | #50C9BE |
| Éxito / alerta / error | #18734B / #925B0A / #B42332 | #55D99A / #F4BE62 / #FF8590 |

Paleta inicial editable. Validar contraste de cada combinación de texto, icono, borde y fondo; no usar estos colores sin comprobación.

### Tipografía, espaciado y jerarquía

Inter o una sans de sistema; JetBrains Mono o monospace de sistema para UUID, logs y comandos. Escala de 12 / 14 / 16 / 20 / 24 / 32 px. Base 14–16 px; espaciado en múltiplos de 4 y 8; radios 6–10 px. Sombras discretas, bordes sutiles y sin gradientes decorativos. Tema claro y oscuro, preferencia inicial del sistema.

### Biblioteca de componentes

AppShell, Sidebar, Breadcrumb, PageHeader, Button, IconButton, Input, Select, Tabs, StatusBadge, ProjectCard, DataTable, FileDropzone, CopyField, EmptyState, Skeleton, Alert, Toast, Dialog, Drawer, ErrorBoundary, LogViewer y MetricCard (futuros). Iconos de estilo Lucide, no iconos como único medio de comunicar estado.

### Interacción y accesibilidad

Objetivo WCAG 2.2 AA: navegación por teclado, foco visible, nombres accesibles, orden de tabulación, contraste suficiente y reducción de movimiento. Confirmaciones con foco inicial seguro y retorno al elemento de origen. Los cambios de estado deben anunciarse sin desplazar el foco. No ocultar acciones críticas detrás de hover.

### Tono y microcopy

Español inicial, preparado para inglés mediante i18n; texto técnico claro y breve. Usar “Publicar versión”, “Restaurar versión” y “No se pudo conectar”. En errores, conservar el mensaje técnico como detalle expandible sin filtrar tokens. Evitar “Algo salió mal” sin una acción concreta.

## 6. Integración técnica y entrega

La interfaz debe poder conectarse a Rust sin reescribir su capa de presentación. Se conservan los endpoints legacy v0.1 y se añade un contrato versionado `/api/v1` para el catálogo de proyectos.

| API v0.1 | Contrato disponible |
|---|---|
| `GET /health` | Sin autenticación → `{status: "ok"}`. |
| `POST /sites/{site}/deployments` | Bearer; Content-Type: application/zip; body binario → `{site, release, url}`. |
| `GET /sites/{site}/deployments` | Bearer → `{site, current, releases: string[]}`. UUID ordenados lexicográficamente, no por fecha. |
| `POST /sites/{site}/rollback/{id}` | Bearer → `{site, current}`. id = UUID canónico. |
| `GET /usage` | Bearer → `{host_used_bytes, host_quota_bytes, free_bytes, reserved_free_bytes, max_site_storage_bytes, max_retained_releases, sites[]}`. |
| `POST /gc` | Bearer → `{removed_releases, freed_bytes, host_used_bytes, host_quota_bytes, host_over_quota, over_quota_sites[]}`. |

### Catálogo versionado — GAP-011

| Método | Ruta | Contrato |
|---|---|---|
| `GET` | `/api/v1/projects?limit=25&cursor=slug` | Bearer → `{items: Project[], pagination: {limit, next_cursor}}`. Orden lexicográfico estable por slug; límite por defecto 25, máximo 100. |
| `GET` | `/api/v1/projects/{slug}` | Bearer → `{project: Project}`; 404 si no está en el catálogo. |
| `PATCH` | `/api/v1/projects/{slug}` | Bearer + JSON parcial `{display_name?, description?}` → `{project: Project}`. Enviar cadena vacía para limpiar un campo. |

`Project` contiene `slug`, `display_name`, `description`, `created_at_unix_ms`, `updated_at_unix_ms`, `status` (`active` o `offline`), `current_release`, `release_count`, `used_bytes` y `url` (null si no hay release activa). Las marcas de tiempo son milisegundos Unix. El estado, la release activa y el uso se calculan desde el filesystem; SQLite almacena el catálogo y los metadatos.


API: `127.0.0.1:8080`; gateway: `http://{site}.localhost:8081/`. La API `/usage` y la acción `/gc` forman parte del lote GAP-005; el dashboard puede mostrar bytes usados/cuota y ofrecer “Ejecutar limpieza” con confirmación. Nombre de sitio: 1–63 caracteres ASCII minúsculos, números y guiones; sin guion inicial/final. La paginación del catálogo usa cursor de slug, no offsets. Respuestas de error pueden ser texto plano, no siempre JSON.

### Implementación propuesta

React + TypeScript + Vite; React Router; TanStack Query para caché y estados de red; Tailwind CSS y componentes accesibles como Radix/shadcn (opciones, no dependencias obligatorias). Estructura por features, cliente API tipado y validación de respuestas; adaptadores real y mock separados. Proxy de desarrollo mismo origen hacia Rust (sin CORS abierto); para producción acordar gateway y sesión segura.

El token se introduce manualmente y se mantiene solo en memoria durante el MVP; nunca en código, URL, localStorage, logs ni fixtures. El catálogo se crea automáticamente tras el primer despliegue y reconcilia sitios existentes al arrancar. No existe login multiusuario ni SSE. Los timestamps del catálogo son metadatos; no implican métricas históricas. No usar datos de ejemplo en modo real.

### Entregables del especialista

- Figma editable con componentes, tokens, variantes y prototipo navegable.
- Diseño de escritorio y móvil de MVP y vistas futuras.
- Código React/TS en `apps/dashboard/` si se contrata implementación, con README, `.env.example` sin secretos, mocks y pruebas de flujo.
- Inventario de necesidades del backend y decisiones de diseño; no modificar Rust sin coordinación.

### Criterios de aceptación

MVP:
- Conexión, despliegue ZIP, historial, enlace público y rollback comprobados con API real en WSL2.
- Errores y estados vacíos verificables; sin acciones falsas, sin secretos expuestos, navegación por teclado y responsive.
- Build, lint, typecheck y pruebas reproducibles; capturas de pantallas y registro de limitaciones.

Futuro: prototipo navegable y claramente etiquetado.

**Alcance pendiente de aprobación:** identidad visual, librerías UI, idioma secundario, modelo de sesión y APIs nuevas.

**Referencia técnica:** [src/main.rs](../src/main.rs) y [README.md](../README.md) del código inicial v0.1. Este brief conserva el alcance de la versión Word; cualquier cambio posterior del backend debe contrastarse con el contrato antes de implementar.



### Actualización de integración MVP

El catálogo GAP-011 sustituye la lista local y permite autenticar sin slug de prueba. El filtro se aplica a páginas cargadas; los metadatos se editan en el resumen. Los endpoints legacy de historial, ZIP y rollback permanecen. El transporte Vite elimina solo su prefijo /api, por lo que /api/api/v1/projects llega a /api/v1/projects. Se comprueban Host y Origin originales antes de reescribir al upstream fijo. El wireframe y flujo v0.1 anteriores se conservan como diseño histórico.
