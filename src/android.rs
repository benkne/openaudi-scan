//! Start on Android, and what the windowing library leaves out there: the
//! on-screen keyboard, the back gesture and the space taken by the system bars.
//! The other half is `MainActivity.java`.

use crate::{app::App, Options};
use eframe::egui::{self, Event, Key, Modifiers};
use jni::{
    objects::{JClass, JObject, JString, JValue},
    sys::jint,
    JNIEnv, JavaVM,
};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use winit::platform::android::{activity::AndroidApp, EventLoopBuilderExtAndroid};

/// The smallest area the pages are laid out for, in points.
const MIN_SIZE: egui::Vec2 = egui::vec2(1060.0, 640.0);

static FOLDER: OnceLock<PathBuf> = OnceLock::new();
static CONTEXT: OnceLock<egui::Context> = OnceLock::new();
/// Typed on the on-screen keyboard and not yet handed to egui.
static TYPED: Mutex<Vec<Event>> = Mutex::new(Vec::new());

/// Where reports, lists and explanations are kept.
pub fn folder() -> PathBuf {
    FOLDER.get().cloned().unwrap_or_else(|| ".".into())
}

#[no_mangle]
fn android_main(android: AndroidApp) {
    // The shared storage can be missing; the private one is always there.
    if let Some(dir) = android.external_data_path().or_else(|| android.internal_data_path()) {
        let _ = FOLDER.set(dir);
    }
    let night = android.config().ui_mode_night() != ndk::configuration::UiModeNight::No;
    let opts = Options { screenshot: None, demo: None, car: None, theme: Some(if night { "dark" } else { "light" }.into()) };
    let handle = android.clone();
    let native = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(move |b| {
            b.with_android_app(handle);
        })),
        ..Default::default()
    };
    let result = eframe::run_native(
        "OpenAudi Scan",
        native,
        Box::new(move |cc| {
            let _ = CONTEXT.set(cc.egui_ctx.clone());
            Box::new(Shell { app: App::new(cc, opts), android, keyboard: false })
        }),
    );
    if let Err(e) = result {
        eprintln!("could not start: {e}");
    }
}

/// The program's window on Android.
struct Shell {
    app: App,
    android: AndroidApp,
    keyboard: bool,
}

impl eframe::App for Shell {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        input.events.append(&mut TYPED.lock().unwrap_or_else(|e| e.into_inner()));
        // Draw only where neither the system bars nor the keyboard are.
        let r = self.android.content_rect();
        if r.right > r.left && r.bottom > r.top {
            let k = ctx.pixels_per_point();
            let free = egui::Rect::from_min_max(egui::pos2(r.left as f32, r.top as f32) / k, egui::pos2(r.right as f32, r.bottom as f32) / k);
            input.screen_rect = Some(input.screen_rect.map_or(free, |s| s.intersect(free)));
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        // Seen behind the system bars, whose symbols are white.
        [0.0, 0.0, 0.0, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // Shrink everything on screens that are too small. The window, not the free
        // area, counts: the page must not change its size when the keyboard opens.
        if let Some(w) = self.android.native_window() {
            let size = egui::vec2(w.width() as f32, w.height() as f32) / (ctx.native_pixels_per_point().unwrap_or(1.0));
            let zoom = (size.x / MIN_SIZE.x).min(size.y / MIN_SIZE.y).clamp(0.5, 1.0);
            if (zoom - ctx.zoom_factor()).abs() > 0.01 {
                ctx.set_zoom_factor(zoom);
            }
        }
        self.app.update(ctx, frame);

        // Set only while a text field is being edited; buttons can have the focus, too.
        let want = ctx.output(|o| o.ime.is_some());
        // A tap brings the keyboard back after it was put away by hand.
        let tapped = ctx.input(|i| i.pointer.any_click());
        if want != self.keyboard || want && tapped {
            self.keyboard = want;
            if let Err(e) = show_keyboard(want) {
                eprintln!("keyboard: {e}");
            }
        }
    }
}

fn show_keyboard(on: bool) -> jni::errors::Result<()> {
    let c = ndk_context::android_context();
    // SAFETY: both pointers come from the running activity and stay valid as long as the process.
    let (vm, activity) = unsafe { (JavaVM::from_raw(c.vm().cast())?, JObject::from_raw(c.context().cast())) };
    let mut env = vm.attach_current_thread()?;
    env.call_method(&activity, "showKeyboard", "(Z)V", &[JValue::from(on)])?;
    Ok(())
}

fn push(events: impl IntoIterator<Item = Event>) {
    TYPED.lock().unwrap_or_else(|e| e.into_inner()).extend(events);
    wake();
}

fn wake() {
    if let Some(c) = CONTEXT.get() {
        c.request_repaint();
    }
}

fn press(key: Key) -> [Event; 2] {
    [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE })
}

/// Text from the keyboard, after taking back `delete` characters.
#[no_mangle]
extern "system" fn Java_io_github_benkne_openaudiscan_MainActivity_typed(mut env: JNIEnv, _: JClass, delete: jint, text: JString) {
    let text: String = env.get_string(&text).map(Into::into).unwrap_or_default();
    let back = (0..delete.clamp(0, 1000)).flat_map(|_| press(Key::Backspace));
    let mut events: Vec<Event> = back.collect();
    let mut plain = String::new();
    for c in text.chars() {
        if c == '\n' {
            if !plain.is_empty() {
                events.push(Event::Text(std::mem::take(&mut plain)));
            }
            events.extend(press(Key::Enter));
        } else if !c.is_control() {
            plain.push(c);
        }
    }
    if !plain.is_empty() {
        events.push(Event::Text(plain));
    }
    push(events);
}

/// A key without a character, by its Android key code.
#[no_mangle]
extern "system" fn Java_io_github_benkne_openaudiscan_MainActivity_pressed(_: JNIEnv, _: JClass, code: jint) {
    let key = match code {
        19 => Key::ArrowUp,
        20 => Key::ArrowDown,
        21 => Key::ArrowLeft,
        22 => Key::ArrowRight,
        61 => Key::Tab,
        66 | 160 => Key::Enter,
        67 => Key::Backspace,
        111 => Key::Escape,
        112 => Key::Delete,
        _ => return,
    };
    push(press(key));
}

/// The free area changed.
#[no_mangle]
extern "system" fn Java_io_github_benkne_openaudiscan_MainActivity_changed(_: JNIEnv, _: JClass) {
    wake();
}
