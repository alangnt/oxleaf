use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use gpui_kit::component::input::{Editor, EditorState, InputEvent};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{
    App, AppContext, AssetSource, Bounds, Context, Entity, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, PathPromptOptions, PromptLevel, QuitMode, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TaskExt, Window, WindowBounds,
    WindowOptions, div, px, rgb, size, svg,
};

use std::process::Command;

const DEFAULT_TEX_FILE: &str = "resume.tex";

/// Key context of the main view; its shortcuts only apply inside it.
const KEY_CONTEXT: &str = "LatexBuilder";

gpui_kit::actions!(latex_builder, [Save]);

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
    /// The .tex file shown in the editor; Save and Compile act on it.
    path: PathBuf,
    /// True when the editor has edits that aren't saved to `path` yet.
    dirty: bool,
    _editor_changes: Subscription,
}

impl Counter {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let path = PathBuf::from(DEFAULT_TEX_FILE);
        let source = fs::read_to_string(&path).unwrap_or_default();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("latex")
                .default_value(source)
        });
        // Typing emits `Change`; loading text with `set_value` doesn't.
        let _editor_changes = cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && !this.dirty {
                this.dirty = true;
                // Redraw so the file label shows the unsaved marker.
                cx.notify();
            }
        });
        Self {
            count: 0,
            editor,
            path,
            dirty: false,
            _editor_changes,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let source = self.editor.read(cx).value();
        fs::write(&self.path, source.as_str())
            .map_err(|err| anyhow::anyhow!("failed to save {}: {err}", self.path.display()))?;
        self.dirty = false;
        cx.notify();
        Ok(())
    }

    /// The open file's name, with a dot when there are unsaved edits.
    fn file_label(&self) -> String {
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string());
        if self.dirty {
            format!("{name} •")
        } else {
            name
        }
    }

    /// Shows the system file picker and loads the chosen file into the editor.
    /// If there are unsaved edits, asks to save them first.
    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dirty = self.dirty;
        let name = self.path.display().to_string();

        cx.spawn_in(window, async move |this, cx| {
            if dirty {
                let answer = cx
                    .update(|window, cx| {
                        window.prompt(
                            PromptLevel::Warning,
                            &format!("Save changes to {name}?"),
                            Some("Your changes will be lost if you don't save them."),
                            &["Save", "Don't Save", "Cancel"],
                            cx,
                        )
                    })?
                    .await?;
                match answer {
                    0 => this.update(cx, |this, cx| this.save(cx))??,
                    1 => {}
                    _ => return anyhow::Ok(()),
                }
            }

            let paths = cx.update(|_, cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Open".into()),
                })
            })?;
            // `None` means the picker was cancelled.
            let Some(path) = paths.await??.and_then(|paths| paths.into_iter().next()) else {
                return anyhow::Ok(());
            };
            // The picker can't filter by type, so turn away anything that isn't .tex here.
            if !is_tex_file(&path) {
                let name = path.display().to_string();
                cx.update(|window, cx| {
                    window.prompt(
                        PromptLevel::Warning,
                        "Not a LaTeX file",
                        Some(&format!(
                            "{name} isn't a .tex file, so it can't be compiled."
                        )),
                        &["OK"],
                        cx,
                    )
                })?
                .await?;
                return Ok(());
            }
            let source = fs::read_to_string(&path)?;
            this.update_in(cx, |this, window, cx| {
                this.editor.update(cx, |editor, cx| editor.set_value(source, window, cx));
                this.path = path;
                this.dirty = false;
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }
}

impl Render for Counter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Box
        div()
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &Save, _, cx| {
                if let Err(err) = this.save(cx) {
                    eprintln!("{err}");
                }
            }))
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
                                    .id("open-file")
                                    .px_4()
                                    .py_2()
                                    .bg(rgb(0x313244))
                                    .hover(|style| style.bg(rgb(0x45475a)))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_color(rgb(0xcdd6f4))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_file(window, cx);
                                    }))
                                    .child("Open file"),
                            )
                            .child(
                                div()
                                    .id("save")
                                    .px_4()
                                    .py_2()
                                    .bg(rgb(0x313244))
                                    .hover(|style| style.bg(rgb(0x45475a)))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_color(rgb(0xcdd6f4))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Err(err) = this.save(cx) {
                                            eprintln!("{err}");
                                        }
                                    }))
                                    .child("Save"),
                            ),
                    )
                    // Open file name
                    .child(div().text_color(rgb(0xa6adc8)).child(self.file_label()))
                    // Right tab
                    .child(
                        div()
                            .id("compile")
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
                                match this.save(cx) {
                                    Ok(()) => run_generate_pdf(&this.path),
                                    Err(err) => eprintln!("{err}"),
                                }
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

fn is_tex_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tex"))
}

/// Runs generate_pdf.sh on `tex_file`, from the file's own folder so the PDF lands next to it.
fn run_generate_pdf(tex_file: &Path) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("generate_pdf.sh");
    let dir = tex_file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let Some(name) = tex_file.file_stem() else {
        eprintln!("not a file: {}", tex_file.display());
        return;
    };

    let status = Command::new("bash")
        .arg(script)
        .arg(name)
        .current_dir(dir)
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
            let save_key = if cfg!(target_os = "macos") {
                "cmd-s"
            } else {
                "ctrl-s"
            };
            cx.bind_keys([KeyBinding::new(save_key, Save, Some(KEY_CONTEXT))]);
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
