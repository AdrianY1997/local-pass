# Local PaaS — v0.1.0 experimental

Prototipo de plataforma de despliegue autohospedada en Rust. El nombre es provisional.
Diseñado para Linux/WSL2 y pruebas locales de un solo administrador.

## Estado real

- API HTTP en `127.0.0.1:8080` y gateway estático en `127.0.0.1:8081`.
- Publicación manual de ZIP con `index.html` en la raíz, versiones independientes, historial y rollback.
- Selección de sitio por `Host: <site>.localhost:8081`.
- Activación por reemplazo atómico del puntero `current` en el sistema de archivos Linux.
- Token de administrador, límites de ZIP (32 MiB comprimidos, 128 MiB expandidos, 5000 entradas), extracción por streaming, validación de rutas y rechazo de enlaces simbólicos/archivos especiales.
- **Base v0.1 y endurecimiento ZIP/gateway validados en Ubuntu/WSL2 (7 dic 2026):** 17/17 pruebas, fmt, check, Clippy con `-D warnings`, smoke deploy/history/rejected archive/auth/rollback y rechazo de Host con puerto incorrecto. Consultar `docs/VALIDATION_LOG.md` y `docs/GAPS.md`.
- **No apto para Internet:** HTTP sin TLS, sin cuotas acumuladas, backups, autenticación multiusuario, rate limits ni endurecimiento de producción. No ejecuta builds ni código de los ZIP. No hay Docker, GitHub, SSR ni dashboard todavía. No soporta fallback SPA, URLs de versiones públicas ni deploy previews aún.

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

Los nombres de sitio usan letras minúsculas ASCII, dígitos y guiones. Las versiones son UUID.

Persistencia en `data/` (o ruta `PAAS_DATA_DIR`):

```text
data/<site>/current
 data/<site>/releases/<uuid>/index.html
 data/<site>/releases/<uuid>/...
```

La activación cambia el puntero de forma atómica por petición, no por sesión de navegador. La implementación integrada en `main` aplica fsync ordenado, lock exclusivo del directorio de datos y recuperación fail-closed de staging/punteros temporales. CI (22/22) y validación manual WSL2 de exclusión multiproceso y reinicio normal aprobadas. Ningún test unitario sustituye una prueba real de corte eléctrico. No se borran versiones; monitoriza el espacio usado. El historial devuelve UUID ordenados lexicográficamente, no por fecha. El endurecimiento serializa operaciones administrativas de almacenamiento dentro de un único proceso, limita a cuatro las solicitudes administrativas admitidas simultáneamente (503 si se satura) y autentica antes de extraer el cuerpo. Aún gana la última activación efectiva; no hay garantía de orden de llegada ni protección multiproceso. El gateway sigue sirviendo versiones inmutables. Para conservar el estado, copia `data/` con el servicio detenido. `.paas-token` es un secreto, no lo publiques en Git.

## Próximo paso

Consultar `docs/ROADMAP.md`. Mantener documentación, decisiones y estado de cada fase en el repositorio desde el primer commit.
