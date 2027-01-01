# Plan de entrega de TINWE v0.1.0

**Meta.** Publicar la primera versión de TINWE desde el repositorio histórico de R2D2. El usuario podrá comprimir y convertir un lote sin perder archivos previos, saber si alcanzó el límite solicitado y cancelar el trabajo sin dejar procesos activos.

**Punto de partida.** El remoto ya apunta a `geomark27/tinwe`. El último commit local es `dd75c32` de R2D2 v1.1.1. El cambio de nombre, la versión 0.1.0, los ajustes al instalador y el filtro del actualizador están en el árbol de trabajo. Falta integrarlos en el historial. El tag local `v0.1.0` aún no existe.

Este plan organiza la [propuesta técnica](PROPUESTA-DE-MEJORA.md) en cinco fases. La primera fase incorpora la protección de archivos antes de mover código. Las fases son hitos internos de una sola versión. Cada casilla se marca al completar la tarea y comprobar el resultado.

| Fase | Puede comenzar cuando | Resultado para avanzar |
|---|---|---|
| [1. Arquitectura](#fase-1) | Se revise la migración local | Dos paquetes y escritura segura en ambas herramientas |
| [2. Funciones](#fase-2) | El motor tenga pruebas independientes | Límites verificables, análisis en segundo plano y cancelación |
| [3. Identidad](#fase-3) | El diseño puede arrancar desde el inicio | Icono, interfaz y guía coherentes con los estados de la fase 2 |
| [4. Distribución](#fase-4) | Se integren las fases 1 a 3 | Una compilación candidata verificada en Windows y Linux |
| [5. Publicación](#fase-5) | La candidata supere la matriz de pruebas | Tag, descarga y actualización comprobados |

**Alcance propuesto.** Mantener Compactor y Convert, un ejecutable de escritorio y FFmpeg externo. Dejar GPU, perfiles, CLI, recorte y extracción de audio para versiones posteriores. La migración desde R2D2 será mediante una instalación independiente de TINWE. El actualizador antiguo considera 0.1.0 inferior a 1.1.1.

<a id="fase-1"></a>
## Fase 1 · Arquitectura y protección de archivos

**Objetivo.** Separar la ventana del procesamiento sin perder el comportamiento de las dos colas. Hacer cada bloque en un cambio revisable por separado.

### 1.1 Establecer la referencia de partida

- [ ] Revisar los cambios locales de nombre, versión, documentación, rutas y claves de Windows. Conservar las referencias históricas a R2D2 y registrar la migración en un commit propio.
- [ ] Ejecutar las 12 pruebas existentes. Registrar sus resultados y el entorno. Añadir casos para doble clic, cola vacía, cancelación y desconexión según la [nota sobre la condición de carrera](NOTA-carrera-running.md).
- [ ] Preparar muestras sintéticas pequeñas de video con audio, video sin audio e imagen. Registrar formato, resolución y legibilidad de los resultados. Repetir las mismas operaciones después de la extracción.

### 1.2 Proteger las salidas antes de mover el motor

- [ ] Crear un módulo compartido de salida. Usar un temporal exclusivo por trabajo en el directorio de destino, con extensión válida para FFmpeg. Aislar también los ensayos JPEG y los registros de las dos pasadas.
- [ ] Comprobar el final correcto del proceso y que el archivo tenga contenido. Publicarlo sin sobrescribir. Ante colisión, conservar el temporal y probar con un sufijo numérico. Distinguir una colisión de un error de permisos.
- [ ] Enviar la ruta definitiva a la ventana solo después de publicar. Al fallar o cancelar, limpiar únicamente los temporales propios y conservar el archivo original.
- [ ] Probar con dos procesos que compiten por el mismo nombre. Simular también una segunda pasada fallida y una carpeta sin permiso de escritura.

### 1.3 Extraer la biblioteca y dividir la ventana

- [ ] Mantener `tinwe` en la raíz para conservar `build.rs`, el icono, `test-build` y las rutas del instalador. Añadir `crates/tinwe-media` al workspace y compartir `Cargo.lock`.
- [ ] Mover las funciones según esta tabla. Primero trasladar el código existente y después cambiar las interfaces. Actualizar las rutas en las guías de desarrollo.

| Origen | Destino propuesto | Responsabilidad |
|---|---|---|
| `src/model.rs` | `tinwe-media/src/model.rs` y `src/app/jobs.rs` | Separar solicitudes y eventos de los textos visibles |
| `src/queue.rs` | `tinwe-media/src/queue.rs` y `compress.rs` | Coordinar lotes y comprimir |
| `src/convert.rs` y el módulo de salida | `tinwe-media/src/convert.rs` y `output.rs` | Elegir formatos y publicar resultados |
| `src/ffmpeg.rs` y el análisis de progreso | `tinwe-media/src/ffmpeg.rs` | Ejecutar y detener FFmpeg y FFprobe |
| `src/app.rs` | `src/app.rs` y `src/app/{compactor,convert,jobs,updates}.rs` | Coordinar estado, mostrar ajustes, lista y avisos |
| `src/install.rs` y `src/update.rs` | Paquete raíz | Mantener la integración con el sistema fuera del motor |

- [ ] Exponer solicitudes, eventos, errores y cancelación desde `lib.rs`. Mantener procesos y bloqueos privados. Sustituir `__canceled__` por un error tipado. Emitir un único resultado terminal por trabajo iniciado y un único `Finished` al terminar normalmente el lote, incluso al cancelar.
- [ ] Adaptar el Makefile para verificar todo el workspace. Ejecutar los controles comunes al final del documento y revisar `cargo tree -p tinwe-media` para descartar dependencias gráficas.

**Cierre.** El motor pasa sus pruebas por separado. Dos entradas llamadas `viaje.mov` y `viaje.mp4` producen resultados distintos junto a un `viaje_comp.mp4` preexistente. Comparar sus bytes antes y después. Repetir en Convert y con imágenes. Dos clics rápidos inician un solo lote.

<a id="fase-2"></a>
## Fase 2 · Tamaño objetivo, análisis y cancelación

**Objetivo.** Que el valor mostrado coincida con el utilizado y que la ventana responda durante todo el proceso.

### 2.1 Validar y medir el tamaño

- [ ] Centralizar la entrada en el motor y mostrar su validación en Compactor. Proponer 90 MB iniciales, mínimo de 5 MB y solo enteros positivos dentro del rango admitido. Bloquear el inicio con un mensaje si el campo está vacío, contiene letras o excede el rango.
- [ ] Adoptar MB decimales para límites de subida. Convertir una sola vez a bytes, comparar sin redondear y actualizar el formato de tamaños y la guía. Si dos valores parecen iguales al redondear, mostrar los bytes de exceso.
- [ ] Calcular el presupuesto de video según duración y presencia de audio. Ensayar un margen inicial del 3 %. Comparar los resultados con y sin margen usando las mismas muestras y registrar peso, tiempo y número de reintentos.
- [ ] Medir cada salida válida. Si el video excede el límite y puede reducirse el bitrate, repetir como máximo una vez las dos pasadas. Conservar el primer resultado temporal hasta validar el segundo. Si el usuario cancela, descartar ambos.
- [ ] Si ninguno cumple, entregar el resultado válido de menor tamaño con un aviso que incluya peso, objetivo y sugerencia de resolución. Para JPEG, conservar la mejor calidad que cumpla y advertir si resulta imposible.

### 2.2 Sacar FFprobe del hilo gráfico

- [ ] Insertar cada fila como «Analizando» y consultar metadatos en segundo plano con una cola secuencial. Identificar respuestas por pestaña y trabajo. Ignorar respuestas de filas retiradas.
- [ ] Tratar archivos dañados o de duración inválida como errores individuales. Permitir iniciar los demás al concluir el análisis del lote.
- [ ] Permitir cancelar análisis, primera pasada, segunda pasada y reintento. Al cerrar, detener y esperar los procesos activos. Mantener el bloqueo de inicio hasta recibir `Finished` o detectar desconexión.

**Pruebas de cierre**

| Caso | Resultado esperado |
|---|---|
| Campo vacío, texto, 4 y 5 MB | Solo 5 permite iniciar entre esos cuatro casos |
| Objetivo de 5 MB | 5 000 000 bytes cumplen. Un byte adicional activa el flujo de exceso |
| Video largo, video sin audio y JPEG difícil de reducir | Se verifica el peso real y se informa cualquier exceso |
| 100 videos, uno dañado y varias filas retiradas | La lista responde, el error queda aislado y las filas retiradas no reaparecen |
| Cancelar o cerrar en cada etapa | Sin procesos activos, resultados parciales visibles ni pérdida de archivos previos |

<a id="fase-3"></a>
## Fase 3 · Identidad visual y experiencia de uso

**Objetivo.** Reconocer TINWE en el escritorio y entender el estado de cada archivo sin abrir el registro técnico.

- [ ] Preparar dos propuestas de icono. Explorar una estrella o chispa y una forma asociada a la transformación multimedia. Compararlas a 16, 32 y 256 px en fondos claros y oscuros. Elegir una antes de producir los recursos finales.
- [ ] Guardar el original editable y exportar `assets/icon.png` cuadrado con transparencia. Verificar el ICO generado por `build.rs`, el encabezado, la barra de tareas, el Explorador y el instalador.
- [ ] Definir tipografía, espaciado y colores de las dos pestañas. Acompañar el color con texto para análisis, espera, procesamiento, reintento, cancelación, exceso y error.
- [ ] Mostrar nombre, tamaño inicial, objetivo o formato, progreso y resultado. Mantener accesibles «Cancelar» y «Ver archivo» con nombres largos. Comprobar navegación por teclado y mensajes de error legibles.
- [ ] Revisar la ventana mínima de 740 × 600 puntos y la inicial de 900 × 720, con escalado de Windows al 100 %, 125 % y 150 %. Registrar capturas con ambas pestañas, lote vacío, lote activo y advertencia de exceso.
- [ ] Actualizar el README, la guía de usuario, la explicación de compresión y las instrucciones de instalación con las pantallas y nombres definitivos.

**Cierre.** Las capturas permiten identificar la operación, el archivo y el siguiente paso. El icono sigue siendo reconocible a 16 px. Ningún control esencial queda oculto y la versión visible coincide con Cargo.

<a id="fase-4"></a>
## Fase 4 · Compilación, instalador y pruebas de distribución

**Objetivo.** Preparar una candidata local y conservar exactamente los archivos probados para publicarlos.

- [ ] Separar en el Makefile la preparación de archivos de la creación del tag y la publicación. Hoy `make release-current` vuelve a compilar. Preparar una carpeta limpia por candidata para evitar incluir archivos viejos en el ZIP.
- [ ] Registrar commit, versión, herramientas, versión de FFmpeg y licencia incluida. Compilar con el bloqueo de dependencias y sin `test-build`. Comprobar que la versión de prueba conserva su aislamiento en una compilación aparte.
- [ ] Generar los cuatro binarios o paquetes de la tabla y `checksums.txt`. Verificar las sumas antes y después de las pruebas. Guardar los resultados junto al identificador del commit.

| Archivo | Prueba mínima |
|---|---|
| `tinwe-setup.exe` | Instalar sin administrador, iniciar, reinstalar y desinstalar en Windows |
| `tinwe-windows-amd64.zip` | Extraer en una ruta con espacios y tildes y usar FFmpeg incluido sin depender del PATH |
| `tinwe-windows-amd64.exe` | Verificar que coincide con el ejecutable portable y con el nombre que busca el actualizador |
| `tinwe-linux-amd64` | Abrir en Linux con FFmpeg y FFprobe disponibles y procesar un lote mixto |

- [ ] Probar Windows limpio y Windows con R2D2 1.1.1 instalado. Verificar que TINWE usa su propia carpeta, accesos y claves. Comprobar que la instalación sobre una carpeta de R2D2 se impide o se redirige antes de escribir archivos compartidos. Desinstalar TINWE y volver a abrir R2D2.
- [ ] Simular en pruebas el release histórico, la versión actual, una versión futura de TINWE, un archivo ausente y una suma incorrecta. Solo una versión futura compatible y verificada puede reemplazar el ejecutable.
- [ ] Ejecutar compresión, conversión y cancelación reales en Windows. Registrar sistema, muestra, objetivo, bytes obtenidos y resultado. Si falta un entorno, marcar la prueba pendiente.

**Cierre.** Adjuntar el informe de pruebas, el commit y las cuatro sumas verificadas. Si cambia el código o cualquier archivo distribuido, generar otra candidata y repetir las verificaciones afectadas.

<a id="fase-5"></a>
## Fase 5 · Publicación y seguimiento

**Objetivo.** Publicar `v0.1.0` sin modificar el historial de R2D2 ni incrementar accidentalmente a `v0.1.1`.

### Antes de publicar

- [ ] Revisar el diff final, confirmar la rama de publicación y comprobar que el árbol esté limpio. Verificar que el commit aprobado coincide con el de la candidata y que el tag está libre tanto localmente como en GitHub.
- [ ] Revisar los nombres de los cuatro archivos y comprobar `sha256sum -c checksums.txt` desde su carpeta. Confirmar que el procedimiento de publicación consume esos mismos archivos sin recompilar.
- [ ] Redactar las notas en español con la descarga recomendada, la alternativa portable, el cambio de MB, las limitaciones conocidas y la instalación independiente para usuarios de R2D2.

### Publicar y comprobar

- [ ] Crear el tag anotado `v0.1.0` sobre el commit verificado y subir únicamente la rama acordada y ese tag. Preparar el release como borrador con los cinco archivos. Revisar el borrador y publicarlo como versión más reciente.
- [ ] Consultar el mismo endpoint `releases/latest` que usa la aplicación. Confirmar el tag y los nombres de los archivos. Descargar desde GitHub, contrastar las sumas con las de la fase 4 y abrir una instalación limpia.
- [ ] Comprobar que TINWE 0.1.0 no ofrece instalar R2D2 y que las descargas históricas siguen disponibles. Registrar el enlace al release, commit y pruebas finales.
- [ ] Durante las primeras 48 horas, revisar informes de instalación, colisiones, tamaños y actualización. Clasificar incidencias por impacto y documentar las que requieran una corrección.

**Si algo falla.** Si falta un archivo en el borrador, completar la carga desde la candidata validada. Si una descarga pública presenta corrupción o pérdida de datos, detener su distribución y avisar en el repositorio. Conservar el tag histórico y preparar una corrección como `v0.1.1` tras repetir las pruebas afectadas.

## Controles comunes desde la extracción del motor

Ejecutar en la raíz después de cada cambio de código. Las pruebas de integración con FFmpeg real y las comprobaciones visuales se registran por separado.

```sh
cargo fmt --all --check
cargo test -p tinwe-media --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo check --workspace --locked --target x86_64-pc-windows-gnu
git diff --check
```

Para cerrar cada fase, registrar en el cambio correspondiente el commit, el entorno, las pruebas ejecutadas, los resultados y cualquier pendiente. Un fallo que permita perder archivos, confundir una versión histórica con una actualización o distribuir un binario distinto del probado bloquea la publicación.
