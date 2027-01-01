# Propuesta de mejora de TINWE

Base revisada · R2D2 v1.1.1 · Propuesta pendiente de implementación

El [plan de TINWE v0.1.0](PLAN-TINWE-0.1.0.md) organiza estas mejoras en cinco fases y añade el diseño, las pruebas del instalador y la publicación.

## Decisión recomendada

Primero proteger los archivos y hacer fiable el límite de tamaño. Después separar el motor multimedia de la aplicación de escritorio en un workspace de Cargo con dos paquetes. Conservar un solo ejecutable, las dos pestañas, el instalador y el mecanismo de actualización actuales.

La primera entrega debe poder publicarse aunque la reorganización del código se posponga.

## Qué podemos aprender de Menel

El primer commit de TINWE (`839771a`) ya contenía seis archivos en `src/`. Entonces había una interfaz y una operación principal de compresión. Llegaron después las actualizaciones, las imágenes y Convert. El historial muestra esa evolución, aunque no documenta por qué se eligió un solo paquete. Para aquella primera versión era una solución sencilla y razonable.

| Concepto | Ejemplo en estos proyectos | Qué permite |
|---|---|---|
| Módulo | `mod queue;` en `main.rs` incorpora `queue.rs` | Agrupar código y controlar qué se puede usar desde otros módulos |
| Crate | El ejecutable que parte de `src/main.rs` o una biblioteca que parte de `src/lib.rs` | Compilar una unidad de Rust con su propia interfaz |
| Paquete | `tinwe`, definido por su `Cargo.toml` | Declarar dependencias y contener una biblioteca y uno o más binarios |
| Workspace | El manifiesto raíz de Menel agrupa `crates/*` | Coordinar varios paquetes con un archivo de bloqueo y un directorio de compilación compartidos |

En Menel, la interfaz y `menel-cli` utilizan bibliotecas comunes como `menel-ipc` y `menel-workspace`. A su vez, la interfaz conserva módulos como `app.rs`, `state.rs` y `view/`. Se combinan las dos técnicas. Una carpeta ayuda a navegar y un paquete independiente permite controlar qué dependencias puede usar el código.

TINWE ya tiene un límite útil. Calcular un presupuesto de video, ejecutar FFmpeg y comprobar el resultado son operaciones que podemos probar sin abrir una ventana ni compilar egui. Esa independencia justifica extraer una biblioteca. Compactor y Convert comparten procesos, cancelación y gestión de archivos, así que los mantendría juntos como módulos.

## Entrega 1 · Proteger los resultados

**Prioridad máxima.** En [queue.rs](../src/queue.rs), Compactor construye una ruta fija y usa `-y`. Si se procesan `viaje.mov` y `viaje.mp4` en la misma carpeta, ambos apuntan a `viaje_comp.mp4`. Ante un error en la segunda pasada se intenta borrar esa ruta. [Convert](../src/convert.rs) busca un nombre libre, pero otra instancia puede ocuparlo entre la comprobación y la escritura.

1. Compartir la selección de nombres. Conservar los sufijos actuales y añadir `_2`, `_3` cuando corresponda.
2. Codificar en un temporal exclusivo en la carpeta de destino, conservando la extensión que necesita FFmpeg. Limitar `-y` a temporales propios. Usar rutas únicas también para los ensayos JPEG y los registros de dos pasadas.
3. Comprobar que el resultado existe y tiene contenido. Publicarlo con una operación que falle si el destino ya existe. Si alguien se adelantó, intentar el siguiente nombre con el mismo temporal.
4. Ante error o cancelación, limpiar solo los archivos creados por ese trabajo. Enviar `Done` con la ruta realmente publicada.

**Criterio de aceptación.** Procesar los dos videos del ejemplo con un `viaje_comp.mp4` preexistente produce dos resultados nuevos. El archivo previo conserva sus bytes. Repetir con dos instancias, una cancelación y un fallo simulado en la segunda pasada. Verificar también imágenes y Convert.

## Entrega 2 · Hacer explícito el límite de tamaño

En [app.rs](../src/app.rs), la entrada inválida se sustituye por 90 y los valores menores de 5 se elevan a 5. La etiqueta sigue mostrando el texto original. En [queue.rs](../src/queue.rs), el aviso de video depende del cálculo inicial y no del peso final.

- Conservar 90 como valor inicial y 5 como mínimo visible. Deshabilitar el inicio ante texto vacío, inválido o inferior al mínimo. Mostrar cómo corregirlo.
- Usar una sola conversión a bytes. Para límites de subida propongo MB decimales, donde 1 MB equivale a 1 000 000 bytes. Hoy la aplicación muestra MB y calcula tamaños con 1 048 576 bytes. Documentar el cambio y ajustar el formato de salida, la guía y los cálculos juntos.
- Empezar con un margen experimental del 3 % para video. Reservar audio solo cuando se vaya a incluir. Medir el archivo terminado en bytes antes de publicarlo.
- Si excede el límite y hay margen para bajar el bitrate, recalcular y repetir como máximo una vez las dos pasadas. Permitir cancelar durante el reintento.
- Si el límite sigue siendo inviable, conservar el mejor resultado válido con una advertencia visible que indique el peso real y el límite. Aplicar el mismo criterio a JPEG. No mostrar éxito sin advertencia si se excede el límite.

**Criterio de aceptación.** Para 5 MB, 5 000 000 bytes cumplen y 5 000 001 requieren aviso o reintento. Probar además video sin audio, duración inválida, video largo con bitrate mínimo e imagen que no cabe. Ajustar el margen con mediciones antes de publicarlo.

## Entrega 3 · Separar el motor y ordenar la interfaz

Estructura propuesta tras la migración, con los archivos principales.

```text
Cargo.toml                    # [package] y [workspace]
Cargo.lock
build.rs
assets/
installer/
src/
├── main.rs                   # Arranque de la ventana
├── app.rs                    # Estado y coordinación de la interfaz
├── app/
│   ├── compactor.rs          # Ajustes de compresión
│   ├── convert.rs            # Ajustes de conversión
│   ├── jobs.rs               # Lista, progreso y acciones comunes
│   └── updates.rs            # Avisos de actualización
├── update.rs                 # Descarga y actualización
└── install.rs                # Acceso directo de Windows
crates/
└── tinwe-media/
    ├── Cargo.toml
    ├── src/
    │   ├── lib.rs            # Interfaz pública del motor
    │   ├── model.rs          # Solicitudes, eventos y errores
    │   ├── queue.rs          # Secuencia de trabajos y cancelación
    │   ├── compress.rs       # Compresión de video e imagen
    │   ├── convert.rs        # Formatos y conversión
    │   ├── ffmpeg.rs         # Procesos, ffprobe y progreso
    │   └── output.rs         # Temporales y publicación de archivos
    └── tests/
        └── processing.rs
```

El paquete raíz conserva el nombre tinwe y su versión durante la extracción del motor. Así siguen funcionando las rutas del icono en [build.rs](../build.rs) y [main.rs](../src/main.rs), y la lógica de versión del [Makefile](../Makefile). En el manifiesto raíz se añadiría lo siguiente, integrando la dependencia en la sección existente.

```toml
[workspace]
members = ["crates/tinwe-media"]
resolver = "2"

[dependencies]
tinwe-media = { path = "crates/tinwe-media" }
```

**Dirección de dependencias** · `tinwe → tinwe-media → procesos FFmpeg y FFprobe`

- La aplicación mantiene las colas visibles de cada pestaña, los textos de estado, el formato de tamaños y las acciones del explorador. El motor recibe trabajos con identificador, entrada, operación y opciones validadas.
- El motor devuelve progreso, resultado, error o cancelación y una señal de fin del lote. Mantener privados los argumentos de FFmpeg, los procesos y sus bloqueos. Sustituir la cadena especial `__canceled__` por una variante de error y emitir la cancelación desde un único lugar.
- Conservar la regla de [fin de cola](NOTA-carrera-running.md). Solo `Finished` o la desconexión del canal liberan la interfaz. Una cola sin mensajes todavía puede estar arrancando.
- Separar primero los módulos dentro del paquete actual. Extraer después la biblioteca en un cambio independiente sin modificar las reglas de compresión. Actualizar las referencias a rutas en la documentación y los comandos del Makefile.

**Criterio de aceptación.** Ejecutar `cargo test -p tinwe-media` sin depender de egui ni GTK. Verificar que el ejecutable conserva su nombre, icono, opción `test-build` y rutas de búsqueda de FFmpeg. Confirmar que dos clics rápidos no arrancan dos lotes.

Un tercer paquete tendría sentido si aparece un consumidor concreto. Por ejemplo, una CLI podría usar directamente `tinwe-media`. Separar cada pestaña en su propio paquete hoy obligaría a exponer detalles compartidos de la cola sin una ventaja clara.

## Entrega 4 · Mantener la ventana fluida al cargar lotes

Hoy `add_file` y `add_convert_file` esperan a que termine FFprobe en el hilo de la interfaz.

- Registrar cada archivo de inmediato y mostrar «Analizando» mientras un hilo de trabajo obtiene sus metadatos. Empezar con una cola secuencial para evitar lanzar un proceso por archivo simultáneamente.
- Asociar cada respuesta con el identificador del trabajo y su pestaña. Descartarla si se retiró el archivo. Si falla el análisis, explicar el error en esa fila y permitir continuar con las demás.
- Permitir cancelar y cerrar durante el análisis. Impedir que se inicie un lote con trabajos aún sin analizar.

**Criterio de aceptación.** Arrastrar 100 videos, desplazar la lista, retirar algunos y cerrar durante el análisis. La ventana debe responder, las filas eliminadas deben permanecer fuera de la cola y no deben quedar procesos huérfanos.

## Verificación de cada entrega

Añadir las pruebas de regresión junto con cada cambio. Mantener las pruebas unitarias independientes de FFmpeg y ejecutar las pruebas de integración con archivos sintéticos en un entorno que disponga de FFmpeg y FFprobe. Informar por separado si faltan los binarios.

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked --target x86_64-pc-windows-gnu
```

Antes de distribuir, probar en Windows la versión portable y el instalador con rutas que contengan espacios y tildes. Verificar apertura, compresión, conversión, cancelación y cierre. Dejar GPU, perfiles y nuevas herramientas para una propuesta posterior.
