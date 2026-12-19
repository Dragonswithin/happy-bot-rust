//! Making office files with the Craft suite's own command lines (WordCraft,
//! GridCraft and DeckCraft by ArtCraft; reference `office_craft.py`), used by
//! the office tools when the user chose the Craft suite and every Craft
//! command line runs (`suites::craft_commands`).
//!
//! - spreadsheet: the rows go to `table.csv`, which `gridcraft-cli run`
//!   imports as a table on the named sheet (`data.fromTextCsv`); the empty
//!   starting sheet is removed (`home.deleteSheet`), a chart of the table is
//!   inserted when asked (`insert.chart`) and the workbook is saved (`--out`);
//! - document: `document.md` is converted by `wordcraft-cli convert`;
//! - presentation: `deckcraft-cli run` adds a title slide and
//!   title-and-content slides (`slide.new`); a slide with a picture gets a
//!   title-only layout, its points in a text box on the left (`insert.textBox`
//!   at `POINTS_SIZE`) and the picture placed as `slides::picture_box` places
//!   it in Happy Bot's own files (`insert.picture`); then the empty slide a
//!   new deck starts with is removed (`slide.delete`) and the deck saved
//!   (`--save`).
//!
//! Each `--cmd` argument is `name=<JSON>` written as Python's `json.dumps`
//! writes it (`", "` and `": "` separators, keys in the reference's order,
//! non-ASCII kept), so the apps receive the reference's exact arguments.
//!
//! Inputs and the output live in a private temporary folder
//! (`happy-bot-office-*`, mode 0700) that is removed afterwards. Unlike the
//! reference, the app saves into that folder under the final file name and
//! `make` returns the bytes, so the caller still saves the file atomically,
//! never replaces one and records undo (`documents::commit`). Each run is
//! limited to `TIMEOUT` seconds and its process group is killed after it
//! (`process::run`). Any failure is the `Err` text the caller reports
//! before writing the file itself, as the reference's `CraftError` is.
use super::{
    super::{documents, process},
    files::Cell,
    slides::{self, POINTS_BESIDE_PICTURE, Slide},
};
use serde_json::Value;
use std::{fmt::Write as _, path::Path};
use tokio::process::Command;

/// The points' font size beside a picture, as `slides` writes them.
const POINTS_SIZE: i64 = 24;
/// Seconds one Craft command line may run.
const TIMEOUT: u64 = 120;
/// The most output a Craft command line may print.
const OUTPUT_LIMIT: usize = 1024 * 1024;

/// What to make: the checked input of one office tool.
pub(super) enum Job<'a> {
    Spreadsheet {
        sheet: &'a str,
        rows: &'a [Vec<Cell>],
        /// The chart type and optional title, when a chart is wanted.
        chart: Option<(&'a str, Option<String>)>,
    },
    Document(&'a str),
    /// The slides and, for each, the picture's original file when it is a
    /// file on this computer (else the picture bytes are copied).
    Presentation(&'a [Slide], &'a [Option<String>]),
}

/// A value as Python's `json.dumps(value, ensure_ascii=False)` writes it.
fn python_json(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(python_json).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Object(map) => {
            let inner: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", Value::from(k.as_str()), python_json(v)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
        other => other.to_string(),
    }
}
/// `--cmd name={params}` with the parameters in the given order.
fn cmd(steps: &mut Vec<String>, name: &str, params: &[(&str, Value)]) {
    let inner: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{}: {}", Value::from(*k), python_json(v)))
        .collect();
    steps.push("--cmd".into());
    steps.push(format!("{name}={{{}}}", inner.join(", ")));
}
/// A spreadsheet column's letters from its 0-based index; "" for -1, as the
/// reference's `_column` gives.
fn column(index: i64) -> String {
    let mut name = String::new();
    let mut index = index + 1;
    while index > 0 {
        let rest = (index - 1) % 26;
        index = (index - 1) / 26;
        name.insert(0, char::from(b'A' + rest as u8));
    }
    name
}
/// The rows as Python's `csv.writer` writes them (excel dialect: minimal
/// quoting, `\r\n` line ends, a lone empty field written as `""`).
fn csv(rows: &[Vec<Cell>]) -> String {
    let mut out = String::new();
    for row in rows {
        let fields: Vec<String> = row
            .iter()
            .map(|cell| {
                let text = match cell {
                    Cell::Number(_, text) | Cell::Text(text) => text.as_str(),
                };
                if text.contains([',', '"', '\r', '\n']) || (row.len() == 1 && text.is_empty()) {
                    format!("\"{}\"", text.replace('"', "\"\""))
                } else {
                    text.to_owned()
                }
            })
            .collect();
        let _ = write!(out, "{}\r\n", fields.join(","));
    }
    out
}
fn spreadsheet_steps(
    csv_path: &Path,
    sheet: &str,
    rows: &[Vec<Cell>],
    chart: &Option<(&str, Option<String>)>,
) -> Vec<String> {
    let mut steps = vec![];
    cmd(
        &mut steps,
        "data.fromTextCsv",
        &[
            ("path", csv_path.to_string_lossy().as_ref().into()),
            ("sheet", sheet.into()),
        ],
    );
    cmd(
        &mut steps,
        "home.deleteSheet",
        &[("sheet", "Sheet1".into())],
    );
    if let Some((kind, title)) = chart {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0) as i64;
        let quoted = format!("'{}'", sheet.replace('\'', "''"));
        let mut params = vec![
            (
                "range",
                format!("{quoted}!A1:{}{}", column(width - 1), rows.len()).into(),
            ),
            ("type", (*kind).into()),
        ];
        if let Some(title) = title {
            params.push(("title", title.as_str().into()));
        }
        params.push(("at", format!("{}2", column(width + 1)).into()));
        cmd(&mut steps, "insert.chart", &params);
    }
    steps
}
/// The `deckcraft-cli run` steps; `pictures[i]` is slide i's picture file.
fn presentation_steps(slides_in: &[Slide], pictures: &[Option<String>]) -> Vec<String> {
    let mut steps = vec![];
    for (number, slide) in slides_in.iter().enumerate() {
        let title = slide.title.as_str();
        let (Some(data), Some(Some(path))) = (&slide.picture, pictures.get(number)) else {
            let layout = if number == 0 {
                "title"
            } else {
                "titleAndContent"
            };
            cmd(
                &mut steps,
                "slide.new",
                &[
                    ("layout", layout.into()),
                    ("title", title.into()),
                    ("body", slide.points.join("\n").into()),
                ],
            );
            continue;
        };
        cmd(
            &mut steps,
            "slide.new",
            &[("layout", "titleOnly".into()), ("title", title.into())],
        );
        if !slide.points.is_empty() {
            let text: Vec<String> = slide.points.iter().map(|p| format!("• {p}")).collect();
            cmd(
                &mut steps,
                "insert.textBox",
                &[
                    ("rect", POINTS_BESIDE_PICTURE.to_vec().into()),
                    ("text", text.join("\n").into()),
                ],
            );
            // The new box is selected; its default size is small.
            cmd(&mut steps, "format.size", &[("size", POINTS_SIZE.into())]);
        }
        let rect = slides::picture_box(slides::picture_size(data), !slide.points.is_empty());
        cmd(
            &mut steps,
            "insert.picture",
            &[
                ("path", path.as_str().into()),
                ("rect", rect.to_vec().into()),
            ],
        );
    }
    // The empty slide a new presentation starts with.
    cmd(&mut steps, "slide.delete", &[("index", 0.into())]);
    steps
}
/// Run one Craft command line; the reference's `CraftError` text on failure.
async fn run(command: &[String], args: &[String]) -> Result<(), String> {
    let mut cmd = Command::new(&command[0]);
    cmd.args(&command[1..]).args(args);
    let out = match process::run(&mut cmd, &[], OUTPUT_LIMIT, TIMEOUT).await {
        Ok(out) => out,
        Err(e) if e.code == "timeout" => {
            let name = Path::new(&command[0])
                .file_name()
                .map_or_else(|| command[0].clone(), |n| n.to_string_lossy().into_owned());
            return Err(format!("{name} took longer than {TIMEOUT} seconds"));
        }
        Err(e) => return Err(e.message),
    };
    if out.success {
        return Ok(());
    }
    let shown = if out.stderr.is_empty() {
        &out.stdout
    } else {
        &out.stderr
    };
    let text = String::from_utf8_lossy(shown);
    let chars: Vec<char> = text.trim().chars().collect();
    let tail: String = chars[chars.len().saturating_sub(400)..].iter().collect();
    if tail.is_empty() {
        Err(format!("exit status {}", out.code.unwrap_or(-1)))
    } else {
        Err(tail)
    }
}
/// Make the file `file_name` with the Craft app `command`; its bytes.
pub(super) async fn make(
    command: &[String],
    file_name: &str,
    job: Job<'_>,
) -> Result<Vec<u8>, String> {
    let work = tempfile::Builder::new()
        .prefix("happy-bot-office-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let out = work.path().join(file_name);
    let out_text = out.to_string_lossy().into_owned();
    let write = |name: &str, data: &[u8]| {
        let path = work.path().join(name);
        std::fs::write(&path, data)
            .map(|()| path)
            .map_err(|e| e.to_string())
    };
    let args = match job {
        Job::Spreadsheet { sheet, rows, chart } => {
            let source = write("table.csv", csv(rows).as_bytes())?;
            let mut args = vec!["run".to_owned()];
            args.extend(spreadsheet_steps(&source, sheet, rows, &chart));
            args.extend(["--out".to_owned(), out_text]);
            args
        }
        Job::Document(markdown) => {
            let source = write("document.md", markdown.as_bytes())?;
            vec![
                "convert".to_owned(),
                source.to_string_lossy().into_owned(),
                out_text,
            ]
        }
        Job::Presentation(list, originals) => {
            let mut pictures = vec![];
            for (number, slide) in list.iter().enumerate() {
                pictures.push(match (&slide.picture, originals.get(number)) {
                    (None, _) => None,
                    (Some(_), Some(Some(path))) => Some(path.clone()),
                    (Some(data), _) => {
                        // A photo's preview, kept in the private folder.
                        let name = format!("slide-{}.{}", number + 1, slides::picture_kind(data));
                        Some(write(&name, data)?.to_string_lossy().into_owned())
                    }
                });
            }
            let mut args = vec!["run".to_owned()];
            args.extend(presentation_steps(list, &pictures));
            args.extend(["--save".to_owned(), out_text]);
            args
        }
    };
    run(command, &args).await?;
    let made = out
        .symlink_metadata()
        .ok()
        .filter(|m| m.is_file() && m.len() <= documents::LIMIT)
        .and_then(|_| std::fs::read(&out).ok())
        .filter(|data| !data.is_empty());
    made.ok_or_else(|| {
        format!(
            "{} did not save {file_name}",
            Path::new(&command[0]).display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arguments_are_python_json_in_reference_order() {
        assert_eq!(
            python_json(&json!({"a":[1,2],"b":"é\n\"x\""})),
            "{\"a\": [1, 2], \"b\": \"é\\n\\\"x\\\"\"}"
        );
        let mut steps = vec![];
        cmd(
            &mut steps,
            "insert.chart",
            &[
                ("range", "'S'!A1:B2".into()),
                ("type", "pie".into()),
                ("at", "D2".into()),
            ],
        );
        assert_eq!(
            steps,
            [
                "--cmd",
                "insert.chart={\"range\": \"'S'!A1:B2\", \"type\": \"pie\", \"at\": \"D2\"}"
            ]
        );
        assert_eq!(
            (column(-1), column(0), column(25), column(26), column(701)),
            ("".into(), "A".into(), "Z".into(), "AA".into(), "ZZ".into())
        );
    }

    #[test]
    fn csv_quotes_like_python() {
        let rows = vec![
            vec![Cell::Text("Item".into()), Cell::Text("Note, \"x\"".into())],
            vec![Cell::Text("Tent".into()), Cell::Number(1.5, "1.5".into())],
            vec![Cell::Text(String::new())],
        ];
        assert_eq!(
            csv(&rows),
            "Item,\"Note, \"\"x\"\"\"\r\nTent,1.5\r\n\"\"\r\n"
        );
    }

    #[test]
    fn spreadsheet_and_presentation_steps() {
        let rows = vec![
            vec![Cell::Text("Item".into()), Cell::Text("Amount".into())],
            vec![Cell::Text("Tent".into()), Cell::Number(120.0, "120".into())],
        ];
        let steps = spreadsheet_steps(
            Path::new("/w/table.csv"),
            "Bob's",
            &rows,
            &Some(("line", Some("Costs".into()))),
        );
        assert_eq!(
            steps,
            [
                "--cmd",
                "data.fromTextCsv={\"path\": \"/w/table.csv\", \"sheet\": \"Bob's\"}",
                "--cmd",
                "home.deleteSheet={\"sheet\": \"Sheet1\"}",
                "--cmd",
                "insert.chart={\"range\": \"'Bob''s'!A1:B2\", \"type\": \"line\", \"title\": \"Costs\", \"at\": \"D2\"}",
            ]
        );
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 200, 0, 0, 0, 100]);
        let deck = [
            Slide {
                title: "Trip".into(),
                points: vec!["June".into()],
                picture: None,
            },
            Slide {
                title: "Beach".into(),
                points: vec!["Sun".into(), "Sea".into()],
                picture: Some(png),
            },
        ];
        let steps = presentation_steps(&deck, &[None, Some("/p/a.png".into())]);
        assert_eq!(
            steps
                .iter()
                .filter(|s| *s != "--cmd")
                .cloned()
                .collect::<Vec<_>>(),
            [
                "slide.new={\"layout\": \"title\", \"title\": \"Trip\", \"body\": \"June\"}",
                "slide.new={\"layout\": \"titleOnly\", \"title\": \"Beach\"}",
                "insert.textBox={\"rect\": [54, 126, 420, 360], \"text\": \"• Sun\\n• Sea\"}",
                "format.size={\"size\": 24}",
                "insert.picture={\"path\": \"/p/a.png\", \"rect\": [500, 204, 406, 203]}",
                "slide.delete={\"index\": 0}",
            ]
        );
    }
}
