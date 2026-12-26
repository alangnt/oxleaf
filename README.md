# Oxleaf

A small desktop LaTeX editor written in Rust. Edit a `.tex` file on the left, compile it, and see the PDF on the right.

Oxleaf is built with [GPUI](https://www.gpui.rs/), the UI framework behind the Zed editor, through [gpui-kit](https://gpui-kit.com). PDF pages are rendered with [hayro](https://github.com/LaurenzV/hayro), a PDF renderer written entirely in Rust.

## Features

- **Code editor** with LaTeX syntax highlighting, line numbers, soft wrap, search (<kbd>⌘F</kbd>) and undo.
- **PDF preview** of the compiled document, next to the editor. It refreshes after every compile and is rendered on a background thread, so the window stays responsive.
- **One-click compile** with `latexmk`. Compiling saves the file first.
- **Compile errors in the editor**: the lines that broke the build are underlined, with the message on hover, and listed below the editor. Click one to jump to its line.
- **A failed compile keeps the old PDF**: the PDF on disk goes back to what it was before. Your `.tex` edits are kept.
- **Open any `.tex` file** from the system file picker. If you have unsaved changes, Oxleaf asks to save them first.
- **Unsaved edits survive quitting**: if Oxleaf quits without asking, such as from the Dock or when the Mac shuts down, it keeps them in a `.tex.unsaved` file and offers to restore them the next time you open the document. This doesn't cover crashes or Force Quit.
- **Unsaved-changes marker**: the file name shows a `•` until you save.

## Requirements

- **Rust 1.92 or newer** (the project uses the 2024 edition).
- **A TeX distribution with `latexmk`**, such as [MacTeX](https://www.tug.org/mactex/) or [TeX Live](https://www.tug.org/texlive/). `latexmk` must be on your `PATH`.
- **`bash`**, to run the compile script.

Oxleaf is developed and tested on macOS. GPUI also supports Linux and Windows, but Oxleaf hasn't been tested there.

## Getting started

```sh
git clone git@github.com:alangnt/oxleaf.git
cd oxleaf
cargo run --release
```

The first build compiles GPUI and its dependencies, so it takes a few minutes. Later builds are much faster.

Use `--release` for everyday use: PDF rendering is several times faster than in a debug build.

## Usage

On startup, Oxleaf opens `resume.tex` from the folder you launched it in. If there's no such file, the editor starts empty.

| Action | How |
| --- | --- |
| Open a `.tex` file | **Open file** |
| Save | **Save** or <kbd>⌘S</kbd> (<kbd>Ctrl</kbd>+<kbd>S</kbd> on Linux and Windows) |
| Build the PDF | **Compile** |
| Search in the file | <kbd>⌘F</kbd> |
| Quit | **Oxleaf → Quit Oxleaf** or <kbd>⌘Q</kbd> (<kbd>Ctrl</kbd>+<kbd>Q</kbd> on Linux and Windows) |

**Compile** saves the file, then runs `generate_pdf.sh`. The PDF is written next to the `.tex` file, with the same name (`thesis.tex` → `thesis.pdf`), and the preview shows it. The script deletes `latexmk`'s helper files (`.aux`, `.log`, …) afterwards.

## Project structure

```
.
├── Cargo.toml        # Dependencies: gpui-kit (with syntect), hayro, anyhow
├── generate_pdf.sh   # Runs latexmk -pdf, then removes the helper files
└── src/
    ├── main.rs       # The app: window, editor, preview, error list
    ├── compile.rs    # Runs the script, reads LaTeX's errors, restores the PDF
    ├── tests.rs      # Tests of the app: saving, opening, closing, quitting, marking errors
    └── play.svg      # Icon of the Compile button
```

## Known limitations

- **The window freezes while compiling.** `latexmk` runs on the UI thread. The PDF preview, rendered afterwards, does run in the background.
- **Errors are only underlined in the open file.** Errors in files it includes are listed, but can't be clicked. `latexmk`'s full output is in the terminal Oxleaf was started from.
- **The file picker shows every file type.** GPUI's picker can't filter by extension, so Oxleaf turns away files that don't end in `.tex` after you pick them.
- **Folding works by braces only.** The highlighter recognises patterns but doesn't understand the document's structure, so `\begin…\end` blocks can't be folded.
