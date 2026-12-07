# Local PaaS Dashboard

Prototipo React + TypeScript + Vite para la API Rust/Axum v0.1.

## Alcance funcional

- Acceso con token administrativo introducido manualmente.
- Comprueba GET /health y después valida el token consultando el historial de un sitio.
- Abre sitios por nombre; los nombres conocidos se guardan localmente en el navegador.
- Consulta la versión activa y el historial real.
- Publica ZIP como cuerpo binario (application/zip).
- Confirma rollback y vuelve a consultar el historial.
- Incluye estados de carga, vacío, 401, 404, errores de servidor, desconexión y respuesta incierta.
- Las pantallas de integraciones, infraestructura y configuración avanzada son vistas anticipadas etiquetadas como Demo/Futuro.

## Requisitos

- Node.js 20.19+.
- Backend Local PaaS ejecutándose en 127.0.0.1:8080.
- Gateway estático en 127.0.0.1:8081.

## Desarrollo local (Ubuntu / WSL2)

En una terminal, inicia el backend siguiendo README.md de la raíz. No copies el token al frontend ni a archivos .env.

En otra terminal:

    cd apps/dashboard
    cp .env.example .env
    npm install
    npm run dev

Abre http://127.0.0.1:5173. El servidor Vite escucha únicamente en loopback y reenvía /api/* a http://127.0.0.1:8080/*; no requiere habilitar CORS en Rust.

En la pantalla de acceso pega el token administrativo. El campo de sitio sirve para validar autorización: un 404 del historial significa que el token fue aceptado, pero el sitio consultado aún no existe.

## Validaciones

    npm run typecheck
    npm run lint
    npm test
    npm run build

## Seguridad y limitaciones

- El token vive solo en memoria React; recargar la pestaña requiere volver a introducirlo.
- No se usa localStorage, sessionStorage, URL, logs ni fixtures para credenciales.
- localStorage guarda únicamente nombres de sitios conocidos y el tema visual.
- No existe endpoint para listar todos los sitios; la lista local no es un inventario del servidor.
- La API no devuelve fechas, duración, autor, commit, logs, métricas ni eventos en vivo. El dashboard no los inventa.
- El cliente valida extensión y tamaño comprimido del ZIP. El servidor valida index.html, tamaño expandido, entradas y rutas.
- Si un POST termina en timeout o desconexión, el dashboard consulta el historial y no repite el despliegue automáticamente.
- La interfaz y el backend deben permanecer en loopback. No expongas el prototipo ni el gateway a Internet.
- Para servir el build fuera de Vite hace falta configurar un proxy same-origin /api hacia Rust; no se habilita CORS abierto.

## Estado

Prototipo inicial. La integración real debe verificarse en WSL2 contra el backend en ejecución antes de considerarse aceptada.
