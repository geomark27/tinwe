//! Pruebas de Compactor y Convert de punta a punta: con un FFmpeg falso (errores
//! y cancelación) y, marcadas como `ignore`, con el FFmpeg real del PATH.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::convert::{run_convert_queue, ImageFormat, VideoFormat};
use crate::ffmpeg::Worker;
use crate::model::{MediaKind, Msg};
use crate::queue::{run_queue, QueuedJob};

#[derive(Clone, Copy, Debug)]
enum Herramienta {
    Compactor,
    Convert,
}

const HERRAMIENTAS: [Herramienta; 2] = [Herramienta::Compactor, Herramienta::Convert];

impl Herramienta {
    /// Nombre que debe recibir el primer resultado de `stem`.
    fn resultado(self, stem: &str, kind: MediaKind) -> String {
        let suffix = match self {
            Self::Compactor => "comp",
            Self::Convert => "convertido",
        };
        let ext = match kind {
            MediaKind::Image => "jpg",
            MediaKind::Video => "mp4",
        };
        format!("{stem}_{suffix}.{ext}")
    }

    /// Lanza la cola real en su hilo; Convert usa MP4 y JPG.
    fn lanzar(self, worker: Worker, inputs: &[PathBuf], out_dir: &Path) -> JoinHandle<()> {
        let jobs: Vec<QueuedJob> = inputs
            .iter()
            .zip(1..)
            .map(|(input, id)| QueuedJob {
                id,
                input: input.clone(),
                kind: MediaKind::from_path(input),
                duration: 1.0,
            })
            .collect();
        let out_dir = Some(out_dir.to_path_buf());
        std::thread::spawn(move || match self {
            Self::Compactor => run_queue(worker, jobs, 90, 1080, out_dir),
            Self::Convert => {
                run_convert_queue(worker, jobs, VideoFormat::Mp4, ImageFormat::Jpeg, out_dir)
            }
        })
    }
}

/// Espera máxima de cualquier prueba.
pub fn tope() -> Duration {
    Duration::from_secs(30)
}

/// Nombres de todo lo que hay en `dir`, ordenados (incluye temporales).
pub fn nombres(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn worker(ffmpeg: PathBuf, tx: Sender<Msg>, log_path: PathBuf) -> Worker {
    Worker {
        ffmpeg,
        tx,
        cancel_flag: Arc::new(AtomicBool::new(false)),
        current_child: Arc::new(Mutex::new(None)),
        log_path,
    }
}

/// Recoge todos los mensajes hasta que el hilo de trabajo suelta el canal.
fn mensajes(rx: &Receiver<Msg>) -> Vec<Msg> {
    let limit = Instant::now() + tope();
    let mut all = Vec::new();
    loop {
        match rx.recv_timeout(limit.saturating_duration_since(Instant::now())) {
            Ok(msg) => all.push(msg),
            Err(RecvTimeoutError::Disconnected) => return all,
            Err(RecvTimeoutError::Timeout) => panic!("la cola no terminó a tiempo"),
        }
    }
}

#[cfg(unix)]
pub fn falso_ffmpeg() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ffmpeg-falso.sh")
}

#[cfg(unix)]
mod falso {
    use super::*;
    use crate::output::{WorkDir, NO_SPACE};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::Ordering;

    const KINDS: [(MediaKind, &str); 2] = [(MediaKind::Video, "mov"), (MediaKind::Image, "png")];

    /// Carpeta de prueba con un original y, aparte, el log.
    struct Caso {
        work: WorkDir,
        logs: WorkDir,
        input: PathBuf,
    }

    impl Caso {
        fn new(name: &str) -> Self {
            let work = WorkDir::new().unwrap();
            let input = work.join(name);
            fs::write(&input, b"original").unwrap();
            Self {
                work,
                logs: WorkDir::new().unwrap(),
                input,
            }
        }

        fn dir(&self) -> PathBuf {
            self.work.join("")
        }

        fn worker(&self, tx: Sender<Msg>) -> Worker {
            worker(falso_ffmpeg(), tx, self.logs.join("tinwe.log"))
        }

        /// Procesa el original y devuelve el único mensaje de error.
        fn error(&self, tool: Herramienta) -> String {
            let (tx, rx) = std::sync::mpsc::channel();
            tool.lanzar(
                self.worker(tx),
                std::slice::from_ref(&self.input),
                &self.dir(),
            );
            let mut errors = Vec::new();
            let mut finished = 0;
            for msg in mensajes(&rx) {
                match msg {
                    Msg::Error { message, .. } => errors.push(message),
                    Msg::Finished => finished += 1,
                    Msg::Progress { .. } => {}
                    Msg::Done { .. } | Msg::Canceled { .. } => panic!("{tool:?}: sin error"),
                }
            }
            assert_eq!((errors.len(), finished), (1, 1), "{tool:?}: {errors:?}");
            errors.remove(0)
        }
    }

    #[test]
    fn un_fallo_no_toca_el_resultado_previo() {
        for tool in HERRAMIENTAS {
            for (kind, ext) in KINDS {
                let caso = Caso::new(&format!("falla.{ext}"));
                let previous = caso.work.join(&tool.resultado("falla", kind));
                fs::write(&previous, b"previo").unwrap();
                // Un aviso de disco lleno de otra corrida no debe confundirse.
                fs::write(caso.logs.join("tinwe.log"), "No space left on device\n").unwrap();
                let before = nombres(&caso.dir());

                let error = caso.error(tool);

                assert!(error.contains("código"), "{error}");
                assert_eq!(fs::read(previous).unwrap(), b"previo");
                assert_eq!(nombres(&caso.dir()), before);
            }
        }
    }

    #[test]
    fn una_salida_vacia_es_error_y_no_deja_restos() {
        for tool in HERRAMIENTAS {
            for (_, ext) in KINDS {
                let caso = Caso::new(&format!("vacio.{ext}"));
                caso.error(tool);
                assert_eq!(nombres(&caso.dir()), [format!("vacio.{ext}")]);
            }
        }
    }

    #[test]
    fn disco_lleno_se_informa_como_tal() {
        for tool in HERRAMIENTAS {
            for (_, ext) in KINDS {
                let caso = Caso::new(&format!("lleno.{ext}"));
                assert_eq!(caso.error(tool), NO_SPACE);
                assert_eq!(nombres(&caso.dir()), [format!("lleno.{ext}")]);
            }
        }
    }

    #[test]
    fn cancelar_avisa_una_vez_y_no_deja_restos() {
        for tool in HERRAMIENTAS {
            for (kind, ext) in KINDS {
                let caso = Caso::new(&format!("lento.{ext}"));
                let previous = caso.work.join(&tool.resultado("lento", kind));
                fs::write(&previous, b"previo").unwrap();
                let before = nombres(&caso.dir());

                let (tx, rx) = std::sync::mpsc::channel();
                let worker = caso.worker(tx);
                let (flag, child) = (worker.cancel_flag.clone(), worker.current_child.clone());
                tool.lanzar(worker, std::slice::from_ref(&caso.input), &caso.dir());

                let limit = Instant::now() + tope();
                match kind {
                    // El progreso pasado el arranque confirma que está codificando
                    // (en Compactor, la segunda pasada empieza en 50%).
                    MediaKind::Video => {
                        let floor = match tool {
                            Herramienta::Compactor => 50.0,
                            Herramienta::Convert => 0.0,
                        };
                        loop {
                            match rx.recv_timeout(tope()).expect("sin progreso") {
                                Msg::Progress { percent, .. } if percent > floor => break,
                                _ => assert!(Instant::now() < limit),
                            }
                        }
                    }
                    // Las imágenes no informan progreso: basta con que haya proceso.
                    MediaKind::Image => {
                        while child.lock().unwrap().is_none() {
                            assert!(Instant::now() < limit, "FFmpeg no arrancó");
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }

                // Igual que la UI: marca la cancelación y mata el proceso.
                flag.store(true, Ordering::SeqCst);
                if let Some(mut process) = child.lock().unwrap().take() {
                    let _ = process.kill();
                    let _ = process.wait();
                }

                let mut counts = (0, 0);
                for msg in mensajes(&rx) {
                    match msg {
                        Msg::Canceled { .. } => counts.0 += 1,
                        Msg::Finished => counts.1 += 1,
                        Msg::Progress { .. } => {}
                        Msg::Done { .. } | Msg::Error { .. } => panic!("{tool:?}: no canceló"),
                    }
                }
                assert_eq!(counts, (1, 1), "{tool:?} {ext}");
                assert_eq!(fs::read(previous).unwrap(), b"previo");
                assert_eq!(nombres(&caso.dir()), before);
            }
        }
    }

    /// Devuelve el permiso de escritura aunque la prueba falle.
    struct SoloLectura(PathBuf);

    impl SoloLectura {
        fn new(dir: PathBuf) -> Self {
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
            Self(dir)
        }
    }

    impl Drop for SoloLectura {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }

    #[test]
    fn carpeta_sin_permiso_da_un_error_claro() {
        for tool in HERRAMIENTAS {
            for (_, ext) in KINDS {
                let caso = Caso::new(&format!("viaje.{ext}"));
                let _guard = SoloLectura::new(caso.dir());
                let error = caso.error(tool);
                assert!(error.contains("permiso"), "{error}");
            }
        }
    }
}

mod real {
    use super::*;
    use crate::output::WorkDir;
    use std::process::{Command, Stdio};

    /// Genera una muestra de 1 s a 160x120 con las fuentes sintéticas de lavfi.
    fn muestra(path: &Path, audio: bool) {
        let image = MediaKind::from_path(path) == MediaKind::Image;
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=160x120:rate=25:duration=1");
        if audio {
            cmd.args(["-f", "lavfi", "-i", "sine=duration=1", "-shortest"]);
        }
        if image {
            cmd.args(["-frames:v", "1"]);
        } else {
            cmd.args(["-pix_fmt", "yuv420p"]);
        }
        let mut child = cmd.arg(path).stdin(Stdio::null()).spawn().unwrap();
        let limit = Instant::now() + tope();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success(), "no se generó {}", path.display());
                return;
            }
            if Instant::now() >= limit {
                let _ = child.kill();
                panic!("FFmpeg no terminó la muestra");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn real(tx: Sender<Msg>, logs: &WorkDir) -> Worker {
        worker(PathBuf::from("ffmpeg"), tx, logs.join("tinwe.log"))
    }

    /// Exige que todo termine en `Done` y devuelve las rutas publicadas.
    fn resultados(rx: &Receiver<Msg>) -> Vec<PathBuf> {
        let mut outputs = Vec::new();
        for msg in mensajes(rx) {
            match msg {
                Msg::Done {
                    output,
                    final_bytes,
                    ..
                } => {
                    assert_eq!(fs::metadata(&output).unwrap().len(), final_bytes);
                    assert!(final_bytes > 0);
                    outputs.push(output);
                }
                Msg::Error { message, .. } => panic!("{message}"),
                Msg::Canceled { .. } => panic!("cancelado"),
                Msg::Progress { .. } | Msg::Finished => {}
            }
        }
        outputs
    }

    /// Dos originales con el mismo nombre base y un resultado previo: dos
    /// resultados nuevos, el previo intacto y ningún temporal.
    fn mismo_nombre(inputs: [&str; 2], audio: bool) {
        for tool in HERRAMIENTAS {
            let (work, logs) = (WorkDir::new().unwrap(), WorkDir::new().unwrap());
            let dir = work.join("");
            let paths = inputs.map(|name| work.join(name));
            for path in &paths {
                muestra(path, audio);
            }
            let kind = MediaKind::from_path(&paths[0]);
            let stem = paths[0].file_stem().unwrap().to_str().unwrap();
            let previous = work.join(&tool.resultado(stem, kind));
            fs::write(&previous, b"previo").unwrap();

            let (tx, rx) = std::sync::mpsc::channel();
            tool.lanzar(real(tx, &logs), &paths, &dir);
            let outputs = resultados(&rx);

            assert_eq!(outputs.len(), 2, "{tool:?}");
            assert_ne!(outputs[0], outputs[1]);
            assert!(!outputs.contains(&previous));
            assert_eq!(fs::read(&previous).unwrap(), b"previo");
            let files = nombres(&dir);
            assert_eq!(files.len(), 5, "{files:?}");
            assert!(!files.iter().any(|f| f.starts_with(".tinwe-")), "{files:?}");
        }
    }

    #[test]
    #[ignore = "requiere ffmpeg en el PATH"]
    fn videos_con_el_mismo_nombre_no_se_pisan() {
        mismo_nombre(["viaje.mov", "viaje.mp4"], true);
    }

    #[test]
    #[ignore = "requiere ffmpeg en el PATH"]
    fn imagenes_con_el_mismo_nombre_no_se_pisan() {
        mismo_nombre(["foto.jpg", "foto.png"], false);
    }

    #[test]
    #[ignore = "requiere ffmpeg en el PATH"]
    fn video_sin_audio() {
        for tool in HERRAMIENTAS {
            let (work, logs) = (WorkDir::new().unwrap(), WorkDir::new().unwrap());
            let input = work.join("mudo.mp4");
            muestra(&input, false);
            let (tx, rx) = std::sync::mpsc::channel();
            tool.lanzar(real(tx, &logs), &[input], &work.join(""));
            assert_eq!(resultados(&rx).len(), 1, "{tool:?}");
        }
    }

    #[test]
    #[ignore = "requiere ffmpeg en el PATH"]
    fn dos_colas_a_la_vez_dan_dos_resultados() {
        for tool in HERRAMIENTAS {
            let (work, logs) = (WorkDir::new().unwrap(), WorkDir::new().unwrap());
            let input = work.join("viaje.mov");
            muestra(&input, true);

            let queues: Vec<Receiver<Msg>> = (0..2)
                .map(|_| {
                    let (tx, rx) = std::sync::mpsc::channel();
                    tool.lanzar(
                        real(tx, &logs),
                        std::slice::from_ref(&input),
                        &work.join(""),
                    );
                    rx
                })
                .collect();
            let outputs: Vec<PathBuf> = queues.iter().flat_map(resultados).collect();

            assert_eq!(outputs.len(), 2, "{tool:?}");
            assert_ne!(outputs[0], outputs[1]);
            assert_eq!(nombres(&work.join("")).len(), 3);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requiere ffmpeg en el PATH"]
    fn dev_full_se_informa_como_disco_lleno() {
        let logs = WorkDir::new().unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let worker = real(tx, &logs);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let args: Vec<String> = [
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=160x120:rate=25:duration=1",
                "-f",
                "mpegts",
                "/dev/full",
                "-progress",
                "pipe:1",
                "-nostats",
            ]
            .map(String::from)
            .to_vec();
            let _ = done_tx.send(worker.run_pass(&args, 1.0, 0.0, 1.0, 1, "Probando"));
        });
        let result = done_rx.recv_timeout(tope()).expect("FFmpeg no terminó");
        assert_eq!(result, Err(crate::output::NO_SPACE.to_string()));
    }
}
