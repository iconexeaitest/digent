//! Digent for Windows: the same program as the server, in its own window.
//! Closing the window stops it. A weekly run missed meanwhile starts at the next opening.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    if let Err(e) = win::run() {
        win::tell(&format!("Digent could not start.\n\n{e:#}"));
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The window is for Windows. Run `digent` and open its address in your browser.");
    std::process::exit(2);
}

#[cfg(windows)]
mod win {
    use anyhow::{Context, Result};
    use std::ffi::c_void;
    use std::os::windows::fs::OpenOptionsExt;
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows};
    use tao::window::{Icon, WindowBuilder};
    use wry::{NewWindowResponse, WebContext, WebViewBuilder};

    const TITLE: &str = "Digent";

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(class: *const u16, name: *const u16) -> *mut c_void;
        fn SetForegroundWindow(w: *mut c_void) -> i32;
        fn ShowWindow(w: *mut c_void, how: i32) -> i32;
        fn MessageBoxW(w: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub fn tell(text: &str) {
        let (text, title) = (wide(text), wide(TITLE));
        // SAFETY: both strings end in 0 and outlive the call.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x40) };
    }

    fn show_open_window() {
        let title = wide(TITLE);
        // SAFETY: the title ends in 0; a null window is not used.
        unsafe {
            let w = FindWindowW(std::ptr::null(), title.as_ptr());
            if !w.is_null() {
                ShowWindow(w, 9);
                SetForegroundWindow(w);
            }
        }
    }

    pub fn run() -> Result<()> {
        let base = std::env::var_os("DIGENT_HOME").or_else(|| {
            std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Digent").into_os_string())
        });
        let home = std::path::PathBuf::from(base.context("LOCALAPPDATA is not set")?);
        std::fs::create_dir_all(&home).with_context(|| format!("cannot make {}", home.display()))?;

        // Held while open, so that two programs never share one database.
        let Ok(_lock) = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(home.join("digent.lock")) else {
            show_open_window();
            return Ok(());
        };

        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        let url = runtime.block_on(digent::start_desktop(&home))?;

        let events = EventLoop::new();
        // The icon that build.rs puts into the program has number 1.
        let window = WindowBuilder::new()
            .with_title(TITLE)
            .with_window_icon(Icon::from_resource(1, None).ok())
            .with_taskbar_icon(Icon::from_resource(1, None).ok())
            .with_inner_size(LogicalSize::new(1360.0, 860.0))
            .with_min_inner_size(LogicalSize::new(420.0, 480.0))
            .build(&events)?;
        let mut context = WebContext::new(Some(home.join("window")));
        let own = url.trim_end_matches('/').to_string();
        let view = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(&url)
            .with_devtools(false)
            // The window shows Digent only. Official links open in the person's own browser.
            .with_navigation_handler(move |to| to == own || to.starts_with(&format!("{own}/")) || to.starts_with("blob:") || to == "about:blank")
            .with_new_window_req_handler(|to, _| {
                if to.starts_with("https://") || to.starts_with("http://") {
                    let _ = open::that_detached(to);
                }
                NewWindowResponse::Deny
            })
            .build(&window);
        let view = match view {
            Ok(v) => v,
            Err(e) => {
                let _ = open::that_detached(&url);
                tell(&format!(
                    "The window needs the Microsoft Edge WebView2 Runtime, which is missing on this PC ({e}).\n\nDigent is open in your browser instead. It stops when you close this message."
                ));
                return Ok(());
            }
        };

        events.run(move |event, _, flow| {
            let _keep = (&view, &window, &runtime, &_lock);
            *flow = ControlFlow::Wait;
            if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
                *flow = ControlFlow::Exit;
            }
        })
    }
}
