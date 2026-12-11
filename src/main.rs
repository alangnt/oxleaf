use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use gpui::{
    App, AppContext, AssetSource, Bounds, Context, InteractiveElement, IntoElement, ParentElement,
    QuitMode, Render, SharedString, StatefulInteractiveElement, Styled, TaskExt, Window,
    WindowBounds, WindowOptions, div, px, rgb, size, svg,
};
use gpui_platform::application;

use std::process::Command;

struct Assets {
    base: PathBuf,
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        fs::read(self.base.join(path))
            .map(|data| Some(std::borrow::Cow::Owned(data)))
            .map_err(|err| err.into())
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        fs::read_dir(self.base.join(path))
            .map(|entries| {
                entries
                    .filter_map(|entry| {
                        entry
                            .ok()
                            .and_then(|entry| entry.file_name().into_string().ok())
                            .map(SharedString::from)
                    })
                    .collect()
            })
            .map_err(|err| err.into())
    }
}

struct Counter {
    count: i32,
}

impl Render for Counter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Box
        div()
            .flex()
            .flex_col()
            .gap_4()
            .bg(rgb(0x1e1e2e))
            .size_full()
            .p_5()
            // Tabs
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    // Left tabs
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("increment")
                                    .px_4()
                                    .py_2()
                                    .bg(rgb(0x313244))
                                    .hover(|style| style.bg(rgb(0x45475a)))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_color(rgb(0xcdd6f4))
                                    .on_click(cx.listener(|_, _, _, _| {
                                        run_generate_pdf();
                                    }))
                                    .child("Open file"),
                            )
                            .child(
                                div()
                                    .id("increment")
                                    .px_4()
                                    .py_2()
                                    .bg(rgb(0x313244))
                                    .hover(|style| style.bg(rgb(0x45475a)))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_color(rgb(0xcdd6f4))
                                    .on_click(cx.listener(|_, _, _, _| {
                                        run_generate_pdf();
                                    }))
                                    .child("Save"),
                            ),
                    )
                    // Right tab
                    .child(
                        div()
                            .id("increment")
                            .flex()
                            .items_center()
                            .gap_8()
                            .px_4()
                            .py_2()
                            .bg(rgb(0x313244))
                            .hover(|style| style.bg(rgb(0x45475a)))
                            .rounded_md()
                            .cursor_pointer()
                            .text_color(rgb(0xcdd6f4))
                            .on_click(cx.listener(|_, _, _, _| {
                                run_generate_pdf();
                            }))
                            .child(svg().path("play.svg").size_4().text_color(rgb(0xffffff)))
                            .child("Compile"),
                    ),
            )
    }
}

fn run_generate_pdf() {
    let status = Command::new("bash")
        .arg("generate_pdf.sh")
        .arg("resume")
        .status()
        .expect("failed to run");

    println!("exited with: {status}");
}

fn main() {
    application()
        .with_assets(Assets {
            base: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"),
        })
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1200.0), px(800.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| Counter { count: 0 }),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
