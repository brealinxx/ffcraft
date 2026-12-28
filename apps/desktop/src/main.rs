#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use ffcraft_ui::{
    TrialWorkspace, forward_to_running_instance_if_alive, mark_desktop_instance_started,
    mark_desktop_instance_stopped,
};
use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};

fn configure_window(window: &mut gpui_kit::Window, title: &str) {
    window.set_window_title(title);
    #[cfg(windows)]
    {
        use raw_window_handle::HasWindowHandle;
        let result = HasWindowHandle::window_handle(window)
            .map_err(|err| std::io::Error::other(err.to_string()))
            .and_then(ffcraft_windows_process::set_window_icons);
        if let Err(error) = result {
            eprintln!("FFCraft window icon: {error}");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let handoff_path = args
        .windows(2)
        .find(|pair| pair[0] == "--handoff")
        .map(|pair| std::path::PathBuf::from(&pair[1]));
    if forward_to_running_instance_if_alive(handoff_path.as_deref()) {
        return;
    }
    mark_desktop_instance_started();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_app_identity("brealin.FFCraft", "FFCraft");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    mark_desktop_instance_stopped();
                    cx.quit();
                }
            })
            .detach();
            let mut options = WindowOptions {
                window_background: gpui_kit::WindowBackgroundAppearance::Opaque,
                ..TitleBar::window_options()
            };
            options.window_bounds = Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            )));
            options.window_min_size = Some(size(px(640.), px(480.)));
            let result = gpui_kit::open_window(options, cx, |window, cx| {
                configure_window(window, "FFCraft");
                cx.new(|cx| {
                    let mut workspace = TrialWorkspace::new(window, cx);
                    #[cfg(windows)]
                    if std::env::var_os("FFCRAFT_DISABLE_TRAY").is_none() {
                        use raw_window_handle::HasWindowHandle;
                        if let Ok(wh) = HasWindowHandle::window_handle(window) {
                            match ffcraft_windows_process::SystemTray::start_for_window(
                                wh,
                                workspace.is_english(),
                            ) {
                                Ok((tray, rx)) => {
                                    workspace.attach_system_tray(tray, rx, window, cx);
                                }
                                Err(error) => {
                                    eprintln!("FFCraft system tray: {error}");
                                }
                            }
                        }
                    }
                    if let Some(path) = handoff_path.as_deref() {
                        workspace.apply_handoff_path(path, window, cx);
                    }
                    workspace
                })
            })
            .map(|_| ());
            if let Err(error) = result {
                eprintln!("FFCraft: failed to open GPUI window: {error:#}");
                std::process::exit(1);
            }
            cx.activate(true);
        });
}
