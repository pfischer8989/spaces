//! Spaces editor — the stompbox faceplate (`ui/main.slint`) over the `@aura`
//! design system.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use aura::prelude::*;
use aura_editor::AuraSlintEditor;

use crate::{SpacesParams as Params, SpacesParamsParamId as P};

slint::include_modules!();

/// The faceplate's design size in logical pixels, and the editor's size when
/// a new instance opens.
const DESIGN_SIZE: (u32, u32) = (600, 800);
/// The smallest and largest editor sizes a host may set: half and double the
/// design size. `ui/main.slint` clamps its faceplate scale to the same range.
const MIN_SIZE: (u32, u32) = (DESIGN_SIZE.0 / 2, DESIGN_SIZE.1 / 2);
const MAX_SIZE: (u32, u32) = (DESIGN_SIZE.0 * 2, DESIGN_SIZE.1 * 2);

pub fn create_editor(_params: Arc<Params>) -> Option<Box<dyn Editor>> {
    // Counts drawn frames for the Linux first-frame guard (`first_frame.rs`).
    let frames = Arc::new(AtomicU64::new(0));
    let frame_counter = Arc::clone(&frames);

    // Resizable: the host may set any size from MIN_SIZE to MAX_SIZE. AURA
    // gives the Slint window that size, and the faceplate (ui/main.slint)
    // scales itself to fit it.
    Some(crate::first_frame::guard(
        AuraSlintEditor::new(
            DESIGN_SIZE,
            |ctx| {
                let ui = AppWindow::new().expect("slint component");

                // Each control sends its plain value to the host.
                let send = |id: P| {
                    let p = ctx.params.clone();
                    move |v: f32| p.set_plain(id.id(), f64::from(v))
                };
                ui.on_mix_changed(send(P::Mix));
                ui.on_machine_changed(send(P::Machine));
                ui.on_decay_changed(send(P::Decay));
                ui.on_pre_delay_changed(send(P::PreDelay));
                ui.on_tone_changed(send(P::Tone));
                ui.on_modulation_changed(send(P::Modulation));

                ui
            },
            move |ui, ctx| {
                frame_counter.fetch_add(1, Ordering::Relaxed);

                sync_float(ctx, P::Mix.id(), 0.5, ui.get_mix(), |v| ui.set_mix(v));
                sync_float(ctx, P::Machine.id(), 0.0, ui.get_machine(), |v| ui.set_machine(v));
                sync_float(ctx, P::Decay.id(), 0.5, ui.get_decay(), |v| ui.set_decay(v));
                sync_float(ctx, P::PreDelay.id(), 20.0, ui.get_pre_delay(), |v| ui.set_pre_delay(v));
                sync_float(ctx, P::Tone.id(), 0.0, ui.get_tone(), |v| ui.set_tone(v));
                sync_float(ctx, P::Modulation.id(), 0.25, ui.get_modulation(), |v| ui.set_modulation(v));
            },
        )
        .resizable(true)
        .with_min_size(MIN_SIZE)
        .with_max_size(MAX_SIZE)
        .into_editor(),
        frames,
    ))
}

/// Copy a float param from host → UI, guarding against fighting an active drag.
fn sync_float(
    ctx: &PluginContext,
    id: u32,
    fallback: f32,
    current: f32,
    set: impl FnOnce(f32),
) {
    #[allow(clippy::cast_possible_truncation)]
    let v = ctx.params.get_plain(id).unwrap_or(f64::from(fallback)) as f32;
    if (v - current).abs() > 1.0e-4 {
        set(v);
    }
}

/// The editor's size contract as a CLAP host sees it. These tests drive the
/// plugin's real `clap.gui` extension through its `clap_entry`, the way a DAW
/// does, but never give the editor a parent window, so they need no display.
#[cfg(all(test, feature = "clap"))]
mod tests {
    use std::ffi::{c_char, c_void, CStr};
    use std::ptr;
    use std::sync::Once;

    // AURA re-exports clap-sys for its `export!` macro. The tests use the same
    // types instead of a clap-sys dependency of their own.
    use aura::clap::__clap_sys as clap_sys;
    use clap_sys::entry::clap_plugin_entry;
    use clap_sys::ext::gui::{clap_gui_resize_hints, clap_plugin_gui, CLAP_EXT_GUI};
    use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
    use clap_sys::host::clap_host;
    use clap_sys::plugin::clap_plugin;
    use clap_sys::version::CLAP_VERSION;

    use super::{DESIGN_SIZE, MAX_SIZE, MIN_SIZE};

    /// The window API AURA embeds the editor with on this platform.
    #[cfg(target_os = "macos")]
    const API: &CStr = clap_sys::ext::gui::CLAP_WINDOW_API_COCOA;
    #[cfg(target_os = "windows")]
    const API: &CStr = clap_sys::ext::gui::CLAP_WINDOW_API_WIN32;
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    const API: &CStr = clap_sys::ext::gui::CLAP_WINDOW_API_X11;

    unsafe extern "C" fn no_extension(_host: *const clap_host, _id: *const c_char) -> *const c_void {
        ptr::null()
    }

    unsafe extern "C" fn no_request(_host: *const clap_host) {}

    /// The plugin's CLAP entry, initialised once for the test process.
    fn entry() -> &'static clap_plugin_entry {
        static INIT: Once = Once::new();
        let entry = &crate::clap_entry;
        INIT.call_once(|| {
            // SAFETY: `init` is AURA's entry_init, which ignores the path.
            assert!(unsafe { (entry.init.expect("entry init"))(c"".as_ptr()) });
        });
        entry
    }

    /// One plugin instance with its editor created, as a host holds it
    /// before it gives the editor a parent window.
    struct HostedEditor {
        // The plugin keeps this pointer, so the host lives as long as it.
        _host: Box<clap_host>,
        plugin: *const clap_plugin,
        gui: *const clap_plugin_gui,
    }

    impl HostedEditor {
        fn new() -> Self {
            let host = Box::new(clap_host {
                clap_version: CLAP_VERSION,
                host_data: ptr::null_mut(),
                name: c"spaces editor test".as_ptr(),
                vendor: c"".as_ptr(),
                url: c"".as_ptr(),
                version: c"0".as_ptr(),
                get_extension: Some(no_extension),
                request_restart: Some(no_request),
                request_process: Some(no_request),
                request_callback: Some(no_request),
            });
            // SAFETY: CLAP calls in host order: factory, create, init, gui
            // extension, gui create. Every pointer is checked before use.
            unsafe {
                let factory = (entry().get_factory.expect("get_factory"))(CLAP_PLUGIN_FACTORY_ID.as_ptr())
                    .cast::<clap_plugin_factory>();
                assert!(!factory.is_null(), "no plugin factory");
                let desc = ((*factory).get_plugin_descriptor.expect("get_plugin_descriptor"))(factory, 0);
                assert!(!desc.is_null(), "no plugin descriptor");
                let plugin = ((*factory).create_plugin.expect("create_plugin"))(factory, &*host, (*desc).id);
                assert!(!plugin.is_null(), "create_plugin failed");
                assert!(((*plugin).init.expect("init"))(plugin), "plugin init failed");
                let gui = ((*plugin).get_extension.expect("get_extension"))(plugin, CLAP_EXT_GUI.as_ptr())
                    .cast::<clap_plugin_gui>();
                assert!(!gui.is_null(), "no clap.gui extension");
                assert!(((*gui).is_api_supported.expect("is_api_supported"))(plugin, API.as_ptr(), false));
                assert!(((*gui).create.expect("create"))(plugin, API.as_ptr(), false));
                Self { _host: host, plugin, gui }
            }
        }

        fn gui(&self) -> &clap_plugin_gui {
            // SAFETY: the extension is a static table inside the plugin.
            unsafe { &*self.gui }
        }

        fn can_resize(&self) -> bool {
            // SAFETY: a live plugin with its gui created.
            unsafe { (self.gui().can_resize.expect("can_resize"))(self.plugin) }
        }

        fn size(&self) -> (u32, u32) {
            let (mut w, mut h) = (0, 0);
            // SAFETY: a live plugin with its gui created; valid out pointers.
            assert!(unsafe { (self.gui().get_size.expect("get_size"))(self.plugin, &mut w, &mut h) });
            (w, h)
        }

        fn adjust_size(&self, (mut w, mut h): (u32, u32)) -> (u32, u32) {
            // SAFETY: as in `size`.
            assert!(unsafe { (self.gui().adjust_size.expect("adjust_size"))(self.plugin, &mut w, &mut h) });
            (w, h)
        }

        fn set_size(&self, (w, h): (u32, u32)) -> bool {
            // SAFETY: a live plugin with its gui created.
            unsafe { (self.gui().set_size.expect("set_size"))(self.plugin, w, h) }
        }

        fn resize_hints(&self) -> Option<clap_gui_resize_hints> {
            let mut hints = clap_gui_resize_hints {
                can_resize_horizontally: false,
                can_resize_vertically: false,
                preserve_aspect_ratio: false,
                aspect_ratio_width: 0,
                aspect_ratio_height: 0,
            };
            // SAFETY: as in `size`.
            let given =
                unsafe { (self.gui().get_resize_hints.expect("get_resize_hints"))(self.plugin, &mut hints) };
            given.then_some(hints)
        }

        /// Destroy and create the editor again, as a host does when the
        /// plugin window is closed and opened again.
        fn reopen(&self) {
            // SAFETY: a live plugin; destroy then create is the CLAP order.
            unsafe {
                (self.gui().destroy.expect("destroy"))(self.plugin);
                assert!((self.gui().create.expect("create"))(self.plugin, API.as_ptr(), false));
            }
        }
    }

    impl Drop for HostedEditor {
        fn drop(&mut self) {
            // SAFETY: a live plugin with its gui created; nothing uses it after.
            unsafe {
                (self.gui().destroy.expect("destroy"))(self.plugin);
                ((*self.plugin).destroy.expect("destroy"))(self.plugin);
            }
        }
    }

    #[test]
    fn the_editor_opens_at_the_design_size_and_can_be_resized() {
        let editor = HostedEditor::new();
        assert_eq!(editor.size(), (600, 800));
        assert!(editor.can_resize(), "the host must be told the editor can be resized");
    }

    #[test]
    fn the_host_may_size_the_editor_from_half_to_double() {
        assert_eq!((MIN_SIZE, MAX_SIZE), ((300, 400), (1200, 1600)));
        let editor = HostedEditor::new();
        // Inside the range any size stands, in any shape: the faceplate
        // keeps its own shape inside whatever shape the host picks.
        for size in [DESIGN_SIZE, MIN_SIZE, MAX_SIZE, (900, 1200), (1000, 800), (400, 1600)] {
            assert_eq!(editor.adjust_size(size), size, "{size:?}");
        }
        assert_eq!(editor.adjust_size((100, 100)), MIN_SIZE);
        assert_eq!(editor.adjust_size((5000, 5000)), MAX_SIZE);
        assert_eq!(editor.adjust_size((5000, 100)), (MAX_SIZE.0, MIN_SIZE.1));
    }

    #[test]
    fn set_size_resizes_the_editor_within_its_range() {
        let editor = HostedEditor::new();
        for size in [(900, 1200), MIN_SIZE, MAX_SIZE, (1000, 800), DESIGN_SIZE] {
            assert!(editor.set_size(size), "{size:?} should be accepted");
            assert_eq!(editor.size(), size, "{size:?}");
        }
        // A size outside the range is clamped into it.
        editor.set_size((5000, 100));
        assert_eq!(editor.size(), (MAX_SIZE.0, MIN_SIZE.1));
    }

    #[test]
    fn a_reopened_editor_keeps_its_size_but_a_new_instance_starts_at_the_design_size() {
        let editor = HostedEditor::new();
        assert!(editor.set_size((450, 600)));
        editor.reopen();
        assert_eq!(editor.size(), (450, 600));
        // The size is not saved with the plugin's state.
        assert_eq!(HostedEditor::new().size(), DESIGN_SIZE);
    }

    #[test]
    fn the_pinned_aura_gives_the_host_no_resize_hints() {
        // AURA answers `get_resize_hints` with false and clamps width and
        // height separately in `adjust_size`, so the host is not asked to keep
        // the faceplate's 3:4 shape; ui/main.slint keeps it inside any window
        // shape instead. If this fails, AURA now sends hints: check they keep
        // 3:4, then update this test and the README.
        assert!(HostedEditor::new().resize_hints().is_none());
    }
}
