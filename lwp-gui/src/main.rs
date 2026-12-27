use gtk::prelude::*;
use lwp::config;
use lwp::ipc::{self, Request, StatusInfo};
use lwp::prepare::{self, PrepareOptions, Progress};
use lwp::cache;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

enum Msg {
    Status(String),
    Percent(f64),
    Done(Result<String, String>),
    Action(Result<String, String>),
}

struct Ui {
    window: gtk::Window,
    status_label: gtk::Label,
    detail_label: gtk::Label,
    chooser: gtk::FileChooserButton,
    preset: gtk::ComboBoxText,
    fps: gtk::SpinButton,
    crf: gtk::SpinButton,
    fit: gtk::ComboBoxText,
    dim: gtk::Scale,
    apply_btn: gtk::Button,
    pause_btn: gtk::Button,
    stop_btn: gtk::Button,
    clear_btn: gtk::Button,
    progress_bar: gtk::ProgressBar,
    progress_label: gtk::Label,
    is_paused: Cell<bool>,
    busy: Cell<bool>,
    current_rendition: RefCell<Option<String>>,
    tx: glib::Sender<Msg>,
}

fn rpc(req: Request) -> Result<String, String> {
    ipc::send_request(&req)
        .map_err(|e| format!("{e:#}"))
        .and_then(|r| {
            if r.ok {
                Ok(r.message.unwrap_or_default())
            } else {
                Err(r.error.unwrap_or_else(|| "request failed".into()))
            }
        })
}

fn refresh(ui: &Rc<Ui>) {
    let status = ipc::send_request(&Request::Status)
        .ok()
        .filter(|r| r.ok)
        .and_then(|r| r.status);
    match status {
        Some(st) => apply_status(ui, &st),
        None => {
            ui.status_label.set_text("Live wallpaper: stopped");
            ui.detail_label
                .set_text("No active session. Pick a video, GIF or image and press Apply.");
            ui.is_paused.set(false);
            ui.pause_btn.set_label("Pause");
            ui.pause_btn.set_sensitive(false);
            ui.stop_btn.set_sensitive(false);
            *ui.current_rendition.borrow_mut() = None;
            ui.clear_btn.set_sensitive(false);
            if !ui.busy.get() {
                ui.apply_btn.set_sensitive(true);
            }
        }
    }
}

fn apply_status(ui: &Rc<Ui>, st: &StatusInfo) {
    if st.active {
        let state = if st.paused { "paused" } else { "playing" };
        ui.status_label
            .set_text(&format!("Live wallpaper: {state}"));
        ui.is_paused.set(st.paused);
        ui.pause_btn.set_label(if st.paused { "Resume" } else { "Pause" });
        ui.pause_btn.set_sensitive(st.kind.as_deref() == Some("video"));
        ui.stop_btn.set_sensitive(true);

        let mut detail = String::new();
        if let Some(s) = &st.source {
            detail.push_str(&format!("Source: {s}\n"));
        }
        if st.kind.as_deref() == Some("video") {
            detail.push_str(&format!(
                "Playback: {}x{} at {:.0} fps, pre-rendered for this display\n",
                st.width, st.height, st.fps
            ));
        } else {
            detail.push_str(&format!(
                "Still image: {}x{}, pre-scaled for this display\n",
                st.width, st.height
            ));
        }
        if st.compositing {
            detail.push_str("Compositing: enabled");
        } else {
            detail.push_str("Compositing: DISABLED (enable XFWM compositor for video)");
        }
        ui.detail_label.set_text(&detail);
        *ui.current_rendition.borrow_mut() = st.rendition.clone();
        ui.clear_btn.set_sensitive(st.cache_files > 0);
    } else {
        ui.status_label.set_text("Live wallpaper: stopped");
        ui.pause_btn.set_sensitive(false);
        ui.stop_btn.set_sensitive(false);
        ui.is_paused.set(false);
        ui.pause_btn.set_label("Pause");
        let detail = match &st.last_source {
            Some(s) => format!("Last wallpaper: {s}"),
            None => "Pick a video, GIF or image and press Apply.".into(),
        };
        ui.detail_label.set_text(&detail);
        *ui.current_rendition.borrow_mut() = None;
        ui.clear_btn.set_sensitive(st.cache_files > 0);
    }
    if !ui.busy.get() {
        ui.apply_btn.set_sensitive(true);
    }
}

fn build_ui(app: &gtk::Application, preselect: Option<PathBuf>) {
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_application(Some(app));
    window.set_title("Live Wallpaper");
    window.set_default_size(640, 460);
    window.set_border_width(14);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
    window.add(&root);

    let status_frame = gtk::Frame::new(Some("Now"));
    let status_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    status_box.set_border_width(10);
    let status_label = gtk::Label::new(Some("Live wallpaper: stopped"));
    status_label.set_xalign(0.0);
    status_label.set_hexpand(true);
    status_label.set_wrap(true);
    let detail_label = gtk::Label::new(Some("Pick a video, GIF or image and press Apply."));
    detail_label.set_xalign(0.0);
    detail_label.set_hexpand(true);
    detail_label.set_wrap(true);
    detail_label.set_max_width_chars(70);
    detail_label.set_line_wrap(true);
    status_box.add(&status_label);
    status_box.add(&detail_label);
    status_frame.add(&status_box);
    root.add(&status_frame);

    let cfg = config::load_config();

    let choose_frame = gtk::Frame::new(Some("Wallpaper"));
    let grid = gtk::Grid::new();
    grid.set_border_width(10);
    grid.set_row_spacing(8);
    grid.set_column_spacing(10);

    let file_label = gtk::Label::new(Some("Video or image"));
    file_label.set_xalign(0.0);
    let chooser = gtk::FileChooserButton::new("Choose a video, GIF or image", gtk::FileChooserAction::Open);
    chooser.set_hexpand(true);
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Videos, GIFs and images"));
    for pat in ["*.mp4", "*.mkv", "*.webm", "*.mov", "*.avi", "*.m4v", "*.gif", "*.jpg", "*.jpeg", "*.png", "*.webp", "*.bmp"] {
        filter.add_pattern(pat);
    }
    chooser.add_filter(filter);
    chooser.set_local_only(true);
    grid.attach(&file_label, 0, 0, 1, 1);
    grid.attach(&chooser, 1, 0, 3, 1);

    let preset_label = gtk::Label::new(Some("Preset"));
    preset_label.set_xalign(0.0);
    let preset = gtk::ComboBoxText::new();
    preset.append(Some("eco"), "Eco - 24 fps, lighter");
    preset.append(Some("balanced"), "Balanced - 30 fps, recommended");
    preset.append(Some("smooth"), "Smooth - 60 fps, best for 60 Hz");
    let initial_profile = if cfg.profile == "eco" || cfg.profile == "smooth" {
        cfg.profile.as_str()
    } else {
        "balanced"
    };
    preset.set_active_id(Some(initial_profile));
    preset.set_hexpand(true);
    grid.attach(&preset_label, 0, 1, 1, 1);
    grid.attach(&preset, 1, 1, 3, 1);

    let fps_label = gtk::Label::new(Some("Max FPS"));
    fps_label.set_xalign(0.0);
    let fps_adj = gtk::Adjustment::new(30.0, 5.0, 120.0, 1.0, 5.0, 0.0);
    let fps = gtk::SpinButton::new(Some(&fps_adj), 1.0, 0);
    let crf_label = gtk::Label::new(Some("Quality (CRF, lower is better)"));
    crf_label.set_xalign(0.0);
    let crf_adj = gtk::Adjustment::new(23.0, 14.0, 34.0, 1.0, 2.0, 0.0);
    let crf = gtk::SpinButton::new(Some(&crf_adj), 1.0, 0);
    grid.attach(&fps_label, 0, 2, 1, 1);
    grid.attach(&fps, 1, 2, 1, 1);
    grid.attach(&crf_label, 2, 2, 1, 1);
    grid.attach(&crf, 3, 2, 1, 1);

    let fit_label = gtk::Label::new(Some("Fit"));
    fit_label.set_xalign(0.0);
    let fit = gtk::ComboBoxText::new();
    fit.append(Some("cover"), "Fill screen (crop edges)");
    fit.append(Some("contain"), "Fit whole video (black bars)");
    fit.set_active_id(Some(if cfg.fit == "contain" { "contain" } else { "cover" }));
    fit.set_hexpand(true);
    grid.attach(&fit_label, 0, 3, 1, 1);
    grid.attach(&fit, 1, 3, 3, 1);

    let dim_label = gtk::Label::new(Some("Dim"));
    dim_label.set_xalign(0.0);
    let dim = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 0.6, 0.05);
    dim.set_digits(2);
    dim.set_value(cfg.dim);
    dim.set_hexpand(true);
    grid.attach(&dim_label, 0, 4, 1, 1);
    grid.attach(&dim, 1, 4, 3, 1);

    choose_frame.add(&grid);
    root.add(&choose_frame);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let apply_btn = gtk::Button::with_label("Apply");
    apply_btn.set_hexpand(true);
    let pause_btn = gtk::Button::with_label("Pause");
    let stop_btn = gtk::Button::with_label("Stop");
    let clear_btn = gtk::Button::with_label("Clear cache");
    buttons.add(&apply_btn);
    buttons.add(&pause_btn);
    buttons.add(&stop_btn);
    buttons.add(&clear_btn);
    root.add(&buttons);

    let progress_bar = gtk::ProgressBar::new();
    progress_bar.set_show_text(false);
    progress_bar.set_hexpand(true);
    root.add(&progress_bar);
    let progress_label = gtk::Label::new(Some("Ready."));
    progress_label.set_xalign(0.0);
    progress_label.set_wrap(true);
    progress_label.set_hexpand(true);
    root.add(&progress_label);

    let (tx, rx) = glib::MainContext::channel::<Msg>(glib::Priority::default());

    let ui = Rc::new(Ui {
        window: window.clone(),
        status_label,
        detail_label,
        chooser: chooser.clone(),
        preset: preset.clone(),
        fps: fps.clone(),
        crf: crf.clone(),
        fit: fit.clone(),
        dim: dim.clone(),
        apply_btn: apply_btn.clone(),
        pause_btn: pause_btn.clone(),
        stop_btn: stop_btn.clone(),
        clear_btn: clear_btn.clone(),
        progress_bar,
        progress_label,
        is_paused: Cell::new(false),
        busy: Cell::new(false),
        current_rendition: RefCell::new(None),
        tx: tx.clone(),
    });

    {
        let fps = fps.clone();
        let crf = crf.clone();
        let preset = preset.clone();
        preset.connect_changed(move |c| {
            if let Some(id) = c.active_id() {
                let (f, q) = match id.as_str() {
                    "eco" => (24.0, 27.0),
                    "smooth" => (60.0, 22.0),
                    _ => (30.0, 23.0),
                };
                fps.set_value(f);
                crf.set_value(q);
            }
        });
        let fps_adj = fps_adj.clone();
        let crf_adj = crf_adj.clone();
        if cfg.profile == "custom" {
            fps_adj.set_value(cfg.fps_cap as f64);
            crf_adj.set_value(cfg.crf as f64);
        }
    }

    if let Some(path) = &preselect {
        if path.is_file() {
            let _ = chooser.set_filename(path);
        }
    }

    {
        let ui = ui.clone();
        apply_btn.connect_clicked(move |_| {
            if ui.busy.get() {
                return;
            }
            let Some(path) = ui.chooser.filename() else {
                ui.progress_label.set_text("Choose a video, GIF or image first.");
                return;
            };
            let Some(profile) = ui.preset.active_id() else {
                ui.progress_label.set_text("Choose a preset.");
                return;
            };
            let Some(fit_id) = ui.fit.active_id() else {
                ui.progress_label.set_text("Choose a fit mode.");
                return;
            };
            let fps = ui.fps.value_as_int().max(1) as u32;
            let crf = ui.crf.value_as_int().clamp(0, 51) as u32;
            let dim = ui.dim.value();
            let stored = config::load_config();
            let opts = match PrepareOptions::from_sources(
                Some(profile.as_str()),
                Some(fps),
                Some(crf),
                Some(fit_id.as_str()),
                Some(dim),
                &stored,
            ) {
                Ok(o) => o,
                Err(e) => {
                    ui.progress_label.set_text(&format!("Error: {e:#}"));
                    return;
                }
            };
            ui.busy.set(true);
            ui.apply_btn.set_sensitive(false);
            ui.pause_btn.set_sensitive(false);
            ui.stop_btn.set_sensitive(false);
            ui.progress_bar.set_fraction(0.0);
            ui.progress_label.set_text(&format!("Preparing {} ...", path.display()));
            let txw = ui.tx.clone();
            std::thread::spawn(move || {
                let res = prepare::prepare(&path, &opts, |p| match p {
                    Progress::Status(s) => {
                        let _ = txw.send(Msg::Status(s));
                    }
                    Progress::Percent(pct) => {
                        let _ = txw.send(Msg::Percent(pct));
                    }
                });
                match res {
                    Ok(info) => {
                        let _ = txw.send(Msg::Status("Starting playback...".into()));
                        let r = ipc::ensure_daemon()
                            .map_err(|e| format!("{e:#}"))
                            .and_then(|_| rpc(Request::Play { wallpaper: info }))
                            .map(|msg| {
                                if msg.is_empty() {
                                    "Live wallpaper is on.".to_string()
                                } else {
                                    msg
                                }
                            });
                        let _ = txw.send(Msg::Done(r));
                    }
                    Err(e) => {
                        let _ = txw.send(Msg::Done(Err(format!("{e:#}"))));
                    }
                }
            });
        });
    }

    {
        let ui = ui.clone();
        pause_btn.connect_clicked(move |_| {
            let req = if ui.is_paused.get() { Request::Resume } else { Request::Pause };
            let txw = ui.tx.clone();
            std::thread::spawn(move || {
                let r = rpc(req);
                let _ = txw.send(Msg::Action(r));
            });
        });
    }

    {
        let ui = ui.clone();
        stop_btn.connect_clicked(move |_| {
            let txw = ui.tx.clone();
            std::thread::spawn(move || {
                let r = rpc(Request::Stop);
                let _ = txw.send(Msg::Action(r));
            });
        });
    }

    {
        let ui = ui.clone();
        clear_btn.connect_clicked(move |_| {
            let keep: Option<PathBuf> = ui
                .current_rendition
                .borrow()
                .as_ref()
                .map(PathBuf::from)
                .filter(|p| p.is_file());
            let txw = ui.tx.clone();
            std::thread::spawn(move || {
                let r = cache::clean(keep.as_deref())
                    .map(|(n, freed)| {
                        format!("Removed {n} cached file(s), freed {:.1} MB.", freed as f64 / 1_048_576.0)
                    })
                    .map_err(|e| format!("{e:#}"));
                let _ = txw.send(Msg::Action(r));
            });
        });
    }

    {
        let ui = ui.clone();
        rx.attach(None, move |msg| {
            match msg {
                Msg::Status(s) => {
                    ui.progress_label.set_text(&s);
                    ui.progress_bar.set_fraction(0.0);
                }
                Msg::Percent(p) => {
                    ui.progress_bar.set_fraction((p / 100.0).clamp(0.0, 1.0));
                }
                Msg::Done(res) => {
                    ui.busy.set(false);
                    match res {
                        Ok(m) => {
                            ui.progress_bar.set_fraction(1.0);
                            ui.progress_label.set_text(&m);
                        }
                        Err(e) => {
                            ui.progress_bar.set_fraction(0.0);
                            ui.progress_label.set_text(&format!("Error: {e}"));
                        }
                    }
                    refresh(&ui);
                }
                Msg::Action(res) => {
                    match res {
                        Ok(m) => ui.progress_label.set_text(&if m.is_empty() { "Done.".into() } else { m }),
                        Err(e) => ui.progress_label.set_text(&format!("Error: {e}")),
                    }
                    refresh(&ui);
                }
            }
            glib::ControlFlow::Continue
        });
    }

    {
        let ui = ui.clone();
        glib::timeout_add_seconds_local(1, move || {
            refresh(&ui);
            glib::ControlFlow::Continue
        });
    }

    window.show_all();
    refresh(&ui);

    {
        let ui = ui.clone();
        window.connect_delete_event(move |_, _| {
            ui.window.hide();
            glib::Propagation::Stop
        });
    }
}

fn main() {
    let preselect = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    if gtk::init().is_err() {
        eprintln!("lwp-gui: cannot initialize GTK (is DISPLAY set?)");
        std::process::exit(1);
    }
    let app = gtk::Application::builder()
        .application_id("org.lwp.LiveWallpaper")
        .build();
    app.connect_activate(move |app| {
        if let Some(w) = app.active_window() {
            w.present();
            return;
        }
        build_ui(app, preselect.clone());
    });
    app.run_with_args(&["lwp-gui"]);
}
