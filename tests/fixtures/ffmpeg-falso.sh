#!/bin/sh
# Simula FFmpeg en las pruebas: el nombre del archivo de entrada decide qué pasa.
entrada=
salida=
pasada=
previo=
for arg in "$@"; do
    case "$previo" in
        -i) entrada=$arg ;;
        -pass:v) pasada=$arg ;;
        *)
            case "$arg" in
                -*) ;;
                *.mp4 | *.mkv | *.mov | *.webm | *.avi | *.jpg | *.png | *.webp | *.bmp | *.tiff)
                    salida=$arg
                    ;;
            esac
            ;;
    esac
    previo=$arg
done

[ "$pasada" = 1 ] && exit 0

case "${entrada##*/}" in
    falla*)
        printf 'a medias' >"$salida"
        exit 1
        ;;
    vacio*) : >"$salida" ;;
    lleno*)
        echo 'No space left on device' >&2
        exit 1
        ;;
    lento*)
        printf 'a medias' >"$salida"
        i=0
        while [ "$i" -lt 90 ]; do
            echo 'out_time=00:00:01.0'
            sleep 0.1
            i=$((i + 1))
        done
        ;;
    *) printf 'contenido' >"$salida" ;;
esac
