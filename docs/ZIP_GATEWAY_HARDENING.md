# ZIP y gateway — endurecimiento

Estado: CI de GitHub Actions aprobada en la rama `hardening/zip-gateway-validation`; validación manual en WSL2 pendiente.

## Cambios

- La extracción lee cada entrada en bloques limitados. Los errores de lectura ZIP (incluido CRC inválido) se clasifican como 400; los errores reales de escritura en disco siguen siendo 500.
- Las colisiones entre rutas de archivo/directorio y los nombres duplicados se rechazan como ZIP inválido.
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

## Validación requerida en WSL2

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

Esperado: 17 pruebas en total (7 existentes + 10 nuevas). GitHub Actions ya aprobó formato, compilación, 17 tests, Clippy, build y smoke HTTP en el commit de la rama. Repetirlo en WSL2; si alguna prueba falla, no fusionar.

Después ejecutar el smoke test con el servidor en ejecución y comprobar despliegue, historial, ZIP rechazado, autenticación y rollback. Confirmar que el gateway sigue sirviendo la versión activa. No se añaden dependencias ni cambios a endpoints, JSON o puertos.

## Límites pendientes

Estas pruebas no prueban un apagón real, fsync, recuperación de staging, lock multiproceso, límites de tiempo HTTP ni cuota de disco acumulada. Siguen abiertos en `docs/GAPS.md`.
