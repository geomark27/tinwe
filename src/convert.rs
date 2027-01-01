//! Conversión de formatos usando el FFmpeg local.
//!
//! Los videos se transcodifican con codecs compatibles con el contenedor de
//! destino; las imágenes se decodifican y vuelven a codificar en el formato
//! elegido. Los originales nunca se modifican.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::ffmpeg::Worker;
use crate::model::{MediaKind, Msg};
use crate::queue::QueuedJob;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum VideoFormat {
    Mp4,
    Mkv,
    Mov,
    WebM,
    Avi,
}

impl VideoFormat {
    pub const ALL: [Self; 5] = [Self::Mp4, Self::Mkv, Self::Mov, Self::WebM, Self::Avi];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4 · máxima compatibilidad",
            Self::Mkv => "MKV · contenedor flexible",
            Self::Mov => "MOV · Apple / edición",
            Self::WebM => "WebM · web y tamaño eficiente",
            Self::Avi => "AVI · equipos antiguos",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Mov => "mov",
            Self::WebM => "webm",
            Self::Avi => "avi",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ImageFormat {
    Jpeg,
    Png,
    WebP,
    Bmp,
    Tiff,
}

impl ImageFormat {
    pub const ALL: [Self; 5] = [Self::Jpeg, Self::Png, Self::WebP, Self::Bmp, Self::Tiff];

    pub fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPG · fotos y compatibilidad",
            Self::Png => "PNG · sin pérdida / transparencia",
            Self::WebP => "WebP · web y tamaño eficiente",
            Self::Bmp => "BMP · mapa de bits",
            Self::Tiff => "TIFF · archivo y edición",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::WebP => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
        }
    }
}

/// Ejecuta todas las conversiones de forma secuencial y siempre avisa a la UI
/// cuando la cola termina.
pub fn run_convert_queue(
    worker: Worker,
    jobs: Vec<QueuedJob>,
    video_format: VideoFormat,
    image_format: ImageFormat,
    out_dir: Option<PathBuf>,
) {
    for job in jobs {
        if worker.cancel_flag.load(Ordering::SeqCst) {
            break;
        }
        let result = match job.kind {
            MediaKind::Video => convert_video(&worker, &job, video_format, &out_dir),
            MediaKind::Image => convert_image(&worker, &job, image_format, &out_dir),
        };
        if let Err(message) = result {
            if message == "__canceled__" {
                let _ = worker.tx.send(Msg::Canceled { id: job.id });
            } else {
                let _ = worker.tx.send(Msg::Error {
                    id: job.id,
                    message,
                });
            }
        }
    }
    let _ = worker.tx.send(Msg::Finished);
}

fn convert_video(
    worker: &Worker,
    job: &QueuedJob,
    format: VideoFormat,
    out_dir: &Option<PathBuf>,
) -> Result<(), String> {
    if job.duration <= 0.0 {
        return Err("no se pudo leer la duración del video".to_string());
    }

    let output = available_output_path(out_dir, &job.input, format.extension());
    let mut args = vec![
        "-y".into(),
        "-i".into(),
        job.input.to_string_lossy().into_owned(),
        // Algunos codecs 4:2:0 no admiten dimensiones impares. Redondear un
        // píxel hacia abajo evita fallos sin alterar visualmente el contenido.
        "-vf".into(),
        "scale=trunc(iw/2)*2:trunc(ih/2)*2".into(),
    ];

    match format {
        VideoFormat::Mp4 | VideoFormat::Mkv | VideoFormat::Mov => {
            args.extend(strings(&[
                "-c:v", "libx264", "-crf", "18", "-preset", "medium", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "192k",
            ]));
            if matches!(format, VideoFormat::Mp4 | VideoFormat::Mov) {
                args.extend(strings(&["-movflags", "+faststart"]));
            }
        }
        VideoFormat::WebM => args.extend(strings(&[
            "-c:v",
            "libvpx-vp9",
            "-crf",
            "28",
            "-b:v",
            "0",
            "-c:a",
            "libopus",
            "-b:a",
            "128k",
        ])),
        VideoFormat::Avi => args.extend(strings(&[
            "-c:v",
            "mpeg4",
            "-q:v",
            "2",
            "-c:a",
            "libmp3lame",
            "-b:a",
            "192k",
        ])),
    }

    args.push(output.to_string_lossy().into_owned());
    args.extend(strings(&["-progress", "pipe:1", "-nostats"]));

    if let Err(error) = worker.run_pass(&args, job.duration, 0.0, 1.0, job.id, "Convirtiendo video")
    {
        let _ = std::fs::remove_file(&output);
        return Err(error);
    }
    send_done(worker, job.id, output)
}

fn convert_image(
    worker: &Worker,
    job: &QueuedJob,
    format: ImageFormat,
    out_dir: &Option<PathBuf>,
) -> Result<(), String> {
    let output = available_output_path(out_dir, &job.input, format.extension());
    let _ = worker.tx.send(Msg::Progress {
        id: job.id,
        percent: 15.0,
        phase: "Convirtiendo imagen",
    });

    let mut args = vec![
        "-y".into(),
        "-i".into(),
        job.input.to_string_lossy().into_owned(),
        "-frames:v".into(),
        "1".into(),
    ];
    match format {
        ImageFormat::Jpeg => args.extend(strings(&[
            "-c:v", "mjpeg", "-q:v", "2", "-pix_fmt", "yuvj420p",
        ])),
        ImageFormat::Png => args.extend(strings(&["-c:v", "png"])),
        ImageFormat::WebP => args.extend(strings(&["-c:v", "libwebp", "-q:v", "90"])),
        ImageFormat::Bmp => args.extend(strings(&["-c:v", "bmp"])),
        ImageFormat::Tiff => args.extend(strings(&["-c:v", "tiff"])),
    }
    args.push(output.to_string_lossy().into_owned());

    if let Err(error) = worker.run_quiet(&args) {
        let _ = std::fs::remove_file(&output);
        return Err(error);
    }
    send_done(worker, job.id, output)
}

fn send_done(worker: &Worker, id: u64, output: PathBuf) -> Result<(), String> {
    let final_bytes = std::fs::metadata(&output)
        .map_err(|e| format!("no se pudo leer el archivo convertido: {e}"))?
        .len();
    let _ = worker.tx.send(Msg::Done {
        id,
        output,
        final_bytes,
        warning: None,
    });
    Ok(())
}

/// Evita reemplazar resultados anteriores: si el nombre ya existe, añade un
/// contador (`_2`, `_3`, ...).
fn available_output_path(out_dir: &Option<PathBuf>, input: &Path, ext: &str) -> PathBuf {
    let dir = out_dir.clone().unwrap_or_else(|| {
        input
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    });
    let stem = input
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("archivo");
    let base = dir.join(format!("{stem}_convertido.{ext}"));
    if !base.exists() {
        return base;
    }
    for suffix in 2..=u32::MAX {
        let candidate = dir.join(format!("{stem}_convertido_{suffix}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::{available_output_path, ImageFormat, VideoFormat};
    use std::path::PathBuf;

    #[test]
    fn extensiones_de_video_son_las_esperadas() {
        let extensions: Vec<&str> = VideoFormat::ALL
            .iter()
            .map(|format| format.extension())
            .collect();
        assert_eq!(extensions, ["mp4", "mkv", "mov", "webm", "avi"]);
    }

    #[test]
    fn extensiones_de_imagen_son_las_esperadas() {
        let extensions: Vec<&str> = ImageFormat::ALL
            .iter()
            .map(|format| format.extension())
            .collect();
        assert_eq!(extensions, ["jpg", "png", "webp", "bmp", "tiff"]);
    }

    #[test]
    fn no_reemplaza_una_conversion_anterior() {
        let directory =
            std::env::temp_dir().join(format!("tinwe-convert-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let existing = directory.join("foto_convertido.jpg");
        std::fs::File::create(&existing).unwrap();

        let input = PathBuf::from("foto.png");
        let output = available_output_path(&Some(directory.clone()), &input, "jpg");
        assert_eq!(output, directory.join("foto_convertido_2.jpg"));

        let _ = std::fs::remove_file(existing);
        let _ = std::fs::remove_dir(directory);
    }
}
