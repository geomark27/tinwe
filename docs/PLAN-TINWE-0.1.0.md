# Plan de entrega de TINWE v0.1.0 y v0.2.0

**Meta.** Publicar TINWE como herramienta abierta al público, con marca propia y sin relación con R2D2 ni con ninguna empresa. Debe reducir videos e imágenes sin perder archivos previos y decir de antemano cuánto se puede comprimir sin dañar la calidad.

**Punto de partida (31/12/2026).** El cambio de nombre, la versión 0.1.0, el instalador y el filtro del actualizador están en `develop` (`a3f7088`), ya subido. `main` sigue en R2D2 v1.1.1 (`dd75c32`). El tag `v0.1.0` está libre. Con Rust 1.101.0 pasan `fmt`, las 12 pruebas, `clippy` y el `check` para Windows.

Este plan parte de la [propuesta técnica](PROPUESTA-DE-MEJORA.md). Si se contradicen, vale este documento. Las fases van una detrás de otra, sin fechas: al cerrar una empieza la siguiente. Cada casilla se marca al completar la tarea y comprobar el resultado.

## Decisiones tomadas

| Tema | Decisión |
|---|---|
| Prioridad | Proteger los archivos del usuario antes que cualquier otra cosa |
| Entregas | 0.1.0: archivos seguros, compresión inteligente e instalador. 0.2.0: motor separado, GPUI y nuevo diseño |
| Público | Uso general. Sin menciones a compañeros ni a empresas |
| Compresión | La app calcula el ajuste. El usuario no tiene que escribir un peso |
| Meta de reducción | Entre 70 % y 80 % cuando la calidad lo permita. Es una meta, no una promesa |
| Plataformas | Windows y Linux, incluido WSL |
| Interfaz | egui en 0.1.0. GPUI desde 0.2.0 |
| Repositorio | El mismo de R2D2. La numeración de TINWE empieza en `v0.1.0` y los tags anteriores se conservan |
| Firma digital | No habrá. Se documenta como limitación conocida |

| Fase | Entrega | Resultado para avanzar |
|---|---|---|
| [1. Archivos](#fase-1) | 0.1.0 | Ninguna operación pisa ni borra un archivo ajeno |
| [2. Compresión inteligente](#fase-2) | 0.1.0 | La app estima la reducción y la calidad antes de comprimir |
| [3. Publicar 0.1.0](#fase-3) | 0.1.0 | Descarga, instalación y actualización comprobadas |
| [4. Validar GPUI](#fase-4) | 0.2.0 | Una ventana real funciona en Windows, Linux y WSL |
| [5. Separar el motor](#fase-5) | 0.2.0 | `tinwe-media` se prueba sin interfaz |
| [6. Interfaz e identidad](#fase-6) | 0.2.0 | Todo lo que hacía egui funciona en GPUI |
| [7. Publicar 0.2.0](#fase-7) | 0.2.0 | Una instalación de 0.1.0 se actualiza sola |

**Fuera de alcance.** GPU para codificar, H.265 y AV1, perfiles, CLI, recorte, extracción de audio y macOS.

# Entrega 0.1.0

<a id="fase-1"></a>
## Fase 1 · Protección de archivos

**Problema.** Compactor escribe siempre en `{nombre}_comp.mp4` con `-y`. Pisa resultados anteriores y, si falla la segunda pasada, borra esa ruta. Convert busca un nombre libre, pero otra instancia puede ocuparlo antes de escribir.

- [x] Instalar FFmpeg y FFprobe en WSL. Quedaron en `~/.local/bin`, para las pruebas de integración.
- [x] Preparar muestras sintéticas pequeñas: video con audio, video sin audio, JPEG y PNG. La muestra con transparencia se añade en la fase 2.
- [x] Crear `src/output.rs`, sin dependencias de la interfaz, para Compactor y Convert.
- [x] Codificar en un temporal exclusivo por trabajo, en la carpeta de destino y con la extensión correcta. Limitar `-y` a esos temporales. Usar también rutas únicas para los ensayos JPEG y los registros de dos pasadas.
- [x] Publicar sin sobrescribir: reservar el nombre final con `create_new` y renombrar el temporal encima. Si el nombre existe, probar `_2`, `_3`. No usar `rename` sin reserva, porque reemplaza el destino, ni enlaces duros, porque fallan en exFAT.
- [x] Distinguir nombre ocupado, falta de permisos y falta de espacio, con un mensaje para cada caso.
- [x] Comprobar que FFmpeg terminó bien y que el archivo tiene contenido antes de publicarlo. Enviar `Done` con la ruta definitiva.
- [x] Al fallar o cancelar, borrar solo el temporal y la reserva propios. Al cerrar la app, esperar a que el hilo termine esa limpieza.
- [x] Emitir una sola cancelación por trabajo. Antes la enviaban `run_pass` y la cola.
- [x] Usar `-pass:v` en las dos pasadas. Sin `:v`, las versiones de desarrollo recientes de FFmpeg fallan con videos que tienen audio.

**Cierre.** `viaje.mov` y `viaje.mp4`, junto a un `viaje_comp.mp4` previo, producen dos archivos nuevos y el previo conserva sus bytes. Repetir en Convert, con imágenes, con dos instancias a la vez, con una segunda pasada fallida y en una carpeta sin permiso de escritura. Comprobado con pruebas automáticas en Linux y Windows. El detalle está en la [bitácora](bitacora/entries/2026-12-31-feature-proteccion-archivos.md).

<a id="fase-2"></a>
## Fase 2 · Compresión inteligente

**Objetivo.** Al añadir un archivo, mostrar algo como «Se puede reducir cerca de un 74 % sin pérdida visible» y comprimir con ese ajuste.

### Cómo se calcula

El bitrate indica cuánto pesa un video, pero no cuánto se puede quitar: depende de la imagen. Por eso se combinan un cálculo rápido y una medición con muestras, el mismo enfoque que usa `ab-av1`.

1. **Lectura rápida.** FFprobe obtiene duración, resolución, fps, códec, audio y bitrate. Los bits por píxel, `bitrate / (ancho × alto × fps)`, dan una primera pista de si el archivo tiene margen.
2. **Muestras.** Se codifican fragmentos cortos repartidos por el video con un valor de CRF, el ajuste de calidad constante de x264.
3. **Calidad.** Cada muestra se compara con el original mediante VMAF, una nota de 0 a 100 que aproxima la percepción humana.
4. **Búsqueda.** Se ajusta el CRF, con pocos intentos, hasta hallar la mayor reducción que respete la calidad mínima.
5. **Predicción.** El peso de las muestras se proyecta a la duración completa y se suma el audio.

**Regla de decisión.** La calidad manda. Si se llega al 80 % con calidad de sobra, se deja de reducir y se conserva más calidad. Si no se llega al 70 %, se ofrece lo que sí es posible.

| Resultado | VMAF inicial, por calibrar | Mensaje |
|---|---|---|
| Recomendado | 95 o más | «Sin pérdida visible» |
| Aceptable | 90 a 95 | «Pérdida leve» |
| Desaconsejado | Menos de 90 | «Se notará la pérdida», y pide confirmación |
| Sin margen | La salida no pesa menos | «Este archivo ya está optimizado», y no se genera copia |

### Motor de estimación

- [ ] Ampliar FFprobe para leer los datos del paso 1. Hoy solo lee la duración.
- [ ] Crear `src/estimate.rs`, sin dependencias de la interfaz, con la búsqueda y la predicción. Guardar el resultado por archivo para no repetirla.
- [ ] Medir VMAF a la resolución original, también cuando se reduzca a 1080p o 720p.
- [ ] Usar `libvmaf`, presente en el FFmpeg de Windows incluido (9.0 essentials). Si el FFmpeg de Linux no lo trae, usar `ssim` con sus propios umbrales.
- [ ] Limitar las muestras y los intentos. En videos muy cortos, analizar el archivo entero.
- [ ] Comprimir en modo inteligente con el CRF elegido y una sola pasada. Medir el peso real y mostrarlo junto al previsto.

### Imágenes

- [ ] Sustituir el objetivo en MB por la búsqueda de la menor calidad JPEG que respete un SSIM mínimo. Con los 90 MB actuales, casi cualquier foto cabe a la primera y apenas se comprime.
- [ ] Detectar transparencia y conservarla con WebP. Hoy un PNG transparente se convierte en JPEG y la pierde.

### Análisis en segundo plano

- [ ] Mostrar cada fila al instante como «Analizando» y trabajar en una cola secuencial fuera de la ventana. Hoy FFprobe la bloquea al añadir archivos.
- [ ] Ignorar respuestas de filas retiradas. Tratar un archivo dañado como error individual, sin detener a los demás.
- [ ] Permitir cancelar y cerrar durante el análisis, sin dejar procesos ni muestras temporales.
- [ ] Mantener la regla de la [nota sobre la condición de carrera](NOTA-carrera-running.md): solo `Finished` o la desconexión liberan la interfaz.

### Límite exacto, como opción avanzada

Queda plegado y desactivado de inicio, para quien deba cumplir un máximo de subida.

- [ ] Aceptar solo enteros desde 5 MB. Bloquear el inicio y explicar el error si el valor no es válido. Hoy se reemplaza por 90 sin avisar.
- [ ] Usar MB decimales: 1 MB son 1 000 000 bytes. Cambiar el factor 8192 por 8000 en el bitrate y ajustar a la vez etiquetas, `fmt_size` y guía.
- [ ] Reservar audio solo si existe y empezar con un margen del 3 %. Medir el resultado y reintentar como máximo una vez si se excede.
- [ ] Avisar antes de comprimir si ese límite causará una pérdida notable. Si no se puede cumplir, entregar el menor resultado válido con una advertencia.

### Calibración y cierre

- [ ] Calibrar con videos reales y variados: celular, captura de pantalla, mucho movimiento, poca luz y un video ya comprimido. Registrar peso previsto y real, VMAF y tiempo de análisis. La precisión aún no está medida.

| Caso | Resultado esperado |
|---|---|
| Video de celular con bitrate alto | Propone una reducción y el peso real se desvía como máximo un 10 % |
| Video ya comprimido | Avisa que hay poco o ningún margen |
| Predicción poco estable entre muestras | Muestra un rango, no un número exacto |
| PNG transparente | Conserva la transparencia |
| Límite exacto de 5 MB | 5 000 000 bytes cumplen. Un byte más activa el reintento o el aviso |
| 100 videos, uno dañado | La ventana responde y el error queda en su fila |
| Cancelar o cerrar en cada etapa | Sin procesos activos ni archivos parciales |

<a id="fase-3"></a>
## Fase 3 · Publicar TINWE 0.1.0

### Presentación pública

- [ ] Retirar las referencias internas, como «tus compañeros» en `README.md` y «los compañeros» en `CLAUDE.md`. Revisar también guías, instalador y notas.
- [ ] Marcar como históricos los releases de R2D2, que siguen visibles en el mismo repositorio.
- [ ] Confirmar que se tienen los derechos para publicar el código con licencia GPL-3.0.
- [ ] Actualizar README, guía de usuario y explicación de la compresión con el modo inteligente.

### Preparar la candidata

- [ ] Separar en el Makefile la preparación, el tag y la publicación. Hoy `make release-current` vuelve a compilar, así que no publica lo probado.
- [ ] Usar una carpeta limpia por candidata para no mezclar archivos viejos en el ZIP.
- [ ] Compilar con `--locked`. Al subir de versión hay que actualizar antes `Cargo.lock`, porque `_release` solo cambia `Cargo.toml`.
- [ ] Fijar la versión y la suma SHA-256 de FFmpeg. Hoy `vendor-ffmpeg` baja la última sin verificarla. Fallar si falta su licencia.
- [ ] Generar los cuatro archivos y `checksums.txt`. Registrar commit, herramientas y versión de FFmpeg.

| Archivo | Prueba mínima |
|---|---|
| `tinwe-setup.exe` | Instalar sin administrador, abrir, reinstalar y desinstalar |
| `tinwe-windows-amd64.zip` | Usar desde una ruta con espacios y tildes, con el FFmpeg incluido |
| `tinwe-windows-amd64.exe` | Coincide con el ejecutable del ZIP y con el nombre que busca el actualizador |
| `tinwe-linux-amd64` | Procesar un lote mixto en Linux y en WSL |

- [ ] Probar en un Windows limpio y en otro con R2D2 1.1.1. Impedir la instalación sobre la carpeta de R2D2. Desinstalar TINWE y comprobar que R2D2 sigue abriendo.
- [ ] Probar el actualizador con un release de R2D2, la versión actual, una futura, un archivo ausente y una suma incorrecta.
- [ ] Registrar qué muestran SmartScreen y Smart App Control. Sin firma pueden advertir o bloquear la app. Explicarlo en las notas y enlazar la [guía de seguridad](WINDOWS-SEGURIDAD.md).

### Publicar

- [ ] Integrar `develop` en `main`, con el árbol limpio y el mismo commit de la candidata.
- [ ] Redactar las notas: descarga recomendada, portable, limitaciones e instalación independiente para quien use R2D2, que no recibirá aviso de TINWE.
- [ ] Crear el tag `v0.1.0`, subir un borrador con los cinco archivos ya probados y publicarlo como más reciente.
- [ ] Descargar desde GitHub, comparar las sumas, instalar en limpio y confirmar que no se ofrece instalar R2D2.

**Tags ocupados.** R2D2 ya usó de `v1.0.1` a `v1.1.1`. TINWE seguirá en 0.x y su primera versión estable será 1.2.0 o 2.0.0.

# Entrega 0.2.0

<a id="fase-4"></a>
## Fase 4 · Validar GPUI antes de migrar

**Objetivo.** Resolver lo que podría frenar el cambio antes de reescribir la interfaz.

**Lo comprobado el 31/12/2026**

- `gpui` 0.3.0, `gpui_platform` 0.3.0 y `gpui-component` 1.2.0 son compatibles entre sí. Un ejemplo mínimo pasa `cargo check` en Linux. Sin `gpui-component`, también pasa para `x86_64-pc-windows-gnu`.
- GPUI 0.3.0 no compila con Rust 1.97.1. Con 1.101.0 sí.
- La versión final para Windows no se puede compilar solo desde WSL: los shaders requieren `fxc.exe`. El equipo ya tiene Visual Studio y el SDK de Windows con esa herramienta, pero no se encontró Rust instalado en Windows.
- La licencia Apache-2.0 de GPUI es compatible con GPL-3.0.
- Todavía no se ha abierto ninguna ventana.

**Tareas**

- [ ] Abrir una ventana de prueba en Windows, Linux y WSL. Comprobar tildes, escalado al 100 %, 125 % y 150 %, arrastrar archivos y el selector de archivos propio de GPUI.
- [ ] Elegir cómo compilar para Windows. Opción recomendada: compilar en Windows con MSVC. Alternativa: generar allí los shaders y seguir desde WSL con `GPUI_SHADERS_DIR`.
- [ ] Probar en un equipo con gráficos modestos y en WSL sin aceleración. Anotar los requisitos mínimos.
- [ ] Comparar con egui el tamaño del ejecutable, la memoria y el arranque.
- [ ] Fijar versiones exactas de GPUI y declarar `rust-version`. Revisar los pines de `home`, `hashbrown`, `indexmap`, `ahash` y `url`, que existían por un Cargo antiguo.

**Cierre.** Si la ventana funciona en los tres entornos y la compilación final para Windows es repetible, se continúa. Si no, se conserva egui, se sigue con la fase 5 y se vuelve a evaluar GPUI.

<a id="fase-5"></a>
## Fase 5 · Separar el motor

- [ ] Crear `crates/tinwe-media` en un workspace. Mantener `tinwe` en la raíz para conservar `build.rs`, icono, `test-build` e instalador.
- [ ] Mover primero el código sin cambiar su comportamiento y después ajustar las interfaces.

| Origen | Destino en `tinwe-media/src/` | Responsabilidad |
|---|---|---|
| `src/model.rs` | `model.rs` | Solicitudes, eventos y errores, sin textos visibles |
| `src/queue.rs` | `queue.rs` y `compress.rs` | Lotes y compresión |
| `src/estimate.rs` | `estimate.rs` | Muestras, calidad y predicción |
| `src/convert.rs` | `convert.rs` | Formatos y conversión |
| `src/output.rs` | `output.rs` | Temporales y publicación |
| `src/ffmpeg.rs` | `ffmpeg.rs` | Procesos, FFprobe y progreso |

- [ ] Dejar `install.rs` y `update.rs` en el paquete raíz.
- [ ] Sustituir `__canceled__` por un error tipado. Emitir un resultado por trabajo y un `Finished` por lote.
- [ ] Adaptar el Makefile y las guías al workspace.

**Cierre.** `cargo test -p tinwe-media` pasa y `cargo tree -p tinwe-media` no muestra egui ni GPUI. Los resultados son equivalentes a los de la 0.1.0.

<a id="fase-6"></a>
## Fase 6 · Interfaz GPUI e identidad

- [ ] Definir antes de programar los colores, la tipografía, el espaciado y los estados. Hacer bocetos de Compactor y Convert.
- [ ] Diseñar la tarjeta de cada archivo alrededor de la estimación: peso actual, peso previsto, calidad esperada y acción recomendada.
- [ ] Preparar dos propuestas de icono. Compararlas a 16, 32 y 256 px sobre fondo claro y oscuro. Exportar la elegida a `assets/icon.png`.
- [ ] Construir la interfaz en `src/app/{compactor,convert,jobs,updates}.rs` sobre `tinwe-media`.
- [ ] Trasladar todo lo que hoy hace egui: ambas pestañas, arrastrar y soltar, carpeta de destino, progreso, cancelar, abrir resultado, registro, aviso de FFmpeg ausente y actualizaciones.
- [ ] Retirar `eframe`, `egui` y, si ya no se usa, `rfd`. Comprobar que el manifiesto de Windows de GPUI no choca con el icono de `build.rs`.
- [ ] Acompañar cada color de estado con texto. Comprobar teclado, nombres largos y ventana mínima.
- [ ] Actualizar capturas y guías.

**Cierre.** Cada función de la 0.1.0 está comprobada en GPUI. El icono se reconoce a 16 px, ningún control esencial queda oculto y dos clics rápidos inician un solo lote.

<a id="fase-7"></a>
## Fase 7 · Publicar TINWE 0.2.0

- [ ] Repetir la matriz de pruebas de la fase 3 con la compilación de GPUI.
- [ ] Actualizar una instalación real de 0.1.0 a 0.2.0 desde la propia app. Comprobar que no necesita archivos nuevos junto al `.exe`, porque el actualizador solo reemplaza el ejecutable.
- [ ] Publicar `v0.2.0` con el mismo procedimiento y documentar los requisitos gráficos.

# Forma de trabajo

**Agentes.** Las tareas delegadas se ejecutan en subsesiones visibles de MENEL, no en subagentes ocultos. La sesión principal planifica, revisa los cambios e integra.

- Una rama por fase, creada desde `develop`. Cada subsesión trabaja en su propio worktree y todo se une en esa rama.
- Delegar solo partes independientes o tareas largas. Los cambios pequeños y los que tocan los mismos archivos los hace la sesión principal.
- Como máximo dos subsesiones a la vez, para cuidar tokens, memoria y CPU.
- Cada tarea indica objetivo, archivos permitidos, verificación y límites. El agente entrega un informe breve y no hace commits.

| Fase | Reparto propuesto |
|---|---|
| 1 | Sesión principal: `output.rs` y su integración, porque todo toca los mismos archivos |
| 2 | Primero la lectura con FFprobe. Después, una subsesión para video y otra para imágenes. La interfaz, al final |
| 3 | Una subsesión para Makefile e instalador y otra para documentación pública |
| 4 | Una subsesión para la prueba de GPUI |
| 5 | Una sola subsesión, porque mueve casi todo el código |
| 6 | Primero la base visual. Después, una subsesión para Compactor y otra para Convert |
| 7 | Sesión principal |

**Verificación de cada cambio.** Las pruebas con FFmpeg real y las visuales se registran aparte.

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo check --workspace --locked --target x86_64-pc-windows-gnu
git diff --check
```

Si la fase 4 elige MSVC, cambiar el destino de Windows en estos controles.

**Al cerrar una fase.** Registrar commit, entorno, pruebas, resultados y pendientes. Bloquea la publicación cualquier fallo que permita perder archivos, confundir un release de R2D2 con una actualización o distribuir un binario distinto del probado.

**Si falla una versión publicada.** Retirar la descarga afectada, avisar en el repositorio y publicar una corrección con un número nuevo. No mover ni reutilizar tags.
