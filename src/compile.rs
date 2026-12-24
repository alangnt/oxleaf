//! Runs generate_pdf.sh, reads the errors LaTeX reports, and puts the old PDF back on failure.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Output};

#[derive(Debug, Clone, PartialEq)]
pub struct CompileError {
    /// The file the error is in, or `None` for the open file.
    pub file: Option<String>,
    /// The line of the error, starting at 1. LaTeX doesn't always give one.
    pub line: Option<usize>,
    pub message: String,
}

impl CompileError {
    /// An error that isn't tied to a place in the document.
    pub fn general(message: impl Into<String>) -> Self {
        Self {
            file: None,
            line: None,
            message: message.into(),
        }
    }
}

/// Builds the PDF of `tex_file`, whose saved content is `source`.
/// If that fails, the PDF on disk goes back to what it was before the call.
pub fn compile(tex_file: &Path, source: &str) -> Result<(), Vec<CompileError>> {
    let pdf_path = tex_file.with_extension("pdf");
    // A failed build can still overwrite or delete the PDF, so keep a copy.
    let old_pdf = match fs::read(&pdf_path) {
        Ok(pdf) => Some(pdf),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(vec![CompileError::general(format!(
                "Not compiled: can't back up {}: {err}",
                pdf_path.display()
            ))]);
        }
    };

    let mut errors = match run_generate_pdf(tex_file) {
        Ok(output) if output.status.success() => return Ok(()),
        Ok(output) => {
            let main_file = tex_file.file_name().unwrap_or_default().to_string_lossy();
            let log = String::from_utf8_lossy(&output.stdout);
            let errors = parse_errors(&log, &main_file, source);
            if !errors.is_empty() {
                errors
            } else if output.status.code() == Some(127) {
                vec![CompileError::general(
                    "latexmk wasn't found. Install a TeX distribution and check your PATH.",
                )]
            } else {
                vec![CompileError::general(format!(
                    "The build failed ({}). See the terminal for details.",
                    output.status
                ))]
            }
        }
        Err(err) => vec![CompileError::general(format!(
            "Can't run generate_pdf.sh: {err}"
        ))],
    };

    if let Err(err) = restore_pdf(&pdf_path, old_pdf.as_deref()) {
        errors.push(CompileError::general(format!(
            "Can't restore {}: {err}",
            pdf_path.display()
        )));
    }
    Err(errors)
}

/// Puts `old_pdf` back at `pdf_path`, or removes the file if there was none.
fn restore_pdf(pdf_path: &Path, old_pdf: Option<&[u8]>) -> io::Result<()> {
    match old_pdf {
        Some(pdf) => fs::write(pdf_path, pdf),
        None => match fs::remove_file(pdf_path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        },
    }
}

/// Runs generate_pdf.sh on `tex_file`, from the file's own folder so the PDF lands next to it.
fn run_generate_pdf(tex_file: &Path) -> io::Result<Output> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("generate_pdf.sh");
    let dir = tex_file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = tex_file
        .file_stem()
        .ok_or_else(|| io::Error::other(format!("not a file: {}", tex_file.display())))?;

    let output = Command::new("bash")
        .arg(script)
        .arg(name)
        .current_dir(dir)
        .output()?;
    // Keep the full output available in the terminal.
    print!("{}", String::from_utf8_lossy(&output.stdout));
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    println!("exited with: {}", output.status);
    Ok(output)
}

/// Finds the errors in LaTeX's output. They look like `./file.tex:12: message`, or
/// `! message` when LaTeX doesn't know the line.
fn parse_errors(log: &str, main_file: &str, source: &str) -> Vec<CompileError> {
    let mut errors: Vec<CompileError> = Vec::new();
    let mut lines = log.lines().peekable();

    while let Some(text) = lines.next() {
        let (file, line, message) = if let Some(message) = text.strip_prefix("! ") {
            (None, None, message)
        } else if let Some((file, line, message)) = split_location(text) {
            let file = file.strip_prefix("./").unwrap_or(file);
            let file = (file != main_file).then(|| file.to_string());
            (file, Some(line), message)
        } else {
            continue;
        };
        let message = message.trim();
        let message = message.strip_prefix("LaTeX Error: ").unwrap_or(message);

        // Only says that LaTeX gave up; the cause was reported before.
        if message.starts_with("==> Fatal error") {
            continue;
        }

        let mut error = CompileError {
            file,
            line,
            message: message.to_string(),
        };
        if message == "Emergency stop." {
            if line.is_none() && !source.contains("\\end{document}") {
                error.message = "The file ended too early: \\end{document} is missing.".into();
                error.line = Some(source.lines().count());
            } else if let Some(cause) = errors.last_mut() {
                // A missing file is reported without a line, which comes with the stop.
                if cause.line.is_none() && line.is_some() {
                    cause.line = match &error.file {
                        None => missing_file_line(source, &cause.message, line).or(line),
                        Some(_) => line,
                    };
                    cause.file = error.file;
                }
                continue;
            }
        } else if message == "Undefined control sequence." {
            // The next line of output ends with the unknown command.
            if let Some(next) = lines.peek()
                && let Some(start) = next.rfind('\\')
            {
                error.message = format!("Undefined command: {}", next[start..].trim());
            }
        } else if message.starts_with("File ended while scanning") && line.is_none() {
            error.line = unclosed_brace_line(source);
            if error.line.is_some() {
                error.message = format!("This {{ is never closed. {message}");
            }
        }

        if !errors.contains(&error) {
            errors.push(error);
        }
    }
    errors
}

/// Splits `file.tex:12: message` into its parts.
fn split_location(text: &str) -> Option<(&str, usize, &str)> {
    let (location, message) = text.split_once(": ")?;
    let (file, line) = location.rsplit_once(':')?;
    // The dot of the extension tells a file from other text with colons, such as a time.
    file.contains('.')
        .then_some((file, line.parse().ok()?, message))
}

/// LaTeX notices a missing package after the line that asks for it. Given an error like
/// "File `name.sty' not found.", finds the last line up to `reported` that mentions the file.
fn missing_file_line(source: &str, message: &str, reported: Option<usize>) -> Option<usize> {
    let (name, _) = message.strip_prefix("File `")?.split_once('\'')?;
    let stem = Path::new(name).file_stem()?.to_str()?;
    let lines: Vec<&str> = source.lines().take(reported?).collect();
    lines
        .iter()
        .rposition(|line| line.contains(stem))
        .map(|row| row + 1)
}

/// The line of the outermost `{` that has no matching `}`.
fn unclosed_brace_line(source: &str) -> Option<usize> {
    let mut open = Vec::new();
    for (row, line) in source.lines().enumerate() {
        let mut chars = line.chars();
        while let Some(char) = chars.next() {
            match char {
                // Skip escaped characters, such as \{ and \%.
                '\\' => {
                    chars.next();
                }
                '%' => break,
                '{' => open.push(row + 1),
                '}' => {
                    open.pop();
                }
                _ => {}
            }
        }
    }
    open.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(file: Option<&str>, line: Option<usize>, message: &str) -> CompileError {
        CompileError {
            file: file.map(Into::into),
            line,
            message: message.into(),
        }
    }

    #[test]
    fn reads_errors_from_the_open_file_and_included_files() {
        let log = "(./main.tex\n\
            ./chap.tex:1: Undefined control sequence.\n\
            l.1 chapter \\oops\n\
            ./main.tex:5: Undefined control sequence.\n\
            \\foo ->\\inner \n\
            l.5 \\foo\n\
            ./main.tex:9: LaTeX Error: Environment foo undefined.\n";
        assert_eq!(
            parse_errors(log, "main.tex", ""),
            [
                error(Some("chap.tex"), Some(1), "Undefined command: \\oops"),
                error(None, Some(5), "Undefined command: \\inner"),
                error(None, Some(9), "Environment foo undefined."),
            ]
        );
    }

    #[test]
    fn missing_package_points_at_the_line_that_loads_it() {
        let source =
            "\\documentclass{article}\n\\usepackage{nope}\n\n\\begin{document}\n\\end{document}";
        let log = "! LaTeX Error: File `nope.sty' not found.\n\
            ./main.tex:4: Emergency stop.\n\
            ./main.tex:4:  ==> Fatal error occurred, no output PDF file produced!\n";
        assert_eq!(
            parse_errors(log, "main.tex", source),
            [error(None, Some(2), "File `nope.sty' not found.")]
        );
    }

    #[test]
    fn unclosed_brace_points_at_the_brace() {
        let source = "\\begin{document}\n\\{ % {\n\\textbf{oops\n\\emph{ok}\n\\end{document}";
        let log = "! File ended while scanning use of \\textbf .\n! Emergency stop.\n";
        let errors = parse_errors(log, "main.tex", source);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].line, Some(3));
    }

    #[test]
    fn missing_end_of_document_points_at_the_last_line() {
        let source = "\\begin{document}\nHi";
        let log = "! Emergency stop.\n!  ==> Fatal error occurred, no output PDF file produced!\n";
        let errors = parse_errors(log, "main.tex", source);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].line, Some(2));
    }

    #[test]
    fn ignores_other_output() {
        let log = "Latexmk: applying rule 'pdflatex'...\n12:30:45: tick\n  ! LaTeX Error: quoted\n";
        assert_eq!(parse_errors(log, "main.tex", ""), []);
    }
}
