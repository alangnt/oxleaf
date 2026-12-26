//! Tests of the app in a simulated window: saving, opening, closing, quitting and marking errors.
//! They only use files in temporary folders, and don't need LaTeX.

use super::*;
use gpui_kit::{TestAppContext, VisualTestContext, WindowHandle};

/// A temporary folder, deleted at the end of the test.
struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("oxleaf-{}-{test}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Creates a file in the folder and returns its path.
    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

/// "café" in Latin-1, which isn't valid UTF-8.
const LATIN_1: &[u8] = b"caf\xe9";

type AppWindow = WindowHandle<Oxleaf>;

fn open_app(path: &Path, cx: &mut TestAppContext) -> AppWindow {
    cx.update(|cx| {
        gpui_kit::init(cx);
        set_up_shortcuts_and_menu(cx);
    });
    let path = path.to_path_buf();
    let window = cx.add_window(|window, cx| Oxleaf::new(path, window, cx));
    cx.run_until_parked();
    window
}

/// Types into the editor, as the user would, and returns the text it then holds.
fn type_edit(window: AppWindow, cx: &mut TestAppContext) -> String {
    focus_editor(window, cx).simulate_input("edit");
    let state = state(window, cx);
    assert!(state.dirty, "typing should mark the file as unsaved");
    assert!(state.text.contains("edit"));
    state.text
}

fn focus_editor(window: AppWindow, cx: &mut TestAppContext) -> VisualTestContext {
    window
        .update(cx, |app, window, cx| {
            app.editor.update(cx, |editor, cx| editor.focus(window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    VisualTestContext::from_window(window.into(), cx)
}

/// Clicks the window's close button. Returns whether the window agreed to close right away.
fn click_close(window: AppWindow, cx: &mut TestAppContext) -> bool {
    let closes = VisualTestContext::from_window(window.into(), cx).simulate_close();
    cx.run_until_parked();
    closes
}

fn click_open_file(window: AppWindow, cx: &mut TestAppContext) {
    window
        .update(cx, |app, window, cx| app.open_file(window, cx))
        .unwrap();
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths(), "the file picker should open");
}

/// Chooses a file in the picker, or cancels it with `None`.
fn pick(path: Option<&Path>, cx: &mut TestAppContext) {
    cx.simulate_path_prompt_response(|_| path.map(|path| vec![path.to_path_buf()]));
    cx.run_until_parked();
}

fn answer(button: &str, cx: &mut TestAppContext) {
    cx.simulate_prompt_answer(button);
    cx.run_until_parked();
}

#[track_caller]
fn assert_prompt(title: &str, cx: &TestAppContext) {
    let (message, _) = cx.pending_prompt().expect("a prompt should be open");
    assert!(message.starts_with(title), "unexpected prompt: {message}");
}

fn is_open(cx: &TestAppContext) -> bool {
    !cx.windows().is_empty()
}

#[derive(Debug, PartialEq)]
struct AppState {
    path: PathBuf,
    text: String,
    dirty: bool,
}

fn state(window: AppWindow, cx: &mut TestAppContext) -> AppState {
    window
        .update(cx, |app, _, cx| AppState {
            path: app.path.clone(),
            text: app.editor.read(cx).value().to_string(),
            dirty: app.dirty,
        })
        .unwrap()
}

fn saved(path: &Path, text: &str) -> AppState {
    AppState {
        path: path.to_path_buf(),
        text: text.into(),
        dirty: false,
    }
}

// Starting

#[gpui_kit::test]
fn a_missing_file_starts_empty_and_can_be_saved(cx: &mut TestAppContext) {
    let dir = TempDir::new("missing");
    let path = dir.0.join("new.tex");
    let window = open_app(&path, cx);
    assert_eq!(state(window, cx), saved(&path, ""));

    let text = type_edit(window, cx);
    window
        .update(cx, |app, _, cx| app.save(cx).unwrap())
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}

#[gpui_kit::test]
fn a_file_that_cant_be_read_is_never_overwritten(cx: &mut TestAppContext) {
    let dir = TempDir::new("unreadable");
    let path = dir.file("a.tex", LATIN_1);
    let window = open_app(&path, cx);
    window
        .update(cx, |app, _, cx| {
            assert!(app.compile_errors[0].message.contains("can't read"));
            assert!(app.save(cx).is_err());
            app.compile(cx);
            assert_eq!(app.compile_errors.len(), 1);
        })
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), LATIN_1);
}

// Saving

#[gpui_kit::test]
fn save_writes_the_file(cx: &mut TestAppContext) {
    let dir = TempDir::new("save");
    let path = dir.file("a.tex", "old");
    let window = open_app(&path, cx);
    let text = type_edit(window, cx);

    focus_editor(window, cx).dispatch_action(Save);
    assert!(!cx.has_pending_prompt());
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert_eq!(state(window, cx), saved(&path, &text));
}

#[gpui_kit::test]
fn a_failed_save_shows_why_and_keeps_the_edits(cx: &mut TestAppContext) {
    let dir = TempDir::new("failed-save");
    let window = open_app(&dir.0.join("no-such-folder/a.tex"), cx);
    let text = type_edit(window, cx);

    focus_editor(window, cx).dispatch_action(Save);
    assert_prompt("Can't save", cx);
    answer("OK", cx);
    assert!(state(window, cx).dirty);
    assert_eq!(state(window, cx).text, text);
}

// Closing the window

#[gpui_kit::test]
fn closing_without_edits_doesnt_ask(cx: &mut TestAppContext) {
    let dir = TempDir::new("close-clean");
    let window = open_app(&dir.file("a.tex", "old"), cx);
    assert!(click_close(window, cx));
    assert!(!cx.has_pending_prompt());
}

#[gpui_kit::test]
fn closing_can_save_the_edits(cx: &mut TestAppContext) {
    let dir = TempDir::new("close-save");
    let path = dir.file("a.tex", "old");
    let window = open_app(&path, cx);
    let text = type_edit(window, cx);

    assert!(!click_close(window, cx));
    assert_prompt("Save changes", cx);
    answer("Save", cx);
    assert!(!is_open(cx));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}

#[gpui_kit::test]
fn closing_can_drop_the_edits(cx: &mut TestAppContext) {
    let dir = TempDir::new("close-drop");
    let path = dir.file("a.tex", "old");
    let window = open_app(&path, cx);
    type_edit(window, cx);

    assert!(!click_close(window, cx));
    answer("Don't Save", cx);
    assert!(!is_open(cx));
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
}

#[gpui_kit::test]
fn closing_can_be_cancelled_and_asks_only_once(cx: &mut TestAppContext) {
    let dir = TempDir::new("close-cancel");
    let path = dir.file("a.tex", "old");
    let window = open_app(&path, cx);
    let text = type_edit(window, cx);

    assert!(!click_close(window, cx));
    assert!(!click_close(window, cx));
    answer("Cancel", cx);
    assert!(!cx.has_pending_prompt(), "asked twice");
    assert!(is_open(cx));
    assert_eq!(state(window, cx).text, text);
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");

    // The next try asks again.
    assert!(!click_close(window, cx));
    assert_prompt("Save changes", cx);
}

#[gpui_kit::test]
fn a_failed_save_keeps_the_window_open(cx: &mut TestAppContext) {
    let dir = TempDir::new("close-failed-save");
    let window = open_app(&dir.0.join("no-such-folder/a.tex"), cx);
    type_edit(window, cx);

    assert!(!click_close(window, cx));
    answer("Save", cx);
    assert_prompt("Can't save", cx);
    answer("OK", cx);
    assert!(is_open(cx));
    assert!(state(window, cx).dirty);
}

// Opening another file

#[gpui_kit::test]
fn opening_a_file_without_edits_doesnt_ask(cx: &mut TestAppContext) {
    let dir = TempDir::new("open-clean");
    let other = dir.file("b.tex", "other");
    let window = open_app(&dir.file("a.tex", "old"), cx);

    click_open_file(window, cx);
    pick(Some(&other), cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(state(window, cx), saved(&other, "other"));
}

#[gpui_kit::test]
fn a_file_that_cant_be_opened_keeps_the_current_one(cx: &mut TestAppContext) {
    let dir = TempDir::new("open-bad");
    let path = dir.file("a.tex", "old");
    let window = open_app(&path, cx);

    click_open_file(window, cx);
    pick(Some(&dir.file("latin1.tex", LATIN_1)), cx);
    assert_prompt("Can't open the file", cx);
    answer("OK", cx);

    click_open_file(window, cx);
    pick(Some(&dir.file("notes.txt", "notes")), cx);
    assert_prompt("Not a LaTeX file", cx);
    answer("OK", cx);

    assert_eq!(state(window, cx), saved(&path, "old"));
}

#[gpui_kit::test]
fn cancelling_the_picker_keeps_the_edits(cx: &mut TestAppContext) {
    let dir = TempDir::new("open-cancel-picker");
    let window = open_app(&dir.file("a.tex", "old"), cx);
    type_edit(window, cx);
    let before = state(window, cx);

    click_open_file(window, cx);
    pick(None, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(state(window, cx), before);
}

/// The editor stays usable while the picker is open, so edits made then must not get lost.
#[gpui_kit::test]
fn edits_made_while_picking_can_be_saved(cx: &mut TestAppContext) {
    let dir = TempDir::new("open-save");
    let path = dir.file("a.tex", "old");
    let other = dir.file("b.tex", "other");
    let window = open_app(&path, cx);

    click_open_file(window, cx);
    let text = type_edit(window, cx);
    pick(Some(&other), cx);
    assert_prompt("Save changes", cx);
    answer("Save", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert_eq!(state(window, cx), saved(&other, "other"));
}

#[gpui_kit::test]
fn opening_can_drop_the_edits_or_be_cancelled(cx: &mut TestAppContext) {
    let dir = TempDir::new("open-drop");
    let path = dir.file("a.tex", "old");
    let other = dir.file("b.tex", "other");
    let window = open_app(&path, cx);
    type_edit(window, cx);
    let before = state(window, cx);

    click_open_file(window, cx);
    pick(Some(&other), cx);
    answer("Cancel", cx);
    assert_eq!(state(window, cx), before);

    click_open_file(window, cx);
    pick(Some(&other), cx);
    answer("Don't Save", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    assert_eq!(state(window, cx), saved(&other, "other"));
}

/// Saving changes the file, so it has to be read after that.
#[gpui_kit::test]
fn reopening_the_open_file_shows_what_was_just_saved(cx: &mut TestAppContext) {
    let dir = TempDir::new("open-same");
    let path = dir.file("a.tex", "old");
    let window = open_app(&path, cx);
    let text = type_edit(window, cx);

    click_open_file(window, cx);
    pick(Some(&path), cx);
    answer("Save", cx);
    assert_eq!(state(window, cx), saved(&path, &text));
}

// Quitting with the shortcut or the menu

fn press_quit(window: AppWindow, cx: &mut TestAppContext) {
    VisualTestContext::from_window(window.into(), cx).simulate_keystrokes(QUIT_KEY);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn quit_without_edits_closes_at_once(cx: &mut TestAppContext) {
    let dir = TempDir::new("shortcut-clean");
    // Without a click in the editor first, nothing has the focus.
    let window = open_app(&dir.file("a.tex", "old"), cx);
    press_quit(window, cx);
    assert!(!cx.has_pending_prompt());
    assert!(!is_open(cx));
}

#[gpui_kit::test]
fn quit_asks_about_unsaved_edits(cx: &mut TestAppContext) {
    let dir = TempDir::new("shortcut-edits");
    let path = dir.file("a.tex", "old");
    let window = open_app(&path, cx);
    let text = type_edit(window, cx);

    press_quit(window, cx);
    press_quit(window, cx);
    assert_prompt("Save changes", cx);
    answer("Cancel", cx);
    assert!(!cx.has_pending_prompt(), "asked twice");
    assert!(is_open(cx));
    assert_eq!(state(window, cx).text, text);

    press_quit(window, cx);
    answer("Save", cx);
    assert!(!is_open(cx));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert!(!dir.0.join("a.tex.unsaved").exists());
}

#[gpui_kit::test]
fn the_menu_can_quit(cx: &mut TestAppContext) {
    let dir = TempDir::new("menu");
    let window = open_app(&dir.file("a.tex", "old"), cx);
    type_edit(window, cx);

    let menus = cx.update(|cx| cx.get_menus()).unwrap();
    assert_eq!(menus[0].items.len(), 1);
    window
        .update(cx, |_, window, cx| {
            // macOS greys out the item otherwise.
            assert!(window.is_action_available(&Quit, cx));
        })
        .unwrap();
    cx.update(|cx| cx.dispatch_action(&Quit));
    cx.run_until_parked();
    assert_prompt("Save changes", cx);
}

// Quitting without closing the window, such as from the Dock

#[gpui_kit::test]
fn quitting_keeps_the_edits_in_a_rescue_file(cx: &mut TestAppContext) {
    let dir = TempDir::new("quit-edits");
    let path = dir.file("a.tex", "old");
    let window = open_app(&path, cx);
    let text = type_edit(window, cx);

    cx.update(|cx| cx.shutdown());
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    let rescue = dir.0.join("a.tex.unsaved");
    assert_eq!(fs::read_to_string(rescue).unwrap(), text);
}

#[gpui_kit::test]
fn quitting_without_edits_leaves_no_rescue_file(cx: &mut TestAppContext) {
    let dir = TempDir::new("quit-clean");
    open_app(&dir.file("a.tex", "old"), cx);
    cx.update(|cx| cx.shutdown());
    assert!(!dir.0.join("a.tex.unsaved").exists());
}

#[gpui_kit::test]
fn rescued_edits_can_be_restored(cx: &mut TestAppContext) {
    let dir = TempDir::new("rescue-restore");
    let path = dir.file("a.tex", "old");
    let rescue = dir.file("a.tex.unsaved", "rescued");
    let window = open_app(&path, cx);
    assert_prompt("Restore unsaved changes", cx);
    answer("Restore", cx);

    let restored = state(window, cx);
    assert_eq!(restored.text, "rescued");
    assert!(restored.dirty);
    // Nothing on disk changes until the edits are saved.
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    assert!(rescue.exists());

    focus_editor(window, cx).dispatch_action(Save);
    assert_eq!(fs::read_to_string(&path).unwrap(), "rescued");
    assert!(!rescue.exists());
}

#[gpui_kit::test]
fn rescued_edits_can_be_discarded(cx: &mut TestAppContext) {
    let dir = TempDir::new("rescue-discard");
    let path = dir.file("a.tex", "old");
    let rescue = dir.file("a.tex.unsaved", "rescued");
    let window = open_app(&path, cx);
    answer("Discard", cx);
    assert_eq!(state(window, cx), saved(&path, "old"));
    assert!(!rescue.exists());
}

#[gpui_kit::test]
fn quitting_before_answering_keeps_the_rescue_file(cx: &mut TestAppContext) {
    let dir = TempDir::new("rescue-unanswered");
    let path = dir.file("a.tex", "old");
    let rescue = dir.file("a.tex.unsaved", "rescued");
    open_app(&path, cx);
    assert_prompt("Restore unsaved changes", cx);
    cx.update(|cx| cx.shutdown());
    assert_eq!(fs::read_to_string(&rescue).unwrap(), "rescued");
}

/// Restored edits that are then dropped must not come back at the next start.
#[gpui_kit::test]
fn dropping_restored_edits_removes_the_rescue_file(cx: &mut TestAppContext) {
    let dir = TempDir::new("rescue-drop");
    let path = dir.file("a.tex", "old");
    let rescue = dir.file("a.tex.unsaved", "rescued");
    let window = open_app(&path, cx);
    answer("Restore", cx);

    assert!(!click_close(window, cx));
    answer("Don't Save", cx);
    assert!(!is_open(cx));
    cx.update(|cx| cx.shutdown());
    assert!(!rescue.exists());
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
}

#[gpui_kit::test]
fn opening_a_file_offers_its_rescued_edits(cx: &mut TestAppContext) {
    let dir = TempDir::new("rescue-open");
    let other = dir.file("b.tex", "other");
    dir.file("b.tex.unsaved", "rescued");
    let window = open_app(&dir.file("a.tex", "old"), cx);
    assert!(!cx.has_pending_prompt());

    click_open_file(window, cx);
    pick(Some(&other), cx);
    assert_prompt("Restore unsaved changes", cx);
    answer("Restore", cx);
    assert_eq!(state(window, cx).path, other);
    assert_eq!(state(window, cx).text, "rescued");
}

// Marking errors

#[gpui_kit::test]
fn errors_are_underlined_in_the_open_file_only(cx: &mut TestAppContext) {
    let dir = TempDir::new("marks");
    // The accents check that columns count characters: é takes two bytes. The spaces at the end
    // give a wrong column room to show, as the editor cuts it off at the end of the line.
    let source = "first\n  éé \\oops    \n\nlast";
    let window = open_app(&dir.file("a.tex", source), cx);
    let error = |file: Option<&str>, line| CompileError {
        file: file.map(Into::into),
        line: Some(line),
        message: "oops".into(),
    };
    window
        .update(cx, |app, _, cx| {
            // Line 3 is blank, so its error goes to line 2.
            app.compile_errors = vec![error(None, 3), error(Some("chapter.tex"), 1)];
            app.mark_errors(cx);
            app.editor.update(cx, |editor, _| {
                let marks: Vec<&str> = editor
                    .diagnostics_mut()
                    .unwrap()
                    .iter()
                    .map(|mark| &source[mark.range.clone()])
                    .collect();
                assert_eq!(marks, ["éé \\oops"]);
            });
        })
        .unwrap();
}
