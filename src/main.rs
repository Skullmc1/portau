#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The tray app: hotkeys, pictures of the game, the overlay and the table window.

use portau::watch::{Out, Watch};
use portau::{capture, overlay, table::Table};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon as WindowIcon, WindowBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use wry::http::{Request, Response};
use wry::{WebContext, WebViewBuilder};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const GAME: &str = "Warframe";
const OPEN: PCWSTR = w!("Local\\PortauHelperOpen");

enum Msg {
    Picture,
    Toggle,
    /// With true, the table on screen is loaded into it.
    Table(bool),
    Overlay(Out),
    Quit,
    Script(String),
    Saved(Result<PathBuf, String>),
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _mutex = CreateMutexW(None, true, w!("Local\\PortauHelper"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Starting it again asks the one that runs to open its table.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, OPEN) {
                let _ = SetEvent(e);
            }
            return;
        }
    }
    let data = Path::new(ROOT).join("data");
    let captures = Path::new(ROOT).join("captures");
    let _ = std::fs::create_dir_all(&data);
    let _ = std::fs::create_dir_all(&captures);
    // Another program to look at, for testing without the game.
    let game = std::env::args().skip_while(|a| a != "--window").nth(1).unwrap_or(GAME.into());

    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Portau table")
        .with_window_icon(WindowIcon::from_rgba(picture(), 32, 32).ok())
        .with_inner_size(LogicalSize::new(1240.0, 780.0))
        .with_min_inner_size(LogicalSize::new(800.0, 600.0))
        .build(&event_loop)
        .expect("window");

    let proxy = event_loop.create_proxy();
    let table = Table::new(move |js| {
        let _ = proxy.send_event(Msg::Script(js));
    });
    let mut context = WebContext::new(Some(data.join("webview")));
    let hands = table.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_background_color((42, 38, 96, 255))
        .with_custom_protocol("portau".into(), |_, r| serve(&r))
        .with_navigation_handler(|url| url.starts_with("http://portau.localhost/") || url.starts_with("portau://"))
        .with_ipc_handler(move |r: Request<String>| hands.handle(r.body()))
        .with_url("portau://localhost/index.html")
        .build(&window)
        .expect("page");

    let shows = CheckMenuItem::with_id("shows", "Show the overlay (Ctrl+Alt+P)", true, true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[
        &MenuItem::with_id("table", "Open the table (Ctrl+Alt+T)", true, None),
        &MenuItem::with_id("picture", "Save a picture of the game (Ctrl+Alt+S)", true, None),
        &shows,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("quit", "Quit", true, None),
    ]);
    let tray = TrayIconBuilder::new().with_tooltip("Portau helper").with_icon(Icon::from_rgba(picture(), 32, 32).unwrap()).with_menu(Box::new(menu)).build();
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        let _ = proxy.send_event(match e.id.0.as_str() {
            "table" => Msg::Table(true),
            "picture" => Msg::Picture,
            "shows" => Msg::Toggle,
            _ => Msg::Quit,
        });
    })));
    hotkeys(event_loop.create_proxy());
    let proxy = event_loop.create_proxy();
    std::thread::spawn(move || unsafe {
        let Ok(e) = CreateEventW(None, false, false, OPEN) else { return };
        while WaitForSingleObject(e, INFINITE) == WAIT_OBJECT_0 {
            let _ = proxy.send_event(Msg::Table(false));
        }
    });

    let glass = overlay::Overlay::new().ok();
    let proxy = event_loop.create_proxy();
    let watch = Watch::start(game.clone(), Path::new(ROOT), move |o| {
        let _ = proxy.send_event(Msg::Overlay(o));
    });
    let proxy = event_loop.create_proxy();
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _tray = &tray;
        match event {
            Event::UserEvent(Msg::Script(js)) => {
                let _ = webview.evaluate_script(&js);
            }
            Event::UserEvent(Msg::Table(load)) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
                table.handle(r#"{"do":"hello"}"#);
                if let Some(t) = watch.table().filter(|_| load) {
                    let _ = webview.evaluate_script(&format!("openLive({t})"));
                }
            }
            Event::UserEvent(Msg::Picture) => {
                let (proxy, folder, game) = (proxy.clone(), captures.clone(), game.clone());
                std::thread::spawn(move || {
                    let _ = proxy.send_event(Msg::Saved(save(&folder, &game)));
                });
            }
            Event::UserEvent(Msg::Saved(result)) => {
                sound(result.is_ok());
                let text = match &result {
                    Ok(f) => format!("Saved {}", f.file_name().unwrap_or_default().to_string_lossy()),
                    Err(e) => e.clone(),
                };
                if let Ok(t) = &tray {
                    let _ = t.set_tooltip(Some(format!("Portau helper: {text}")));
                }
                println!("{text}");
            }
            Event::UserEvent(Msg::Toggle) => {
                let on = !watch.on.load(Relaxed);
                watch.on.store(on, Relaxed);
                shows.set_checked(on);
                sound(on);
            }
            Event::UserEvent(Msg::Overlay(o)) => match (&glass, o) {
                // One that was on its way when the overlay was turned off stays away.
                (Some(g), Out::Show(x, y, c)) if watch.on.load(Relaxed) => {
                    let _ = g.show(x, y, &c);
                }
                (Some(g), _) => g.hide(),
                _ => {}
            },
            Event::UserEvent(Msg::Quit) => {
                *flow = ControlFlow::Exit;
            }
            // Closing the window keeps the hotkeys working; quit from the tray.
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                table.rest();
                window.set_visible(false);
            }
            _ => {}
        }
    });
}

/// Takes one picture of the game into the captures folder.
fn save(folder: &Path, game: &str) -> Result<PathBuf, String> {
    let hwnd = capture::find(game).ok_or(format!("{game} is not open, or it is minimised."))?;
    let picture = capture::Camera::new(hwnd).and_then(|c| {
        let p = c.shoot();
        capture::retire(c);
        p
    }).map_err(|e| format!("No picture: {}", e.message()))?;
    if picture.blank() {
        return Err("The picture came out empty. Set the game to borderless.".into());
    }
    let t = unsafe { GetLocalTime() };
    let file = folder.join(format!("portau-{:04}-{:02}-{:02}-{:02}{:02}{:02}-{:03}.png", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds));
    picture.save(&file).map_err(|e| format!("Could not save the picture: {e}"))?;
    Ok(file)
}

fn sound(good: bool) {
    let name: PCWSTR = if good { w!("SystemAsterisk") } else { w!("SystemHand") };
    unsafe {
        let _ = PlaySoundW(name, None, SND_ALIAS | SND_ASYNC);
    }
}

fn hotkeys(proxy: EventLoopProxy<Msg>) {
    std::thread::spawn(move || unsafe {
        for (id, key) in [(1, 'S'), (2, 'P'), (3, 'T')] {
            if RegisterHotKey(None, id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key as u32).is_err() {
                eprintln!("Ctrl+Alt+{key} is taken by another program");
                sound(false);
            }
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_HOTKEY {
                let _ = proxy.send_event(match m.wParam.0 {
                    1 => Msg::Picture,
                    2 => Msg::Toggle,
                    _ => Msg::Table(true),
                });
            }
        }
    });
}

fn serve(r: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let (kind, body): (&str, &'static [u8]) = match r.uri().path().trim_start_matches('/') {
        "table.css" => ("text/css", include_bytes!("../ui/table.css")),
        "table.js" => ("text/javascript", include_bytes!("../ui/table.js")),
        "index.html" => ("text/html", include_bytes!("../ui/index.html")),
        _ => return Response::builder().status(404).body(Cow::from(vec![])).unwrap(),
    };
    Response::builder().header("Content-Type", format!("{kind}; charset=utf-8")).header("Cache-Control", "no-store").body(Cow::from(body)).unwrap()
}

/// A pale card with a raised mark in the middle of its ruler.
fn picture() -> Vec<u8> {
    let mut px = vec![0u8; 32 * 32 * 4];
    for y in 0..32usize {
        for x in 0..32usize {
            let c: [u8; 4] = if !(5..27).contains(&x) || !(1..31).contains(&y) {
                continue;
            } else if (15..17).contains(&x) && (8..24).contains(&y) {
                [255, 183, 43, 255]
            } else if x % 4 == 0 && (17..24).contains(&y) && (8..25).contains(&x) {
                [35, 31, 86, 255]
            } else {
                [243, 242, 253, 255]
            };
            px[(y * 32 + x) * 4..][..4].copy_from_slice(&c);
        }
    }
    px
}
