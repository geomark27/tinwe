//! Aplicación egui: estado de la UI, cola de trabajos y renderizado.

use eframe::egui;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::convert::{run_convert_queue, ImageFormat, VideoFormat};
use crate::ffmpeg::{probe_duration, resolve_tool, which_in_path, Worker};
use crate::model::{Job, JobState, MediaKind, Msg};
use crate::queue::{collect_pending, run_queue};
use crate::update::{self, UpdateStatus};
use crate::util::{fmt_size, open_containing_folder, open_file};

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Compactor,
    Convert,
}

/// Estado global de la aplicación de escritorio.
pub struct App {
    section: Section,
    jobs: Vec<Job>,
    convert_jobs: Vec<Job>,
    next_id: u64,
    target_mb: String,
    max_height_idx: usize,
    out_dir: Option<PathBuf>,
    running: bool,
    convert_running: bool,
    cancel_flag: Arc<AtomicBool>,
    current_child: Arc<Mutex<Option<Child>>>,
    rx: Option<Receiver<Msg>>,
    convert_rx: Option<Receiver<Msg>>,
    /// Hilo de trabajo en curso (solo hay uno a la vez).
    worker_thread: Option<JoinHandle<()>>,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    ffmpeg_missing: bool,
    update_status: Arc<Mutex<UpdateStatus>>,
    /// Textura del logo, cargada de forma diferida en el primer frame.
    logo: Option<egui::TextureHandle>,
    /// Ruta del archivo de registro (stderr de FFmpeg de la última corrida).
    log_path: PathBuf,
    convert_video_format: VideoFormat,
    convert_image_format: ImageFormat,
    convert_out_dir: Option<PathBuf>,
}

impl App {
    pub fn new() -> Self {
        let ffmpeg = resolve_tool("ffmpeg.exe", "ffmpeg");
        let ffprobe = resolve_tool("ffprobe.exe", "ffprobe");
        let tool_missing = |tool: &PathBuf| !tool.exists() && which_in_path(tool).is_none();
        let missing = tool_missing(&ffmpeg) || tool_missing(&ffprobe);

        // Un build de prueba es portable: no modifica accesos de la instalación
        // oficial ni se registra en el menú Inicio.
        // Las pruebas tampoco tocan el sistema ni la red.
        let isolated = cfg!(feature = "test-build") || cfg!(test);
        if !isolated {
            std::thread::spawn(crate::install::ensure_start_menu_shortcut);
        }

        // Comprueba en segundo plano si hay una versión nueva, sin bloquear la UI.
        // En modo prueba se desactiva para que nunca reemplace este ejecutable.
        let update_status = Arc::new(Mutex::new(if isolated {
            UpdateStatus::UpToDate
        } else {
            UpdateStatus::Checking
        }));
        if !isolated {
            let status = update_status.clone();
            std::thread::spawn(move || {
                // Un error al arrancar (sin internet, límite de API) se trata como
                // "al día" para no molestar con un aviso rojo.
                let next = match update::check_latest() {
                    Ok(Some(version)) => UpdateStatus::Available(version),
                    _ => UpdateStatus::UpToDate,
                };
                *status.lock().unwrap() = next;
            });
        }

        Self {
            section: Section::Compactor,
            jobs: Vec::new(),
            convert_jobs: Vec::new(),
            next_id: 1,
            target_mb: "90".to_string(),
            max_height_idx: 0,
            out_dir: None,
            running: false,
            convert_running: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            current_child: Arc::new(Mutex::new(None)),
            rx: None,
            convert_rx: None,
            worker_thread: None,
            ffmpeg,
            ffprobe,
            ffmpeg_missing: missing,
            update_status,
            logo: None,
            log_path: std::env::temp_dir().join(if cfg!(feature = "test-build") {
                "tinwe-test.log"
            } else {
                "tinwe.log"
            }),
            convert_video_format: VideoFormat::Mp4,
            convert_image_format: ImageFormat::Jpeg,
            convert_out_dir: None,
        }
    }

    /// Carga el logo como textura la primera vez (necesita el `Context` de egui,
    /// que no existe todavía en `new`). Si el PNG no es válido, se omite.
    fn ensure_logo(&mut self, ctx: &egui::Context) {
        if self.logo.is_some() {
            return;
        }
        if let Ok(icon) = eframe::icon_data::from_png_bytes(crate::ICON_PNG) {
            let image = egui::ColorImage::from(icon);
            self.logo = Some(ctx.load_texture("logo", image, egui::TextureOptions::LINEAR));
        }
    }

    /// Dibuja el banner de actualización según el estado actual y gestiona el
    /// botón "Actualizar ahora" (que lanza la descarga en un hilo aparte).
    fn show_update_banner(&mut self, ui: &mut egui::Ui) {
        let status = self.update_status.lock().unwrap().clone();
        match status {
            UpdateStatus::Available(version) => {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(96, 205, 128),
                        format!("Nueva versión {version} disponible."),
                    );
                    if ui.button("Actualizar ahora").clicked() {
                        *self.update_status.lock().unwrap() = UpdateStatus::Downloading;
                        let status = self.update_status.clone();
                        std::thread::spawn(move || {
                            let next = match update::self_update(&version) {
                                Ok(()) => UpdateStatus::Updated(version.clone()),
                                Err(e) => UpdateStatus::Error(e),
                            };
                            *status.lock().unwrap() = next;
                        });
                    }
                });
            }
            UpdateStatus::Downloading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Descargando actualización…");
                });
            }
            UpdateStatus::Updated(version) => {
                ui.colored_label(
                    egui::Color32::from_rgb(96, 205, 128),
                    format!("Actualizado a {version}. Cierra y vuelve a abrir la app."),
                );
            }
            UpdateStatus::Error(e) => {
                ui.colored_label(
                    egui::Color32::from_rgb(248, 113, 113),
                    format!("No se pudo actualizar: {e}"),
                );
            }
            UpdateStatus::Checking | UpdateStatus::UpToDate => {}
        }
    }

    /// `true` si hay una comprobación o descarga de actualización en curso.
    fn update_in_progress(&self) -> bool {
        matches!(
            *self.update_status.lock().unwrap(),
            UpdateStatus::Checking | UpdateStatus::Downloading
        )
    }

    /// Detiene y limpia el proceso de FFmpeg en curso, si lo hay. Se usa al
    /// cancelar y al cerrar la app para no dejar procesos huérfanos.
    fn stop_current_child(&self) {
        if let Some(mut child) = self.current_child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Cancela y espera (hasta 5 s) a que el hilo de trabajo termine, para que
    /// alcance a borrar sus temporales antes de salir.
    fn shutdown(&mut self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            // Se repite por si el hilo lanzó un proceso justo al cancelar.
            self.stop_current_child();
            if self.worker_thread.as_ref().is_none_or(|t| t.is_finished()) {
                if let Some(thread) = self.worker_thread.take() {
                    let _ = thread.join();
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Añade un archivo (video o imagen) a la cola, evitando duplicados.
    fn add_file(&mut self, path: PathBuf) {
        if self.jobs.iter().any(|j| j.input == path) {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archivo")
            .to_string();
        let kind = MediaKind::from_path(&path);
        let orig_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
        // Solo los videos necesitan la duración (para calcular el bitrate).
        let duration = match kind {
            MediaKind::Video => probe_duration(&self.ffprobe, &path).ok(),
            MediaKind::Image => None,
        };
        self.jobs.push(Job {
            id,
            input: path,
            name,
            kind,
            orig_bytes,
            duration,
            output: None,
            state: JobState::Queued,
            progress: 0.0,
            status: "En cola".to_string(),
        });
    }

    /// Añade un archivo a la cola independiente del módulo Convert.
    fn add_convert_file(&mut self, path: PathBuf) {
        if self.convert_jobs.iter().any(|job| job.input == path) {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("archivo")
            .to_string();
        let kind = MediaKind::from_path(&path);
        let orig_bytes = std::fs::metadata(&path).ok().map(|metadata| metadata.len());
        let duration = match kind {
            MediaKind::Video => probe_duration(&self.ffprobe, &path).ok(),
            MediaKind::Image => None,
        };
        self.convert_jobs.push(Job {
            id,
            input: path,
            name,
            kind,
            orig_bytes,
            duration,
            output: None,
            state: JobState::Queued,
            progress: 0.0,
            status: "En cola para convertir".to_string(),
        });
    }

    fn busy(&self) -> bool {
        self.running || self.convert_running
    }

    /// Altura máxima (px) según la opción de resolución seleccionada; 0 = no escalar.
    fn max_height_value(&self) -> u32 {
        match self.max_height_idx {
            0 => 1080,
            1 => 720,
            _ => 0,
        }
    }

    /// Lanza el hilo de trabajo que procesa todos los videos en cola.
    fn start_run(&mut self) {
        if self.busy() {
            return;
        }
        let target_mb: u32 = self.target_mb.trim().parse().unwrap_or(90).max(5);
        let max_height = self.max_height_value();
        // Solo los trabajos en cola (idempotente: no re-procesa los ya terminados).
        let pending = collect_pending(&self.jobs);
        if pending.is_empty() {
            return;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        self.rx = Some(rx);
        self.running = true;
        self.cancel_flag.store(false, Ordering::SeqCst);

        for job in self.jobs.iter_mut() {
            if job.state == JobState::Queued {
                job.status = "En cola".to_string();
            }
        }

        // Empieza un registro nuevo para esta corrida (trunca el anterior).
        let _ = std::fs::File::create(&self.log_path);

        let out_dir = self.out_dir.clone();
        let worker = Worker {
            ffmpeg: self.ffmpeg.clone(),
            tx,
            cancel_flag: self.cancel_flag.clone(),
            current_child: self.current_child.clone(),
            log_path: self.log_path.clone(),
        };

        self.worker_thread = Some(std::thread::spawn(move || {
            run_queue(worker, pending, target_mb, max_height, out_dir);
        }));
    }

    /// Lanza el módulo Convert en su propio hilo de trabajo.
    fn start_convert(&mut self) {
        if self.busy() {
            return;
        }
        let pending = collect_pending(&self.convert_jobs);
        if pending.is_empty() {
            return;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        self.convert_rx = Some(rx);
        self.convert_running = true;
        self.cancel_flag.store(false, Ordering::SeqCst);
        for job in &mut self.convert_jobs {
            if job.state == JobState::Queued {
                job.status = "En cola para convertir".to_string();
            }
        }

        let _ = std::fs::File::create(&self.log_path);
        let worker = Worker {
            ffmpeg: self.ffmpeg.clone(),
            tx,
            cancel_flag: self.cancel_flag.clone(),
            current_child: self.current_child.clone(),
            log_path: self.log_path.clone(),
        };
        let video_format = self.convert_video_format;
        let image_format = self.convert_image_format;
        let out_dir = self.convert_out_dir.clone();
        self.worker_thread = Some(std::thread::spawn(move || {
            run_convert_queue(worker, pending, video_format, image_format, out_dir);
        }));
    }

    /// Drena los mensajes del hilo de trabajo y actualiza el estado de los jobs.
    ///
    /// `running` baja únicamente con la señal explícita `Msg::Finished` del
    /// hilo de trabajo (o si el canal se desconecta porque el hilo murió),
    /// nunca infiriéndolo del estado de los jobs: entre el clic y el primer
    /// `Progress` —o entre un job y el siguiente— hay instantes sin ningún
    /// `Processing` que un heurístico confundiría con "la cola terminó".
    fn poll(&mut self) {
        let finished = self
            .rx
            .as_ref()
            .map(|rx| drain_messages(rx, &mut self.jobs, false))
            .unwrap_or(false);
        if finished {
            self.running = false;
            self.rx = None;
        }

        let convert_finished = self
            .convert_rx
            .as_ref()
            .map(|rx| drain_messages(rx, &mut self.convert_jobs, true))
            .unwrap_or(false);
        if convert_finished {
            self.convert_running = false;
            self.convert_rx = None;
        }
    }
}

/// Aplica a una cola visible todos los mensajes pendientes de su worker.
fn drain_messages(rx: &Receiver<Msg>, jobs: &mut [Job], converting: bool) -> bool {
    let mut finished = false;
    loop {
        let msg = match rx.try_recv() {
            Ok(message) => message,
            Err(std::sync::mpsc::TryRecvError::Empty) => break,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                finished = true;
                break;
            }
        };
        match msg {
            Msg::Progress { id, percent, phase } => {
                if let Some(job) = jobs.iter_mut().find(|job| job.id == id) {
                    job.state = JobState::Processing;
                    job.progress = percent;
                    job.status = if percent <= 0.0 {
                        phase.to_string()
                    } else {
                        format!("{phase} · {}%", percent.round())
                    };
                }
            }
            Msg::Done {
                id,
                output,
                final_bytes,
                warning,
            } => {
                if let Some(job) = jobs.iter_mut().find(|job| job.id == id) {
                    job.state = JobState::Done;
                    job.progress = 100.0;
                    let base = if converting {
                        format!("Convertido ({})", fmt_size(final_bytes))
                    } else {
                        let saved = job.orig_bytes.filter(|&bytes| bytes > 0).map(|bytes| {
                            (100.0 * (1.0 - final_bytes as f64 / bytes as f64)).round() as i64
                        });
                        match saved {
                            Some(percent) if percent > 0 => format!(
                                "Listo · {percent}% más liviano ({})",
                                fmt_size(final_bytes)
                            ),
                            _ => format!("Listo ({})", fmt_size(final_bytes)),
                        }
                    };
                    job.status = match warning {
                        Some(message) => format!("⚠ {base} — {message}"),
                        None => base,
                    };
                    job.output = Some(output);
                }
            }
            Msg::Error { id, message } => {
                if let Some(job) = jobs.iter_mut().find(|job| job.id == id) {
                    job.state = JobState::Error;
                    job.status = format!("Error: {message}");
                }
            }
            Msg::Canceled { id } => {
                if let Some(job) = jobs.iter_mut().find(|job| job.id == id) {
                    job.state = JobState::Queued;
                    job.progress = 0.0;
                    job.status = "Cancelado".to_string();
                }
            }
            Msg::Finished => finished = true,
        }
    }
    finished
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    fn show_section_settings(&mut self, ui: &mut egui::Ui) {
        match self.section {
            Section::Compactor => {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.label("🎯 Tamaño objetivo (MB)");
                        ui.add(egui::TextEdit::singleline(&mut self.target_mb).desired_width(80.0));
                        ui.small("Menor número = menor peso.");
                    });
                    ui.add_space(20.0);
                    ui.vertical(|ui| {
                        ui.label("📐 Resolución máxima");
                        egui::ComboBox::from_id_source("max_height")
                            .width(190.0)
                            .selected_text(match self.max_height_idx {
                                0 => "1080p (Full HD)",
                                1 => "720p (HD)",
                                _ => "Original (sin cambiar)",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.max_height_idx,
                                    0,
                                    "1080p (Full HD) · recomendado",
                                );
                                ui.selectable_value(
                                    &mut self.max_height_idx,
                                    1,
                                    "720p (HD) · más liviano",
                                );
                                ui.selectable_value(
                                    &mut self.max_height_idx,
                                    2,
                                    "Original (sin cambiar tamaño)",
                                );
                            });
                        ui.small("Nunca agranda el archivo.");
                    });
                    ui.add_space(20.0);
                    output_dir_control(
                        ui,
                        &mut self.out_dir,
                        180.0,
                        "El resultado usa el sufijo «_comp».",
                    );
                });
            }
            Section::Convert => {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.label("🎬 Videos a");
                        egui::ComboBox::from_id_source("convert_video_format")
                            .width(175.0)
                            .selected_text(self.convert_video_format.label())
                            .show_ui(ui, |ui| {
                                for format in VideoFormat::ALL {
                                    ui.selectable_value(
                                        &mut self.convert_video_format,
                                        format,
                                        format.label(),
                                    );
                                }
                            });
                        ui.small("Se aplica a todos los videos de la cola.");
                    });
                    ui.add_space(20.0);
                    ui.vertical(|ui| {
                        ui.label("🖼 Imágenes a");
                        egui::ComboBox::from_id_source("convert_image_format")
                            .width(175.0)
                            .selected_text(self.convert_image_format.label())
                            .show_ui(ui, |ui| {
                                for format in ImageFormat::ALL {
                                    ui.selectable_value(
                                        &mut self.convert_image_format,
                                        format,
                                        format.label(),
                                    );
                                }
                            });
                        ui.small("Se aplica a todas las imágenes de la cola.");
                    });
                    ui.add_space(20.0);
                    output_dir_control(
                        ui,
                        &mut self.convert_out_dir,
                        150.0,
                        "El resultado usa el sufijo «_convertido».",
                    );
                });
            }
        }
    }

    fn show_footer(&mut self, ui: &mut egui::Ui) {
        let converting = self.section == Section::Convert;
        let jobs = if converting {
            &self.convert_jobs
        } else {
            &self.jobs
        };
        let running = if converting {
            self.convert_running
        } else {
            self.running
        };
        let done = jobs
            .iter()
            .filter(|job| job.state == JobState::Done)
            .count();
        let pending = jobs
            .iter()
            .filter(|job| job.state == JobState::Queued)
            .count();
        let summary = if jobs.is_empty() {
            "Sin archivos en cola".to_string()
        } else {
            format!(
                "{} archivo(s) · {} listo(s) · {} en cola",
                jobs.len(),
                done,
                pending
            )
        };

        ui.horizontal(|ui| {
            ui.label(summary);
            if running {
                ui.spinner();
                ui.label(if converting {
                    "Convirtiendo…"
                } else {
                    "Comprimiendo…"
                });
            }
            if self.log_path.exists() && ui.button("Ver registro").clicked() {
                open_file(&self.log_path);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_start = !self.busy() && pending > 0 && !self.ffmpeg_missing;
                let label = if converting {
                    "Convertir todo"
                } else {
                    "Comprimir todo"
                };
                if ui
                    .add_enabled(can_start, egui::Button::new(label))
                    .clicked()
                {
                    if converting {
                        self.start_convert();
                    } else {
                        self.start_run();
                    }
                }
                if ui
                    .add_enabled(running, egui::Button::new("Cancelar"))
                    .clicked()
                {
                    self.cancel_flag.store(true, Ordering::SeqCst);
                    self.stop_current_child();
                }
            });
        });
    }

    fn show_workspace(&mut self, ui: &mut egui::Ui) {
        let converting = self.section == Section::Convert;
        let frame = egui::Frame::none()
            .stroke(egui::Stroke::new(1.5_f32, egui::Color32::from_gray(90)))
            .rounding(12.0)
            .inner_margin(egui::Margin::symmetric(20.0, 30.0));
        let mut selected_files = None;
        frame.show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(if converting {
                        "Arrastra aquí lo que quieras convertir"
                    } else {
                        "Arrastra aquí lo que quieras comprimir"
                    })
                    .strong(),
                );
                ui.label("Puedes mezclar videos e imágenes en la misma cola");
                ui.small(
                    "Videos: MP4, MOV, AVI, MKV, M4V, WMV, WEBM · Imágenes: JPG, PNG, WEBP, BMP, TIFF, HEIC",
                );
                ui.add_space(4.0);
                if ui.button("Elegir archivos…").clicked() {
                    selected_files = rfd::FileDialog::new()
                        .add_filter(
                            "Videos e imágenes",
                            &[
                                "mp4", "mov", "avi", "mkv", "m4v", "wmv", "webm", "jpg",
                                "jpeg", "png", "webp", "bmp", "tif", "tiff", "heic",
                            ],
                        )
                        .pick_files();
                }
            });
        });
        if let Some(files) = selected_files {
            for file in files {
                if converting {
                    self.add_convert_file(file);
                } else {
                    self.add_file(file);
                }
            }
        }

        ui.add_space(16.0);
        let can_edit = !self.busy();
        let video_label = self.convert_video_format.label();
        let image_label = self.convert_image_format.label();
        let target_label = format!("objetivo {} MB", self.target_mb);
        let jobs = if converting {
            &mut self.convert_jobs
        } else {
            &mut self.jobs
        };
        let mut clear_done = false;
        let mut clear_all = false;
        if !jobs.is_empty() {
            ui.horizontal(|ui| {
                let has_done = jobs
                    .iter()
                    .any(|job| matches!(job.state, JobState::Done | JobState::Error));
                if ui
                    .add_enabled(
                        can_edit && has_done,
                        egui::Button::new("🧹 Quitar terminados"),
                    )
                    .clicked()
                {
                    clear_done = true;
                }
                if ui
                    .add_enabled(can_edit, egui::Button::new("🗑 Quitar todos"))
                    .clicked()
                {
                    clear_all = true;
                }
            });
            ui.add_space(8.0);
        }

        let mut to_remove = None;
        let mut to_open = None;
        for job in jobs.iter() {
            let card = egui::Frame::none()
                .fill(egui::Color32::from_gray(30))
                .rounding(10.0)
                .inner_margin(egui::Margin::symmetric(14.0, 12.0));
            card.show(ui, |ui| {
                ui.horizontal(|ui| {
                    let icon = match job.kind {
                        MediaKind::Video => "🎬",
                        MediaKind::Image => "🖼",
                    };
                    ui.label(egui::RichText::new(format!("{icon} {}", job.name)).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(can_edit, egui::Button::new("✕")).clicked() {
                            to_remove = Some(job.id);
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(
                        job.orig_bytes
                            .map(fmt_size)
                            .unwrap_or_else(|| "…".to_string()),
                    );
                    ui.label("→");
                    if converting {
                        ui.label(match job.kind {
                            MediaKind::Video => video_label,
                            MediaKind::Image => image_label,
                        });
                    } else {
                        ui.label(&target_label);
                    }
                });
                ui.add(egui::ProgressBar::new(job.progress / 100.0).desired_height(6.0));
                ui.horizontal(|ui| {
                    if job.state == JobState::Processing {
                        ui.spinner();
                    }
                    ui.label(&job.status);
                    if let Some(output) =
                        job.output.as_ref().filter(|_| job.state == JobState::Done)
                    {
                        if ui.link("Ver archivo").clicked() {
                            to_open = Some(output.clone());
                        }
                    }
                });
            });
            ui.add_space(10.0);
        }

        if clear_done {
            jobs.retain(|job| !matches!(job.state, JobState::Done | JobState::Error));
        }
        if clear_all {
            jobs.clear();
        }
        if let Some(id) = to_remove {
            jobs.retain(|job| job.id != id);
        }
        if let Some(path) = to_open {
            open_containing_folder(&path);
        }
    }
}

fn output_dir_control(ui: &mut egui::Ui, out_dir: &mut Option<PathBuf>, width: f32, help: &str) {
    ui.vertical(|ui| {
        ui.label("📁 Carpeta de salida");
        ui.horizontal(|ui| {
            let mut text = out_dir
                .as_ref()
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_else(|| "Misma carpeta del original".to_string());
            ui.add(
                egui::TextEdit::singleline(&mut text)
                    .desired_width(width)
                    .interactive(false),
            );
            if ui.button("Elegir…").clicked() {
                if let Some(directory) = rfd::FileDialog::new().pick_folder() {
                    *out_dir = Some(directory);
                }
            }
            if ui.button("↺").clicked() {
                *out_dir = None;
            }
        });
        ui.small(help);
    });
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // TINWE usa una identidad visual oscura consistente. Forzarla aquí evita
        // mezclar paneles claros del tema de Windows con tarjetas oscuras fijas.
        ctx.set_visuals(egui::Visuals::dark());
        self.poll();
        self.ensure_logo(ctx);
        if self.busy() || self.update_in_progress() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        // Drag & drop de archivos
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for path in dropped {
            match self.section {
                Section::Compactor => self.add_file(path),
                Section::Convert => self.add_convert_file(path),
            }
        }

        let logo_id = self.logo.as_ref().map(|t| t.id());
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if let Some(id) = logo_id {
                    ui.add(egui::Image::new(egui::load::SizedTexture::new(
                        id,
                        egui::vec2(36.0, 36.0),
                    )));
                    ui.add_space(4.0);
                }
                ui.heading("TINWE");
                if cfg!(feature = "test-build") {
                    ui.colored_label(egui::Color32::from_rgb(251, 191, 36), "MODO PRUEBA");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(format!("v{}", update::current_version()));
                });
            });
            ui.label("Tu herramienta local para comprimir y convertir archivos con FFmpeg.");
            if self.ffmpeg_missing {
                ui.colored_label(
                    egui::Color32::from_rgb(248, 113, 113),
                    "No se encontró FFmpeg. Descomprime el .zip completo: la app y la carpeta \
                     'ffmpeg' deben quedar juntas en el mismo lugar.",
                );
            }
            self.show_update_banner(ui);
            ui.separator();
            let can_switch = !self.busy();
            ui.add_enabled_ui(can_switch, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.section, Section::Compactor, "🗜 Compactor");
                    ui.selectable_value(&mut self.section, Section::Convert, "🔄 Convert");
                });
            });
            ui.separator();
            ui.add_enabled_ui(can_switch, |ui| self.show_section_settings(ui));
            ui.add_space(10.0);
        });

        egui::TopBottomPanel::bottom("footer").show(ctx, |ui| {
            ui.add_space(6.0);
            self.show_footer(ui);
            ui.add_space(6.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.show_workspace(ui));
        });
    }

    /// Se ejecuta al cerrar la ventana: detiene cualquier FFmpeg en curso para
    /// que no quede un proceso huérfano corriendo en segundo plano.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::App;
    use crate::model::{Job, JobState, MediaKind};
    use crate::output::WorkDir;
    use crate::pruebas_ffmpeg::{falso_ffmpeg, nombres, tope};
    use std::fs;
    use std::path::Path;
    use std::time::{Duration, Instant};

    /// App con el FFmpeg falso, un video en cola y el log fuera de `dir`.
    fn app(dir: &Path, logs: &WorkDir, input: &str) -> App {
        let input = dir.join(input);
        fs::write(&input, b"original").unwrap();
        let mut app = App::new();
        app.ffmpeg = falso_ffmpeg();
        app.log_path = logs.join("tinwe.log");
        app.jobs.push(Job {
            id: 1,
            name: "video".to_string(),
            input,
            kind: MediaKind::Video,
            orig_bytes: Some(8),
            duration: Some(10.0),
            output: None,
            state: JobState::Queued,
            progress: 0.0,
            status: String::new(),
        });
        app
    }

    #[test]
    fn dos_inicios_seguidos_procesan_cada_trabajo_una_vez() {
        let (work, logs) = (WorkDir::new().unwrap(), WorkDir::new().unwrap());
        let dir = work.join("");
        let mut app = app(&dir, &logs, "viaje.mov");
        app.start_run();
        app.start_run();

        let limit = Instant::now() + tope();
        while app.running {
            assert!(Instant::now() < limit, "la cola no terminó");
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        app.start_run();

        assert!(!app.running);
        assert_eq!(app.jobs[0].state, JobState::Done);
        assert_eq!(nombres(&dir), ["viaje.mov", "viaje_comp.mp4"]);
        app.shutdown();
    }

    #[test]
    fn sin_trabajos_no_arranca() {
        let mut app = App::new();
        app.start_run();
        assert!(!app.running);
        assert!(app.rx.is_none());
        assert!(app.worker_thread.is_none());
    }

    #[test]
    fn cerrar_durante_una_codificacion_deja_la_carpeta_limpia() {
        let (work, logs) = (WorkDir::new().unwrap(), WorkDir::new().unwrap());
        let dir = work.join("");
        let mut app = app(&dir, &logs, "lento.mov");
        app.start_run();

        // Espera a la segunda pasada, que ya está escribiendo su temporal.
        let limit = Instant::now() + tope();
        while app.jobs[0].progress <= 50.0 {
            assert!(Instant::now() < limit, "no llegó a la segunda pasada");
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }

        let start = Instant::now();
        app.shutdown();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(app.worker_thread.is_none());
        assert_eq!(nombres(&dir), ["lento.mov"]);
    }
}
