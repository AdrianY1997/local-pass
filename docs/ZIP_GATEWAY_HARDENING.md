# ZIP y gateway — endurecimiento

Estado: CI de GitHub Actions y validación manual en WSL2 aprobadas el 7 de diciembre de 2026. PR #2 queda listo para revisión.

## Cambios

- La extracción lee cada entrada en bloques limitados. Los errores de lectura ZIP (incluido CRC inválido) se clasifican como 400; los errores reales de escritura en disco siguen siendo 500.
- Las colisiones entre rutas de archivo/directorio se rechazan como ZIP inválido.
- Se conservan los límites existentes: 32 MiB comprimidos, 128 MiB expandidos y 5.000 entradas.
- Se rechazan rutas no contenidas, enlaces simbólicos y tipos de archivo especiales.
- El gateway parsea la cabecera Host como una autoridad HTTP completa, rechaza userinfo, puertos distintos de 8081 y valores de puerto malformados, y exige un nombre de sitio exacto bajo `.localhost`.
- No se confía en `X-Forwarded-Host`; el gateway debe permanecer ligado a loopback hasta diseñar una configuración explícita de proxy confiable.

## Regresiones añadidas

1. ZIP no válido.
2. `index.html` fuera de la raíz.
3. Colisión entre un archivo y una ruta hija que requeriría tratarlo como directorio.
4. Entrada symlink Unix.
5. Archivo especial Unix.
6. CRC central incorrecto (respuesta de cliente).
7. Tamaño expandido declarado por encima del límite.
8. Más de 5.000 entradas, rechazadas antes de extraer.
9. Host local exacto servido correctamente.
10. Host ambiguo, userinfo, puerto inesperado o puerto malformado rechazados.

La suite previa mantiene las pruebas de traversal, autenticación temprana, concurrencia, activación fallida y rollback. Total esperado: 17 pruebas (7 previas + 10 nuevas).

## Validación ejecutada en WSL2

```bash
git fetch origin
git switch hardening/zip-gateway-validation
git pull --ff-only origin hardening/zip-gateway-validation

cargo fmt --all
cargo fmt --all -- --check
cargo check --locked
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
```

Resultado del operador: formato, compilación, 17/17 pruebas y Clippy con `-D warnings` aprobados. `scripts/smoke.sh` correcto (`smoke-1796687533-25037`). El gateway rechazó `Host` con puerto 8080 mediante HTTP 404. GitHub Actions también aprobó formato, compilación, 17 tests, Clippy, build y smoke HTTP.

El smoke test comprobó despliegue, historial, ZIP rechazado, autenticación y rollback. No se añaden dependencias ni cambios a endpoints, JSON o puertos.

## Límites pendientes

- Estrés de ZIP grandes y semántica de nombres duplicados: GAP-012.
- Corte eléctrico, fsync, recuperación de staging y lock multiproceso: GAP-004.
- Timeouts y cuota de disco acumulada: GAP-005/GAP-009.
