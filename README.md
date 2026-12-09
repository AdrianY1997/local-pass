# Local PaaS — v0.1.0 experimental

Prototipo de plataforma de despliegue autohospedada en Rust. El nombre es provisional.
Diseñado para Linux/WSL2 y pruebas locales de un solo administrador.

## Estado real

- API HTTP en `127.0.0.1:8080` y gateway estático en `127.0.0.1:8081`.
- Publicación manual de ZIP con `index.html` en la raíz, versiones independientes, historial y rollback.
- Selección de sitio por `Host: <site>.localhost:8081`.
- Activación por reemplazo atómico del puntero `current` en el sistema de archivos Linux.
- Token de administrador, límites de ZIP (32 MiB comprimidos, 128 MiB expandidos, 5000 entradas), extracción por streaming, validación de rutas y rechazo de enlaces simbólicos/archivos especiales.
- **Endurecimiento ZIP y durabilidad integrados:** ZIP 9.0.5, rechazo de entradas duplicadas, recuperación fail-closed, lock multiproceso y fsync. PR #4 validado en WSL2 (27/27) y CI.
- **GAP-005 integrado en main:** cuotas de 512 MiB/sitio y 10 GiB/host, reserva de 1 GiB, retención de hasta cinco releases, GC manual/automático y endpoints de uso. CI y WSL2 36/36, fmt/check/Clippy y smoke aprobados.
- **GAP-010 integrado:** servicio systemd con usuario dedicado, credencial protegida, apagado graceful e instalador. CI y smoke completo de restart/stop/start y persistencia aprobados en WSL2.
- **GAP-009 cerrado con alcance acotado:** Host allowlist, Origin same-origin, Bearer con `subtle`, rate limit y timeouts; CI 39/39 y `security-smoke.sh`, deploy/gateway y systemd validados en WSL2.
- **No apto para Internet:** HTTP sin TLS, sin autenticación multiusuario, sin backups ni endurecimiento de producción. El rate limit actual es global y local, no distribuido. No abrir puertos del router/firewall. Los límites de almacenamiento son defaults fijos del prototipo. No ejecuta builds ni código de los ZIP. No hay Docker, GitHub App ni SSR en el backend. El dashboard experimental se integra por separado. No soporta fallback SPA, URLs de versiones públicas ni deploy previews aún.

## WSL2 (Ubuntu)

Desde PowerShell, `wsl -l -v` permite comprobar que Ubuntu usa WSL2. Si todavía no tienes Ubuntu, `wsl --install -d Ubuntu` (puede requerir reiniciar).

Descomprime el proyecto en el filesystem Linux (por ejemplo `~/projects/local-paas`), no en `/mnt/c`.

Dentro de Ubuntu:

```bash
sudo apt update
sudo apt install -y build-essential curl unzip zip jq openssl ca-certificates
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
cd ~/projects/local-paas
umask 077
[ -s .paas-token ] || openssl rand -hex 32 > .paas-token
export PAAS_TOKEN="$(cat .paas-token)"
cargo test
cargo run
```

En otra terminal WSL, dentro del proyecto:

```bash
export PAAS_TOKEN="$(cat .paas-token)"
curl -fsS http://127.0.0.1:8080/health
bash scripts/smoke.sh
(cd examples/site && zip -q -r /tmp/local-paas-demo.zip .)
curl -fsS -H "Authorization: Bearer $PAAS_TOKEN" \
  -H 'Content-Type: application/zip' \
  --data-binary @/tmp/local-paas-demo.zip \
  http://127.0.0.1:8080/sites/demo/deployments | jq
```

Abre `http://demo.localhost:8081/` desde Windows. Si el navegador no resuelve el subdominio, comprueba desde WSL:

```bash
curl --resolve demo.localhost:8081:127.0.0.1 http://demo.localhost:8081/
```

Y desde PowerShell, prueba `curl.exe --resolve demo.localhost:8081:127.0.0.1 http://demo.localhost:8081/`. Si falla únicamente en Windows, revisa el reenvío de localhost de WSL y los conflictos de puertos. No abras puertos del router ni del firewall para este prototipo.

## API

| Método | Ruta | Autenticación |
| --- | --- | --- |
| GET | `/health` | No |
| POST | `/sites/{site}/deployments` | Bearer token; body ZIP |
| GET | `/sites/{site}/deployments` | Bearer token |
| POST | `/sites/{site}/rollback/{release}` | Bearer token |
| GET | `/usage` | Bearer token; uso global y por sitio |
| POST | `/gc` | Bearer token; ejecuta recolección manual |
| GET | `/api/v1/projects` | Bearer token; catálogo paginado de proyectos |
| GET | `/api/v1/projects/{slug}` | Bearer token; detalle y estado filesystem |
| PATCH | `/api/v1/projects/{slug}` | Bearer token; editar display_name/description |

Los nombres de sitio usan letras minúsculas ASCII, dígitos y guiones. Las versiones son UUID.

Persistencia en `data/` (o ruta `PAAS_DATA_DIR`). El catálogo SQLite vive en `catalog.sqlite3`, usa migraciones embebidas y WAL/FULL; al arrancar importa sitios existentes con releases completas sin mover ni reescribir artefactos. El filesystem sigue siendo la autoridad de releases y `current`; SQLite guarda el catálogo y metadatos de presentación:

```text
data/catalog.sqlite3
 data/<site>/current
 data/<site>/releases/<uuid>/index.html
 data/<site>/releases/<uuid>/...
```

La activación cambia el puntero de forma atómica por petición, no por sesión de navegador. La implementación integrada en `main` aplica fsync ordenado, lock exclusivo del directorio de datos y recuperación fail-closed de staging/punteros temporales. GAP-005 añade cuotas y GC: 512 MiB por sitio, 10 GiB global, reserva de 1 GiB libre y retención de hasta cinco releases. GC preserva activa, pendiente y archivos abiertos por el gateway; los punteros ausentes o inválidos hacen que GC preserve todas las releases del sitio. El historial devuelve UUID ordenados lexicográficamente, no por fecha. El endurecimiento serializa operaciones administrativas de almacenamiento dentro de un único proceso, limita a cuatro las solicitudes administrativas admitidas simultáneamente (503 si se satura) y autentica antes de extraer el cuerpo. Aún gana la última activación efectiva; no hay garantía de orden de llegada. El gateway sirve releases inmutables. El GC toma un lease exclusivo coordinado con los leases de lectura del gateway. Para conservar el estado, copia `data/` con el servicio detenido. `.paas-token` es un secreto, no lo publiques en Git.

## Dashboard experimental

Consultar `apps/dashboard/README.md` para usar el dashboard local con el catálogo de GAP-011. Mantener Vite y API en loopback; integración manual pendiente.

## Próximo paso

Consultar `docs/ROADMAP.md`. Mantener documentación, decisiones y estado de cada fase en el repositorio desde el primer commit.
