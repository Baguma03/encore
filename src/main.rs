mod app;
mod art;
mod atlas;
mod config;
mod export;
mod gpu;
mod layout;
mod player;
mod ui;

use std::cell::Cell;
use std::ffi::OsStr;
use std::rc::Rc;

use log::{debug, error, info, LevelFilter};
use simple_logger::SimpleLogger;

use crate::config::Config;

/// The app icon, for desktops that do not take the window's icon from the desktop entry.
const WINDOW_ICON: &[u8] = include_bytes!("../assets/icon/hicolor/256x256/apps/encore.png");

fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(WINDOW_ICON).expect("the built-in icon is a valid PNG")
}

/// The level a value of `RUST_LOG` stands for: trace unless it names another one.
fn log_level(rust_log: &OsStr) -> LevelFilter {
    let value = rust_log.to_str().map(str::to_lowercase);
    match value.as_deref() {
        Some("debug") => LevelFilter::Debug,
        Some("info") => LevelFilter::Info,
        Some("warn") => LevelFilter::Warn,
        Some("error") => LevelFilter::Error,
        _ => LevelFilter::Trace,
    }
}

/// The level for `ureq` and `ureq_proto` when it has to differ from the one of `rust_log`. At
/// trace they write out raw requests, the headers with the access token included.
fn http_log_level(rust_log: &OsStr) -> Option<LevelFilter> {
    (log_level(rust_log) == LevelFilter::Trace).then_some(LevelFilter::Debug)
}

/// `rust_log`, the value of `RUST_LOG`, overrides the default of info for this crate and
/// warnings for dependencies.
fn logger(rust_log: Option<&OsStr>) -> SimpleLogger {
    let Some(value) = rust_log else {
        return SimpleLogger::new()
            .with_level(LevelFilter::Warn)
            .with_module_level("encore", LevelFilter::Info);
    };
    let logger = SimpleLogger::new().with_level(log_level(value));
    match http_log_level(value) {
        // The prefix covers `ureq_proto` as well.
        Some(level) => logger.with_module_level("ureq", level),
        None => logger,
    }
}

/// Shows the window until it is closed, with the first of the graphics attempts that works.
fn run_window(config: &Config) -> eframe::Result {
    let attempts = gpu::attempts();
    let mut result = Ok(());
    for (index, attempt) in attempts.iter().enumerate() {
        let window_begun = Rc::new(Cell::new(false));
        let begun = Rc::clone(&window_begun);
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Encore")
                .with_app_id("encore")
                .with_icon(window_icon())
                .with_inner_size([1280.0, 720.0])
                .with_fullscreen(true),
            wgpu_options: gpu::window_configuration(*attempt),
            window_builder: Some(Box::new(move |builder| {
                begun.set(true);
                builder
            })),
            ..Default::default()
        };
        let app_created = Cell::new(false);
        result = eframe::run_native(
            "Encore",
            options,
            Box::new(|cc| {
                app_created.set(true);
                Ok(Box::new(app::App::new(cc, config.clone())))
            }),
        );
        let failure = result.as_ref().err().map(gpu::Failure::from);
        let last = index + 1 == attempts.len();
        if !gpu::another_follows(failure, window_begun.get(), app_created.get(), last) {
            break;
        }
        if let Err(e) = &result {
            info!("trying other graphics drivers: {e}");
        }
    }
    result
}

/// Makes glibc give the memory of large blocks, such as decoded pictures, back to the system when
/// they are freed, instead of keeping it for the thread that made them. Returns whether that
/// worked; other systems need nothing.
///
/// Blocks of 4 MiB and more get a mapping of their own, unless they fit into memory that is free
/// already. Smaller ones do not: they are made and freed often while text is drawn, and fetching
/// new memory each time would slow those frames down. Fixing that size also stops glibc from
/// adjusting how much free memory it keeps at the end of a heap. Its fixed default of 128 KiB
/// would make the heap shrink and grow all the time, so that is set too.
fn give_back_large_blocks() -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const OWN_MAPPING: libc::c_int = 4 << 20;
        const KEPT_FREE: libc::c_int = 4 << 20;
        // SAFETY: `mallopt` takes two integers and changes settings of the allocator under its
        // lock. Both are valid at any time and leave existing blocks as they are.
        unsafe {
            libc::mallopt(libc::M_MMAP_THRESHOLD, OWN_MAPPING) == 1
                && libc::mallopt(libc::M_TRIM_THRESHOLD, KEPT_FREE) == 1
        }
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    true
}

fn main() {
    // Before any thread exists, and so before there is a logger.
    let gives_back = give_back_large_blocks();
    if let Err(e) = logger(std::env::var_os("RUST_LOG").as_deref()).init() {
        eprintln!("failed to initialise logger: {e}");
    }
    if !gives_back {
        debug!("the allocator keeps its own settings for large blocks");
    }

    config::write_starter_config();
    let config = Config::from_env();
    info!(
        "source {:?}, MPD at {}:{}, layout {:?}, lyrics {}",
        config.source,
        config.mpd_host,
        config.mpd_port,
        config.layout,
        if config.lyrics_enabled { "on" } else { "off" },
    );

    if let Err(e) = run_window(&config) {
        error!("failed to run window: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use log::{Level, Log, Metadata};

    use super::*;

    fn enabled(rust_log: Option<&str>, target: &str, level: Level) -> bool {
        let metadata = Metadata::builder().target(target).level(level).build();
        logger(rust_log.map(OsStr::new)).enabled(&metadata)
    }

    #[test]
    fn the_built_in_icon_is_a_square_picture() {
        let icon = window_icon();
        assert!(icon.width > 0);
        assert_eq!(icon.width, icon.height);
        assert_eq!(
            icon.rgba.len(),
            4 * icon.width as usize * icon.height as usize
        );
    }

    #[test]
    fn raw_requests_are_never_logged() {
        let values = ["trace", "TRACE", "off", "encore=debug", "ureq=trace", ""];
        for value in values {
            for target in [
                "ureq",
                "ureq::run",
                "ureq_proto::util",
                "ureq_proto::client",
            ] {
                assert!(!enabled(Some(value), target, Level::Trace), "{value:?}");
                assert!(enabled(Some(value), target, Level::Debug), "{value:?}");
            }
            assert!(
                enabled(Some(value), "encore::lyrics", Level::Trace),
                "{value:?}"
            );
        }
    }

    #[test]
    fn known_levels_apply_to_every_crate() {
        let levels = [
            ("debug", Level::Debug),
            ("Info", Level::Info),
            ("WARN", Level::Warn),
            ("error", Level::Error),
        ];
        for (value, highest) in levels {
            assert_eq!(http_log_level(OsStr::new(value)), None);
            for target in ["ureq::run", "ureq_proto::util", "encore"] {
                for level in Level::iter() {
                    assert_eq!(
                        enabled(Some(value), target, level),
                        level <= highest,
                        "{value:?}, {target}, {level}"
                    );
                }
            }
        }
        assert_eq!(
            http_log_level(OsStr::new("trace")),
            Some(LevelFilter::Debug)
        );
        assert_eq!(http_log_level(OsStr::new("off")), Some(LevelFilter::Debug));
    }

    #[test]
    fn without_rust_log_dependencies_only_warn() {
        assert!(enabled(None, "encore::genius", Level::Info));
        assert!(!enabled(None, "encore::genius", Level::Debug));
        for target in ["ureq::run", "ureq_proto::util", "wgpu_core"] {
            assert!(enabled(None, target, Level::Warn));
            assert!(!enabled(None, target, Level::Info));
        }
    }

    /// The settings are those of a whole process, so the check runs in one of its own.
    #[cfg(all(target_os = "linux", target_env = "gnu", target_pointer_width = "64"))]
    #[test]
    fn freed_large_blocks_go_back_to_the_system() {
        const NAME: &str = "tests::freed_large_blocks_go_back_to_the_system";
        const CHILD: &str = "ENCORE_TEST_LARGE_BLOCKS";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", NAME])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "{stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        assert!(give_back_large_blocks());
        let starts = std::thread::spawn(|| {
            // By default glibc maps the first block and keeps the memory of the following ones.
            [(); 4].map(|()| {
                let block = std::hint::black_box(Vec::<u8>::with_capacity(8 << 20));
                block.as_ptr() as usize
            })
        });
        // A block with a mapping of its own follows a header of 16 bytes.
        for start in &starts.join().unwrap()[1..] {
            assert_eq!(start % 4096, 16, "{start:#x}");
        }
    }
}
