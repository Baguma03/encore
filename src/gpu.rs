//! Which graphics backends are tried, in which order, and with what settings. The window and the
//! exports share these rules.

use std::sync::Arc;

use egui_wgpu::{WgpuConfiguration, WgpuSetupCreateNew};
use wgpu::{Backends, DeviceDescriptor, DeviceType, MemoryHints, PowerPreference};

/// One try at opening a graphics device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub backends: Backends,
    /// Refuses adapters for which [`is_hardware`] is false.
    pub hardware_only: bool,
}

/// The attempts to make, in order. `WGPU_BACKEND` replaces them with one that has exactly the
/// backends it names.
pub fn attempts() -> Vec<Attempt> {
    attempts_for(Backends::from_env())
}

/// Vulkan goes first and alone, because the OpenGL driver takes up memory as soon as it is
/// loaded, even when it draws nothing. It is limited to hardware: a machine with a software
/// Vulkan driver and a real OpenGL one would otherwise be drawn by the processor.
fn attempts_for(wish: Option<Backends>) -> Vec<Attempt> {
    let unrestricted = |backends| Attempt {
        backends,
        hardware_only: false,
    };
    match wish {
        Some(backends) => vec![unrestricted(backends)],
        None => vec![
            Attempt {
                backends: Backends::VULKAN,
                hardware_only: true,
            },
            unrestricted(Backends::PRIMARY | Backends::GL),
        ],
    }
}

/// Whether an adapter is a graphics card of this machine, neither the processor nor a virtual one.
pub fn is_hardware(device_type: DeviceType) -> bool {
    !matches!(device_type, DeviceType::Cpu | DeviceType::VirtualGpu)
}

/// Asks for small memory blocks: the driver holds a whole block, however little is in it.
pub fn saving_memory(descriptor: DeviceDescriptor<'_>) -> DeviceDescriptor<'_> {
    DeviceDescriptor {
        memory_hints: MemoryHints::MemoryUsage,
        ..descriptor
    }
}

/// What the window draws with in `attempt`: eframe's defaults but for the backends, the adapters
/// that are allowed and the memory blocks. eframe adds the display handle.
pub fn window_configuration(attempt: Attempt) -> WgpuConfiguration {
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = attempt.backends;
    if attempt.hardware_only {
        let preference = setup.power_preference;
        setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
            let candidates = adapters.iter().map(|adapter| {
                let can_draw = surface.is_none_or(|surface| adapter.is_surface_supported(surface));
                (adapter.get_info().device_type, can_draw)
            });
            choose(candidates, preference).map(|index| adapters[index].clone())
        }));
    }
    let describe = Arc::clone(&setup.device_descriptor);
    setup.device_descriptor = Arc::new(move |adapter| saving_memory(describe(adapter)));
    WgpuConfiguration {
        wgpu_setup: setup.into(),
        ..eframe::NativeOptions::default().wgpu_options
    }
}

/// The index of the hardware adapter to use, each given by its type and whether it can draw to
/// the surface: the first of the best rank.
fn choose(
    adapters: impl ExactSizeIterator<Item = (DeviceType, bool)>,
    preference: PowerPreference,
) -> Result<usize, String> {
    let count = adapters.len();
    adapters
        .enumerate()
        .filter(|(_, (device_type, can_draw))| *can_draw && is_hardware(*device_type))
        .min_by_key(|(_, (device_type, _))| rank(*device_type, preference))
        .map(|(index, _)| index)
        .ok_or_else(|| {
            format!("none of the {count} adapters is a graphics card that can draw to the window")
        })
}

/// The order in which wgpu itself prefers adapters, lowest first.
fn rank(device_type: DeviceType, preference: PowerPreference) -> u8 {
    let low_power = match preference {
        PowerPreference::None => return 0,
        PowerPreference::LowPower => true,
        PowerPreference::HighPerformance => false,
    };
    match device_type {
        DeviceType::DiscreteGpu if low_power => 2,
        DeviceType::IntegratedGpu if low_power => 1,
        DeviceType::DiscreteGpu => 1,
        DeviceType::IntegratedGpu => 2,
        DeviceType::Other => 3,
        DeviceType::VirtualGpu => 4,
        DeviceType::Cpu => 5,
    }
}

/// What kept the window from running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Graphics,
    WindowSystem,
    EventLoop,
    Other,
}

impl From<&eframe::Error> for Failure {
    fn from(error: &eframe::Error) -> Self {
        match error {
            eframe::Error::Wgpu(_) => Self::Graphics,
            eframe::Error::Winit(_) => Self::WindowSystem,
            eframe::Error::WinitEventLoop(_) => Self::EventLoop,
            _ => Self::Other,
        }
    }
}

/// Whether the window is tried again after an attempt that ended with `failure`, or without one.
///
/// An error of the event loop counts only when `window_begun`, that is, when eframe had an event
/// loop and began to make the window. On X11 a graphics driver that fails can leave an error on
/// the connection, which the event loop then returns in place of the graphics error. Without an
/// event loop another attempt would only hide the reason. An app that exists has started its work,
/// so nothing follows it.
pub fn another_follows(
    failure: Option<Failure>,
    window_begun: bool,
    app_created: bool,
    last: bool,
) -> bool {
    let retried = match failure {
        Some(Failure::Graphics | Failure::WindowSystem) => true,
        Some(Failure::EventLoop) => window_begun,
        Some(Failure::Other) | None => false,
    };
    retried && !app_created && !last
}

#[cfg(test)]
mod tests {
    use egui_wgpu::{WgpuError, WgpuSetup};

    use super::*;

    const HIGH: PowerPreference = PowerPreference::HighPerformance;
    const LOW: PowerPreference = PowerPreference::LowPower;
    const ANY: PowerPreference = PowerPreference::None;

    fn chosen(adapters: &[(DeviceType, bool)], preference: PowerPreference) -> Option<usize> {
        choose(adapters.iter().copied(), preference).ok()
    }

    fn setup(attempt: Attempt) -> WgpuSetupCreateNew {
        match window_configuration(attempt).wgpu_setup {
            WgpuSetup::CreateNew(setup) => setup,
            WgpuSetup::Existing(_) => panic!("the window opens its own device"),
        }
    }

    #[test]
    fn hardware_vulkan_comes_before_every_backend() {
        assert_eq!(
            attempts_for(None),
            [
                Attempt {
                    backends: Backends::VULKAN,
                    hardware_only: true,
                },
                Attempt {
                    backends: Backends::PRIMARY | Backends::GL,
                    hardware_only: false,
                },
            ]
        );
    }

    #[test]
    fn a_wish_is_the_only_attempt() {
        let wishes = ["gl", "vulkan", "vulkan,gl", "", "nonsense"];
        for wish in wishes.map(Backends::from_comma_list) {
            assert_eq!(
                attempts_for(Some(wish)),
                [Attempt {
                    backends: wish,
                    hardware_only: false,
                }]
            );
        }
        assert_eq!(Backends::from_comma_list("gl"), Backends::GL);
        assert!(Backends::from_comma_list("").is_empty());
        assert!(Backends::from_comma_list("nonsense").is_empty());
    }

    #[test]
    fn the_window_keeps_the_defaults_of_eframe() {
        for attempt in attempts_for(None) {
            let setup = setup(attempt);
            assert_eq!(setup.instance_descriptor.backends, attempt.backends);
            assert_eq!(
                setup.native_adapter_selector.is_some(),
                attempt.hardware_only
            );
            assert!(setup.display_handle.is_none());
            assert_eq!(
                window_configuration(attempt).surface,
                eframe::NativeOptions::default().wgpu_options.surface
            );
        }
    }

    #[test]
    fn the_power_preference_decides_between_cards() {
        let discrete = (DeviceType::DiscreteGpu, true);
        let integrated = (DeviceType::IntegratedGpu, true);
        let other = (DeviceType::Other, true);
        assert_eq!(chosen(&[other, integrated, discrete], HIGH), Some(2));
        assert_eq!(chosen(&[other, discrete, integrated], LOW), Some(2));
        assert_eq!(chosen(&[other, integrated], HIGH), Some(1));
        assert_eq!(chosen(&[other, discrete], LOW), Some(1));
        assert_eq!(chosen(&[other], HIGH), Some(0));
    }

    #[test]
    fn the_given_order_decides_without_a_preference_and_among_equals() {
        let discrete = (DeviceType::DiscreteGpu, true);
        let integrated = (DeviceType::IntegratedGpu, true);
        assert_eq!(chosen(&[integrated, discrete], ANY), Some(0));
        assert_eq!(chosen(&[discrete, integrated], ANY), Some(0));
        for preference in [HIGH, LOW, ANY] {
            assert_eq!(chosen(&[discrete, discrete], preference), Some(0));
        }
    }

    #[test]
    fn unsuitable_adapters_are_never_chosen() {
        let unsuitable = [
            (DeviceType::Cpu, true),
            (DeviceType::VirtualGpu, true),
            (DeviceType::DiscreteGpu, false),
            (DeviceType::IntegratedGpu, false),
        ];
        for preference in [HIGH, LOW, ANY] {
            assert_eq!(chosen(&unsuitable, preference), None);
            assert_eq!(chosen(&[], preference), None);
            let mut adapters = unsuitable.to_vec();
            adapters.push((DeviceType::Other, true));
            assert_eq!(chosen(&adapters, preference), Some(4));
        }
        let error = choose(unsuitable.into_iter(), HIGH).unwrap_err();
        assert!(error.contains("none of the 4 adapters"), "{error}");
    }

    #[test]
    fn another_attempt_needs_a_failure_before_the_app() {
        for failure in [Failure::Graphics, Failure::WindowSystem] {
            assert!(another_follows(Some(failure), true, false, false));
            assert!(!another_follows(Some(failure), true, true, false));
            assert!(!another_follows(Some(failure), true, false, true));
        }
        for failure in [None, Some(Failure::Other)] {
            for app_created in [false, true] {
                let follows = another_follows(failure, true, app_created, false);
                assert!(!follows, "{failure:?}");
            }
        }
    }

    #[test]
    fn an_event_loop_error_is_retried_once_the_window_was_begun() {
        let follows = |window_begun, app_created, last| {
            another_follows(Some(Failure::EventLoop), window_begun, app_created, last)
        };
        assert!(follows(true, false, false));
        assert!(!follows(true, true, false));
        assert!(!follows(true, false, true));
        assert!(!follows(false, false, false));
        assert!(!follows(false, true, false));
        assert!(!follows(false, false, true));
    }

    #[test]
    fn errors_of_eframe_are_told_apart() {
        let graphics = eframe::Error::Wgpu(WgpuError::NoSurfaceFormatsAvailable);
        assert_eq!(Failure::from(&graphics), Failure::Graphics);
        let app = eframe::Error::AppCreation("broken".into());
        assert_eq!(Failure::from(&app), Failure::Other);
    }

    #[test]
    fn only_the_memory_hints_of_a_device_change() {
        let given = DeviceDescriptor {
            label: Some("device"),
            required_features: wgpu::Features::TIMESTAMP_QUERY,
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: 1234,
                ..wgpu::Limits::downlevel_defaults()
            },
            ..Default::default()
        };
        assert!(!matches!(given.memory_hints, MemoryHints::MemoryUsage));
        let changed = saving_memory(given.clone());
        assert!(matches!(changed.memory_hints, MemoryHints::MemoryUsage));
        assert_eq!(changed.label, given.label);
        assert_eq!(changed.required_features, given.required_features);
        assert_eq!(changed.required_limits, given.required_limits);
    }
}
