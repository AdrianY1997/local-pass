# Local PaaS Dashboard

React + TypeScript + Vite. Prototipo local de un operador, conectado al catálogo SQLite de GAP-011.

- Login: health público y listado autenticado, sin sitio de prueba.
- Catálogo paginado, filtro de páginas cargadas, estado real y metadatos editables.
- Historial, publicación ZIP y rollback siguen usando la API legacy.
- Token solo en memoria; no se guarda ni se envía a dominios externos.
- Los módulos futuros permanecen identificados como tales.

## WSL2

El backend systemd debe estar activo en 127.0.0.1:8080. Node.js 22.12+ de la rama 22 LTS recomendado; Vitest 5 exige `^22.12.0 || ^24.0.0 || >=26.0.0`.

    npm ci
    npm run typecheck
    npm run lint
    npm test
    npm run build
    npm audit
    npm audit --omit=dev
    npm run dev

Abrir http://127.0.0.1:5173. Introducir el token local manualmente; no guardarlo en .env. `npm run preview` usa 127.0.0.1:4173 después del build.

El prefijo de transporte /api se elimina una sola vez en el proxy: /api/health → /health; /api/api/v1/projects → /api/v1/projects. Se verifica Host y Origin originales antes de reescribirlos al destino fijo 127.0.0.1:8080. No se habilita CORS abierto ni se cambian los controles Rust. No publicar fuera de loopback.

El filtro no busca en páginas aún no cargadas; usar Cargar más. La descripción y el nombre se pueden limpiar con cadenas vacías. El slug permanece inmutable. Un error de consulta no equivale a un catálogo vacío.

Validación WSL2 confirmada por el operador (2026-12-09, f8fcd19): proxy HTTP 8/8, lectura 8/8, escritura 16/16, recuperación 6/6, persistencia tras restart. Rollback confirmado tras refrescar caché. Pendientes: timeout de mutaciones, catálogo vacío y más de 25 proyectos en UI, preview HTTP y robustez ante PATCH concurrentes/resultados inciertos. No repetir automáticamente operaciones mutantes. Ver docs/FRONTEND_IMPLEMENTATION.md.
