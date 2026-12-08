# Instalación y operación con systemd

Estado: GAP-010 y la integración systemd de GAP-007 validados en WSL2. La prueba manual confirmó instalación, usuario dedicado, autenticación, restart, stop/start y persistencia; ver `docs/VALIDATION_LOG.md`.

## Qué instala

- Binario release en `/usr/local/bin/local-paas`.
- Unidad `local-paas.service`, habilitada al arranque.
- Usuario y grupo de sistema `local-paas`, sin shell interactivo.
- Datos persistentes en `/var/lib/local-paas/deployments`.
- Catálogo SQLite en `/var/lib/local-paas/deployments/catalog.sqlite3`; el servicio crea y actualiza la base con permisos privados. Las migraciones están embebidas en el binario.
- Token de administrador en `/etc/local-paas/api-token`, propiedad root y modo 0600.
- systemd entrega el token al proceso mediante `LoadCredential=`; el secreto no se escribe en el archivo de unidad ni en variables de entorno persistentes.
- API y gateway continúan enlazados exclusivamente a loopback: puertos 8080 y 8081.

La aplicación acepta `CREDENTIALS_DIRECTORY/api-token` cuando systemd suministra credenciales. Para desarrollo manual sigue aceptando `PAAS_TOKEN`.

## Instalar en Ubuntu / WSL2

Detén primero cualquier `cargo run` que esté ocupando los puertos o el directorio de datos.

Desde la raíz del repositorio:

```bash
cargo fmt --all -- --check
cargo check --locked
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo build --release --locked
sudo bash scripts/install-systemd.sh
```

El instalador conserva el token si ya existe, crea uno aleatorio si no existe y no copia ni elimina datos de otras ubicaciones.

**Importante sobre los datos existentes:** el servicio usa `/var/lib/local-paas/deployments`. No migra automáticamente `/opt/local-paas/deployments` ni el directorio `data/` del proyecto. Antes de migrar datos, detén todas las instancias, haz una copia de seguridad y revisa propietario/permisos; el proceso dedicado debe poder escribir en el directorio configurado.

## Comandos de administración

```bash
sudo systemctl status local-paas
sudo systemctl start local-paas
sudo systemctl stop local-paas
sudo systemctl restart local-paas
sudo systemctl is-enabled local-paas
sudo journalctl -u local-paas -f
sudo journalctl -u local-paas -n 100 --no-pager
```

Consultar el token para usar la API:

```bash
export PAAS_TOKEN="$(sudo cat /etc/local-paas/api-token)"
curl --noproxy '*' -fsS \
  -H "Authorization: Bearer $PAAS_TOKEN" \
  http://127.0.0.1:8080/usage | jq
```

## Prueba de reinicio y persistencia

Con el binario y servicio instalados, ejecuta:

```bash
sudo bash scripts/systemd-smoke.sh
```

El script verifica que el servicio se ejecute como `local-paas`, ejecuta el smoke normal, reinicia el servicio, lo detiene y vuelve a iniciarlo. Comprueba que el mismo release activo y el gateway sobreviven a ambos ciclos. Antes de empezar limpia el contador histórico de `StartLimitBurst` para que varios intentos manuales seguidos no bloqueen la prueba; no cambia los límites configurados en la unidad. Los errores de conexión transitorios durante el apagado esperado se silencian.

## Apagado limpio

systemd envía SIGTERM. Los dos servidores HTTP esperan a que terminen las peticiones en curso mediante graceful shutdown; después el proceso sale y libera el lock exclusivo del directorio de datos. `TimeoutStopSec=45s` limita el tiempo de espera antes de que systemd fuerce la terminación.

## Seguridad y alcance

La unidad aplica usuario dedicado, credenciales systemd, filesystem de sistema de solo lectura, directorio de estado explícito, `NoNewPrivileges`, sin capabilities, `PrivateTmp` y restricciones de familias de sockets. No se habilita `PrivateNetwork`, porque el gateway y la API deben permanecer accesibles desde el host por loopback.

Esto no convierte el prototipo en un servicio seguro para Internet ni en un entorno multiusuario. No abrir puertos en el router/firewall. TLS, rate limits, timeouts HTTP, backups y hardening de red siguen pendientes en GAP-009. WSL2 sirve para probar la unidad, no como host de producción 24/7.
