mod app;
mod assets;
mod discord_rpc;
mod monitors;
mod runner;
mod sysutil;
mod text_input;
mod theme;
mod ui;

use gpui::prelude::*;
use gpui::{
    App, Bounds, QuitMode, WindowBackgroundAppearance, WindowBounds, WindowOptions, px, size,
};
use gpui_platform::application;

use crate::app::AppView;
use crate::assets::{Assets, load_icon, window_titlebar};
use crate::theme::refresh_theme;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--discord-rpc-relay") {
        if let Some(client) = args.get(pos + 1) {
            crate::discord_rpc::relay(client);
            return;
        }
    }

    application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            refresh_theme();
            text_input::init(cx);
            let bounds = Bounds::centered(None, size(px(736.0), px(736.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(736.0), px(736.0))),
                    is_resizable: false,
                    titlebar: Some(window_titlebar("Alyss Utilities")),
                    app_id: Some("alyss-utilities".into()),
                    icon: load_icon(),
                    window_background: WindowBackgroundAppearance::Blurred,
                    ..Default::default()
                },
                |_window, cx| {
                    let view = cx.new(|cx| AppView::new(cx));
                    view.update(cx, |view, cx| {
                        view.load_details(cx);
                        view.load_greeter_data(cx);
                        view.watch_theme(cx);
                    });
                    view
                },
            )
            .detach_and_log_err(cx);
        });
}
