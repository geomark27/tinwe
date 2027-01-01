//! Escritura segura de resultados, compartida por Compactor y Convert.
//!
//! FFmpeg nunca escribe sobre el nombre definitivo. Cada trabajo codifica en un
//! temporal propio dentro de la carpeta de destino y, solo si termina bien, se
//! publica con un nombre libre. Así ningún resultado pisa ni borra un archivo
//! ajeno, aunque haya dos instancias de la app trabajando en la misma carpeta.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Tope de sufijos numéricos (`_2`, `_3`, …) que se prueban al publicar.
const MAX_SUFFIX: u32 = 9_999;

/// Texto único entre hilos, instancias y ejecuciones, para nombrar temporales.
fn unique_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{nanos}-{n}", std::process::id())
}

/// Traduce un error de disco a un mensaje que el usuario pueda resolver.
fn io_message(error: &io::Error, dir: &Path) -> String {
    let dir = dir.display();
    match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            format!("no hay permiso para escribir en {dir}; elige otra carpeta de salida")
        }
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => NO_SPACE.to_string(),
        ErrorKind::NotFound => format!("la carpeta de salida no existe: {dir}"),
        _ => format!("no se pudo escribir en {dir}: {error}"),
    }
}

/// Mensaje único para la falta de espacio, la detecte la app o FFmpeg.
pub const NO_SPACE: &str = "no hay espacio suficiente en el disco";

/// Repite una operación de disco unos instantes antes de rendirse. En Windows, el
/// antivirus o el indexador pueden retener un archivo recién escrito.
fn with_retries(mut operation: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..5 {
        match operation() {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                std::thread::sleep(Duration::from_millis(60));
            }
            result => return result,
        }
    }
    operation()
}

/// Resultado en preparación. Si se descarta sin publicar, borra su temporal.
pub struct PendingOutput {
    dir: PathBuf,
    base: String,
    ext: &'static str,
    temp: PathBuf,
}

impl PendingOutput {
    /// Reserva un temporal para `{nombre}{suffix}.{ext}` en `out_dir` o junto al
    /// original. Falla antes de codificar si la carpeta no admite escritura.
    pub fn new(
        out_dir: &Option<PathBuf>,
        input: &Path,
        suffix: &str,
        ext: &'static str,
    ) -> Result<Self, String> {
        let dir = out_dir
            .clone()
            .or_else(|| input.parent().map(Path::to_path_buf))
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| PathBuf::from("."));
        let stem = input
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("archivo");
        // Conserva la extensión: FFmpeg deduce de ella el formato de salida.
        let temp = dir.join(format!(".tinwe-{}.{ext}", unique_token()));
        create_exclusive(&temp).map_err(|e| io_message(&e, &dir))?;
        Ok(Self {
            base: format!("{stem}{suffix}"),
            dir,
            ext,
            temp,
        })
    }

    /// Ruta donde debe escribir FFmpeg. Es propia de este trabajo.
    pub fn path(&self) -> &Path {
        &self.temp
    }

    /// Publica el temporal con el primer nombre libre, sin sobrescribir nunca.
    /// Devuelve la ruta definitiva y su tamaño en bytes.
    pub fn publish(self) -> Result<(PathBuf, u64), String> {
        let bytes = fs::metadata(&self.temp)
            .map_err(|e| format!("no se pudo leer el resultado: {e}"))?
            .len();
        if bytes == 0 {
            return Err("FFmpeg no generó contenido".to_string());
        }

        for n in 1..=MAX_SUFFIX {
            let name = match n {
                1 => format!("{}.{}", self.base, self.ext),
                _ => format!("{}_{n}.{}", self.base, self.ext),
            };
            let target = self.dir.join(name);
            // `rename` reemplaza el destino, así que primero se reserva el nombre
            // con una creación exclusiva: solo un proceso puede conseguirla.
            match create_exclusive(&target) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(io_message(&e, &self.dir)),
            }
            if let Err(e) = with_retries(|| fs::rename(&self.temp, &target)) {
                let _ = with_retries(|| fs::remove_file(&target));
                return Err(io_message(&e, &self.dir));
            }
            return Ok((target, bytes));
        }
        Err(format!(
            "ya existen demasiados archivos llamados {}",
            self.base
        ))
    }
}

impl Drop for PendingOutput {
    fn drop(&mut self) {
        // Tras publicar, el temporal ya no existe y esto no hace nada.
        let _ = with_retries(|| fs::remove_file(&self.temp));
    }
}

/// Crea un archivo vacío solo si el nombre está libre.
fn create_exclusive(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map(drop)
}

/// Carpeta temporal exclusiva de un trabajo, para los registros de las dos
/// pasadas y los ensayos JPEG. Se borra entera al soltarla.
pub struct WorkDir(PathBuf);

impl WorkDir {
    pub fn new() -> Result<Self, String> {
        let temp = std::env::temp_dir();
        let path = temp.join(format!("tinwe-{}", unique_token()));
        fs::create_dir(&path).map_err(|e| io_message(&e, &temp))?;
        Ok(Self(path))
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = with_retries(|| fs::remove_dir_all(&self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::{PendingOutput, WorkDir};
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const RACE_DIR: &str = "TINWE_TEST_RACE_DIR";

    fn pending(dir: &Path) -> PendingOutput {
        PendingOutput::new(
            &Some(dir.to_path_buf()),
            Path::new("viaje.mov"),
            "_comp",
            "mp4",
        )
        .unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn publica_con_sufijo_sin_tocar_los_existentes() {
        let work = WorkDir::new().unwrap();
        let dir = work.join("");
        fs::write(dir.join("viaje_comp.mp4"), b"previo").unwrap();

        for expected in ["viaje_comp_2.mp4", "viaje_comp_3.mp4"] {
            let output = pending(&dir);
            fs::write(output.path(), expected).unwrap();
            let (path, bytes) = output.publish().unwrap();
            assert_eq!(path, dir.join(expected));
            assert_eq!(bytes, expected.len() as u64);
            assert_eq!(fs::read_to_string(path).unwrap(), expected);
        }

        assert_eq!(fs::read(dir.join("viaje_comp.mp4")).unwrap(), b"previo");
        assert_eq!(names(&dir).len(), 3);
    }

    #[test]
    fn descartar_borra_solo_el_temporal_propio() {
        let work = WorkDir::new().unwrap();
        let dir = work.join("");
        fs::write(dir.join("viaje_comp.mp4"), b"previo").unwrap();
        let output = pending(&dir);
        fs::write(output.path(), b"a medias").unwrap();
        drop(output);
        assert_eq!(names(&dir), ["viaje_comp.mp4"]);
        assert_eq!(fs::read(dir.join("viaje_comp.mp4")).unwrap(), b"previo");
    }

    #[test]
    fn un_resultado_vacio_no_se_publica() {
        let work = WorkDir::new().unwrap();
        let dir = work.join("");
        assert!(pending(&dir).publish().is_err());
        assert!(names(&dir).is_empty());
    }

    #[test]
    fn carpeta_inexistente_da_un_mensaje_claro() {
        let work = WorkDir::new().unwrap();
        let missing = Some(work.join("no-existe"));
        let error = PendingOutput::new(&missing, Path::new("a.mov"), "_comp", "mp4")
            .err()
            .unwrap();
        assert!(error.contains("no existe"), "{error}");
    }

    #[test]
    fn la_carpeta_de_trabajo_se_borra_al_soltarla() {
        let work = WorkDir::new().unwrap();
        let path: PathBuf = work.join("");
        fs::write(work.join("pasada-0.log.temp"), b"x").unwrap();
        drop(work);
        assert!(!path.exists());
    }

    /// Lo ejecutan los procesos hijos de la prueba siguiente; suelta no hace nada.
    #[test]
    fn proceso_hijo_que_compite() {
        let Some(dir) = std::env::var_os(RACE_DIR).map(PathBuf::from) else {
            return;
        };
        for n in 0..25 {
            let output = pending(&dir);
            fs::write(output.path(), format!("{}-{n}", std::process::id())).unwrap();
            output.publish().unwrap();
        }
    }

    #[test]
    fn varios_procesos_con_el_mismo_nombre_no_se_pisan() {
        let work = WorkDir::new().unwrap();
        let dir = work.join("");
        let children: Vec<_> = (0..3)
            .map(|_| {
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "output::tests::proceso_hijo_que_compite"])
                    .env(RACE_DIR, &dir)
                    .spawn()
                    .unwrap()
            })
            .collect();
        for mut child in children {
            assert!(child.wait().unwrap().success());
        }
        // 75 publicaciones: 75 archivos y 75 contenidos distintos.
        let contents: BTreeSet<String> = names(&dir)
            .iter()
            .map(|name| fs::read_to_string(dir.join(name)).unwrap())
            .collect();
        assert_eq!(names(&dir).len(), 75);
        assert_eq!(contents.len(), 75);
    }
}
