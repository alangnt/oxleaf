use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{
    App, AppContext, AssetSource, Bounds, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, QuitMode, Render, SharedString, StatefulInteractiveElement, Styled, TaskExt,
    Window, WindowBounds, WindowOptions, div, px, rgb, size, svg,
};

use std::process::Command;

const TEX_FILE: &str = "resume.tex";

struct Assets {
    base: PathBuf,
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        // Our own files (play.svg, ...) first, then the icons gpui-kit components draw.
        match fs::read(self.base.join(path)) {
            Ok(data) => Ok(Some(std::borrow::Cow::Owned(data))),
            Err(_) => gpui_kit::assets::Assets.load(path),
        }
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
    editor: Entity<EditorState>,
}

impl Counter {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let source = fs::read_to_string(TEX_FILE).unwrap_or_default();
        let editor = cx.new(|cx| EditorState::new(window, cx).default_value(source));
        Self { count: 0, editor }
    }

    fn save(&self, cx: &App) {
        let source = self.editor.read(cx).value();
        if let Err(err) = fs::write(TEX_FILE, source.as_str()) {
            eprintln!("failed to save {TEX_FILE}: {err}");
        }
    }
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
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save(cx);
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
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save(cx);
                                run_generate_pdf();
                            }))
                            .child(svg().path("play.svg").size_4().text_color(rgb(0xffffff)))
                            .child("Compile"),
                    ),
            )
            // Editor
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(Editor::new(&self.editor).size_full()),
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
    gpui_kit::application()
        .with_assets(Assets {
            base: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"),
        })
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);

            let bounds = Bounds::centered(None, size(px(1200.0), px(800.0)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Counter::new(window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
