---
date: 2026-12-31
branch: feature/proteccion-archivos
type: feat
author: Marcos Ramos Jacome
agents: claude:orquestador, claude-sonnet:integracion, opencode:verificacion
pr: pending
version: unreleased
---

# Protección de los archivos del usuario

## Qué cambia

- Compactor ya no reemplaza resultados anteriores. Si `viaje_comp.mp4` existe, crea
  `viaje_comp_2.mp4`, como hacía Convert.
- Un fallo, una cancelación o el cierre de la app borran solo los temporales de ese trabajo.
- Si la carpeta de salida no admite escritura o no existe, se avisa antes de codificar. La falta
  de espacio en el disco tiene su propio mensaje.
- Compactor comprime videos con audio también con las versiones de desarrollo recientes de FFmpeg.
- El proyecto estrena esta bitácora y los comandos `make test`, `make test-ffmpeg`,
  `make test-ffmpeg-windows` y `make devlog`.

## Por qué

Compactor escribía con `-y` sobre un nombre fijo. Dos originales con el mismo nombre base se
pisaban y, si fallaba la segunda pasada, se borraba un resultado anterior que no era suyo.
Convert comprobaba si el nombre estaba libre, pero otra instancia podía ocuparlo antes de escribir.

Al probar con FFmpeg real apareció un fallo previo: `-pass 2` sin `:v` también se aplicaba al
audio, y la segunda pasada terminaba con error. Ocurre con la versión de desarrollo de diciembre de
2026; el FFmpeg 9.0 que se distribuye para Windows no está afectado.

## Archivos y áreas

- `src/output.rs`: temporal propio, publicación sin sobrescribir y carpeta de trabajo.
- `src/queue.rs`, `src/convert.rs`: usan esa salida en las dos herramientas.
- `src/ffmpeg.rs`: una sola cancelación por trabajo y detección de disco lleno.
- `src/app.rs`: al cerrar, espera hasta 5 s a que el trabajo limpie lo suyo.
- `src/pruebas_ffmpeg.rs`, `tests/fixtures/ffmpeg-falso.sh`: pruebas de punta a punta.
- `docs/PLAN-TINWE-0.1.0.md`: plan en dos entregas, con compresión inteligente y GPUI.

## Cómo probarlo

`make lint`, `make test`, `make test-ffmpeg` y, desde WSL, `make test-ffmpeg-windows`.

A mano: poner `viaje.mov`, `viaje.mp4` y un `viaje_comp.mp4` en una carpeta, comprimir los dos
primeros y comprobar que aparecen `_2` y `_3` y que el archivo previo no cambia.

## Notas y pendientes

- El nombre se reserva con un archivo vacío y después se renombra el temporal encima. Un corte de
  energía en ese instante podría dejar el archivo vacío, pero nunca dañar otro.
- Si el equipo se apaga a mitad de un trabajo, puede quedar un archivo `.tinwe-*` en la carpeta.
- Las pruebas son automáticas. Falta un recorrido a mano por la ventana, previsto en la fase 3 del plan.
- No se usan enlaces duros porque no funcionan en memorias con exFAT.
