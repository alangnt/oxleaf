mod compile;
#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use compile::CompileError;
use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::input::{Editor, EditorState, InputEvent, Position};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{
    App, AppContext, AssetSource, AsyncWindowContext, Bounds, Context, Entity, Image, ImageFormat,
    InteractiveElement, IntoElement, KeyBinding, Menu, MenuItem, ParentElement, PathPromptOptions,
    PromptLevel, QuitMode, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Task, TaskExt, WeakEntity, Window, WindowBounds, WindowOptions, div, img,
    prelude::FluentBuilder as _, px, rgb, size, svg,
};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

const DEFAULT_TEX_FILE: &str = "resume.tex";

/// Key context of the main view; its shortcuts only apply inside it.
const KEY_CONTEXT: &str = "Oxleaf";

/// Pixels per PDF point when rendering the preview. 2 keeps text sharp on Retina screens.
const PREVIEW_SCALE: f32 = 2.0;

const SAVE_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-s"
} else {
    "ctrl-s"
};
const QUIT_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-q"
} else {
    "ctrl-q"
};

gpui_kit::actions!(oxleaf, [Save, Quit]);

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

/// One rendered page of the PDF preview.
struct PreviewPage {
    image: Arc<Image>,
    /// Width divided by height, to size the page box from the panel width.
    aspect_ratio: f32,
}

struct Oxleaf {
    editor: Entity<EditorState>,
    /// The .tex file shown in the editor; Save and Compile act on it.
    path: PathBuf,
    /// True when the editor has edits that aren't saved to `path` yet.
    dirty: bool,
    /// The compiled PDF's pages, rendered as PNG images.
    preview: Vec<PreviewPage>,
    /// True while the preview is being rendered.
    preview_loading: bool,
    /// The render in progress; replacing it cancels the previous one.
    _preview_task: Option<Task<()>>,
    /// What went wrong in the last compile; empty if it worked.
    compile_errors: Vec<CompileError>,
    /// Why `path` couldn't be read. While set, saving is blocked, so the file isn't overwritten.
    load_error: Option<String>,
    /// True while the "Save changes?" prompt is open, so it isn't shown twice.
    asking_to_save: bool,
    _editor_changes: Subscription,
}

impl Oxleaf {
    /// Opens `path`; if there's no such file, the editor starts empty and Save creates it.
    fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (source, load_error) = match fs::read_to_string(&path) {
            Ok(source) => (source, None),
            // No file yet: start empty, and Save creates it.
            Err(err) if err.kind() == io::ErrorKind::NotFound => (String::new(), None),
            Err(err) => (
                String::new(),
                Some(format!("can't read {}: {err}", path.display())),
            ),
        };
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
        let mut this = Self {
            editor,
            path,
            dirty: false,
            preview: Vec::new(),
            preview_loading: false,
            _preview_task: None,
            compile_errors: load_error.iter().map(CompileError::general).collect(),
            load_error,
            asking_to_save: false,
            _editor_changes,
        };
        // Quitting from the Dock or shutting down doesn't close the window first, so there's no
        // chance to ask. Keep the unsaved edits for the next start instead.
        cx.on_app_quit(|this, cx| {
            if this.dirty {
                let rescue = rescue_path(&this.path);
                let source = this.editor.read(cx).value();
                if let Err(err) = fs::write(&rescue, source.as_str()) {
                    eprintln!(
                        "can't keep the unsaved edits in {}: {err}",
                        rescue.display()
                    );
                }
            }
            async {}
        })
        .detach();
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
        // Quit closes the window, which asks about unsaved edits; the app ends with its last window.
        let view = cx.weak_entity();
        let handle = window.window_handle();
        App::on_action(cx, move |_: &Quit, cx| {
            let view = view.clone();
            // The window can't be updated while it's still handling the shortcut.
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        let close = view.update(cx, |this, cx| this.should_close(window, cx));
                        if close.unwrap_or(true) {
                            window.remove_window();
                        }
                    })
                    .ok();
            });
        });
        this.refresh_preview(cx);
        this.offer_rescued_edits(window, cx);
        this
    }

    /// If the app quit with unsaved edits to the open file, asks whether to restore them.
    fn offer_rescued_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let rescue = rescue_path(&path);
        let Ok(source) = fs::read_to_string(&rescue) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .update(|window, cx| {
                    window.prompt(
                        PromptLevel::Info,
                        &format!("Restore unsaved changes to {}?", path.display()),
                        Some(
                            "Oxleaf quit before they were saved. \
                             Restoring them doesn't change the file until you save.",
                        ),
                        &["Restore", "Discard"],
                        cx,
                    )
                })?
                .await?;
            if answer != 0 {
                fs::remove_file(&rescue)?;
                return anyhow::Ok(());
            }
            this.update_in(cx, |this, window, cx| {
                if this.path == path {
                    this.editor
                        .update(cx, |editor, cx| editor.set_value(source, window, cx));
                    // The rescue file stays until these edits are saved or dropped.
                    this.dirty = true;
                    cx.notify();
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Re-renders the PDF next to the open .tex file, off the UI thread.
    fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        let pdf_path = self.path.with_extension("pdf");
        let pages = cx
            .background_executor()
            .spawn(async move { render_pdf_pages(&pdf_path) });

        self.preview_loading = true;
        self._preview_task = Some(cx.spawn(async move |this, cx| {
            let pages = pages.await;
            this.update(cx, |this, cx| {
                this.preview = match pages {
                    Ok(pages) => pages
                        .into_iter()
                        .map(|(png, aspect_ratio)| PreviewPage {
                            image: Arc::new(Image::from_bytes(ImageFormat::Png, png)),
                            aspect_ratio,
                        })
                        .collect(),
                    Err(err) => {
                        eprintln!("{err:#}");
                        Vec::new()
                    }
                };
                this.preview_loading = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn render_preview(&self) -> impl IntoElement {
        let placeholder = if self.preview_loading {
            "Rendering PDF…"
        } else {
            "No PDF yet. Click Compile to build it."
        };
        div()
            .id("preview")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .rounded_md()
            .bg(rgb(0x313244))
            .when(self.preview.is_empty(), |preview| {
                preview
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xa6adc8))
                    .child(placeholder)
            })
            // `img` only derives its height from a width in pixels; with a relative width it
            // takes the image's full pixel height. So size each page with a box that has the
            // page's aspect ratio, and let the image fill it.
            .children(self.preview.iter().map(|page| {
                div()
                    .w_full()
                    .flex_shrink_0()
                    .aspect_ratio(page.aspect_ratio)
                    .child(img(page.image.clone()).size_full())
            }))
    }

    fn save(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if let Some(err) = &self.load_error {
            anyhow::bail!("not saved, to protect the file on disk: {err}");
        }
        let source = self.editor.read(cx).value();
        fs::write(&self.path, source.as_str())
            .map_err(|err| anyhow::anyhow!("failed to save {}: {err}", self.path.display()))?;
        self.dirty = false;
        fs::remove_file(rescue_path(&self.path)).ok();
        cx.notify();
        Ok(())
    }

    /// Saves the file, or shows why it can't. Returns whether it was saved.
    fn save_or_show_error(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Err(err) = self.save(cx) else {
            return true;
        };
        let title = format!("Can't save {}", self.path.display());
        show_error(&title, &err, window, cx);
        false
    }

    /// Saves the file and builds its PDF. On failure, marks the errors in the editor; the PDF
    /// stays as it was before.
    fn compile(&mut self, cx: &mut Context<Self>) {
        let result = match self.save(cx) {
            Ok(()) => {
                let source = self.editor.read(cx).value();
                compile::compile(&self.path, source.as_str())
            }
            Err(err) => Err(vec![CompileError::general(err.to_string())]),
        };
        self.compile_errors = result.err().unwrap_or_default();
        self.mark_errors(cx);
        self.refresh_preview(cx);
    }

    /// Underlines the lines of `compile_errors` in the editor, replacing earlier marks.
    /// The editor removes the marks by itself when the text changes.
    fn mark_errors(&mut self, cx: &mut Context<Self>) {
        let source = self.editor.read(cx).value();
        let mut marks: Vec<Diagnostic> = self
            .compile_errors
            .iter()
            .filter_map(|error| {
                let range = error_range(source.as_str(), error)?;
                Some(
                    Diagnostic::new(range, error.message.clone())
                        .with_severity(DiagnosticSeverity::Error),
                )
            })
            .collect();
        // The editor looks marks up by position, so they have to be in order.
        marks.sort_by_key(|mark| mark.range.start);

        self.editor.update(cx, |editor, cx| {
            let text = editor.text().clone();
            if let Some(diagnostics) = editor.diagnostics_mut() {
                diagnostics.reset(&text);
                diagnostics.extend(marks);
            }
            cx.notify();
        });
    }

    /// The errors of the last compile. Clicking one moves the cursor to its line.
    fn render_errors(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match self.compile_errors.len() {
            _ if self.load_error.is_some() => "Can't open the file".to_string(),
            1 => "Compile failed: 1 error".to_string(),
            count => format!("Compile failed: {count} errors"),
        };
        div()
            .id("errors")
            .flex_shrink_0()
            .max_h(px(160.0))
            .overflow_y_scroll()
            .p_4()
            .rounded_md()
            .bg(rgb(0x313244))
            .text_color(rgb(0xcdd6f4))
            .child(div().text_color(rgb(0xf38ba8)).child(title))
            .children(self.compile_errors.iter().enumerate().map(|(ix, error)| {
                let place = match (&error.file, error.line) {
                    (Some(file), Some(line)) => format!("{file}, line {line}: "),
                    (None, Some(line)) => format!("Line {line}: "),
                    _ => String::new(),
                };
                let row = div()
                    .id(ix)
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .child(format!("{place}{}", error.message));
                // Only lines of the open file can be jumped to.
                if error.file.is_some() || error.line.is_none() {
                    return row;
                }
                let error = error.clone();
                row.cursor_pointer()
                    .hover(|style| style.bg(rgb(0x45475a)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.editor.update(cx, |editor, cx| {
                            if let Some(range) = error_range(editor.value().as_str(), &error) {
                                editor.set_cursor_position(range.start, window, cx);
                            }
                        });
                    }))
            }))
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

    /// Whether the window can close right away. If there are unsaved edits, it stays open and asks
    /// to save them first; the answer then closes it.
    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.dirty {
            return true;
        }
        cx.spawn_in(window, async move |this, cx| {
            if Self::confirm_unsaved(&this, cx).await? {
                cx.update(|window, _| window.remove_window())?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
        false
    }

    /// Asks to save the unsaved edits, if there are any. Returns whether to go on: false if the
    /// user cancelled or the file couldn't be saved.
    async fn confirm_unsaved(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) -> Result<bool> {
        let (dirty, asking, name) = this.read_with(cx, |this, _| {
            let name = this.path.display().to_string();
            (this.dirty, this.asking_to_save, name)
        })?;
        if !dirty {
            return Ok(true);
        }
        if asking {
            return Ok(false);
        }

        this.update(cx, |this, _| this.asking_to_save = true)?;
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
            .await;
        this.update(cx, |this, _| this.asking_to_save = false)?;

        match answer? {
            0 => this.update_in(cx, |this, window, cx| this.save_or_show_error(window, cx)),
            1 => {
                this.update(cx, |this, _| fs::remove_file(rescue_path(&this.path)).ok())?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Lets the user open another file, and shows the error if that fails.
    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            if let Err(err) = Self::pick_and_load_file(&this, cx).await {
                cx.update(|window, cx| show_error("Can't open the file", &err, window, cx))?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    /// Shows the system file picker and loads the chosen file into the editor.
    /// If there are unsaved edits, asks to save them before replacing them.
    async fn pick_and_load_file(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> Result<()> {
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
            return Ok(());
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
        // Ask only now: the editor stays usable while the picker is open, so there can be new edits.
        // And read the file after that, as saving changes it if it's the one already open.
        if !Self::confirm_unsaved(this, cx).await? {
            return Ok(());
        }
        let source = fs::read_to_string(&path)
            .map_err(|err| anyhow::anyhow!("can't read {}: {err}", path.display()))?;
        this.update_in(cx, |this, window, cx| {
            this.editor
                .update(cx, |editor, cx| editor.set_value(source, window, cx));
            this.path = path;
            this.dirty = false;
            this.compile_errors.clear();
            this.load_error = None;
            this.refresh_preview(cx);
            this.offer_rescued_edits(window, cx);
        })
    }
}

impl Render for Oxleaf {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Box
        div()
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &Save, window, cx| {
                this.save_or_show_error(window, cx);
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
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_or_show_error(window, cx);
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
                            .on_click(cx.listener(|this, _, _, cx| this.compile(cx)))
                            .child(svg().path("play.svg").size_4().text_color(rgb(0xffffff)))
                            .child("Compile"),
                    ),
            )
            // Editor on the left, PDF preview on the right
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Editor::new(&self.editor).size_full()),
                    )
                    .child(self.render_preview()),
            )
            .when(!self.compile_errors.is_empty(), |main| {
                main.child(self.render_errors(cx))
            })
    }
}

/// Shows `err` in a dialog with an OK button.
fn show_error(title: &str, err: &anyhow::Error, window: &mut Window, cx: &mut App) {
    // There is only one answer, so don't wait for it.
    drop(window.prompt(
        PromptLevel::Critical,
        title,
        Some(&err.to_string()),
        &["OK"],
        cx,
    ));
}

/// Renders every page of `pdf_path` to PNG, with its aspect ratio. A missing PDF gives no pages.
fn render_pdf_pages(pdf_path: &Path) -> Result<Vec<(Vec<u8>, f32)>> {
    if !pdf_path.exists() {
        return Ok(Vec::new());
    }
    let pdf = Pdf::new(fs::read(pdf_path)?)
        .map_err(|err| anyhow::anyhow!("can't read {}: {err:?}", pdf_path.display()))?;

    let cache = RenderCache::new();
    let interpreter_settings = InterpreterSettings::default();
    let render_settings = RenderSettings::default();
    let pixmap_settings = PixmapSettings {
        x_scale: PREVIEW_SCALE,
        y_scale: PREVIEW_SCALE,
        bg_color: WHITE,
    };
    pdf.pages()
        .iter()
        .map(|page| {
            let pixmap = hayro::render(
                page,
                &cache,
                &interpreter_settings,
                &render_settings,
                &pixmap_settings,
            );
            let aspect_ratio = f32::from(pixmap.width()) / f32::from(pixmap.height());
            let png = pixmap
                .into_png()
                .map_err(|err| anyhow::anyhow!("can't encode page: {err}"))?;
            Ok((png, aspect_ratio))
        })
        .collect()
}

/// Where the unsaved edits to `path` go when the app quits: `resume.tex.unsaved` for `resume.tex`.
fn rescue_path(path: &Path) -> PathBuf {
    let mut rescue = path.as_os_str().to_owned();
    rescue.push(".unsaved");
    rescue.into()
}

fn is_tex_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tex"))
}

/// The text to underline for `error`, or `None` if it has no line in the open file.
fn error_range(source: &str, error: &CompileError) -> Option<Range<Position>> {
    if error.file.is_some() {
        return None;
    }
    // LaTeX often notices an error on the blank line after it, and a blank line has nothing to
    // underline. So take the last line with text, up to the reported one.
    let (row, text) = source
        .lines()
        .enumerate()
        .take(error.line?)
        .filter(|(_, text)| !text.trim().is_empty())
        .last()?;
    // Columns count characters, not bytes.
    let start = text.chars().take_while(|char| char.is_whitespace()).count();
    let end = text.trim_end().chars().count();
    Some(Position::new(row as u32, start as u32)..Position::new(row as u32, end as u32))
}

fn set_up_shortcuts_and_menu(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(SAVE_KEY, Save, Some(KEY_CONTEXT)),
        KeyBinding::new(QUIT_KEY, Quit, None),
    ]);
    // After the shortcuts, so the menu shows them.
    cx.set_menus([Menu::new("Oxleaf").items([MenuItem::action("Quit Oxleaf", Quit)])]);
}

fn main() {
    gpui_kit::application()
        .with_assets(Assets {
            base: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"),
        })
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            set_up_shortcuts_and_menu(cx);
            Theme::change(ThemeMode::Dark, None, cx);

            let bounds = Bounds::centered(None, size(px(1200.0), px(800.0)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Oxleaf::new(DEFAULT_TEX_FILE.into(), window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
