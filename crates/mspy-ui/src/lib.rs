use gpui::{
    App, Bounds, Context, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};

struct ShellStub;

impl Render for ShellStub {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child("微软拼音词库管理器")
    }
}

pub fn run(
    _engine: mspy_core::Engine,
    _desktop: mspy_win::Desktop,
    _launch: mspy_win::Launch,
) -> mspy_core::Result<()> {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1040.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: WindowBackgroundAppearance::MicaBackdrop,
                ..Default::default()
            },
            |_, cx| cx.new(|_| ShellStub),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}
