//! The Office Open XML spreadsheet writer (.xlsx, with an optional chart)
//! and the zip, relationship and escaping helpers shared with `document`
//! and `slides`, as Happy Bot writes them for every office suite (reference
//! `office_files.py`).
//!
//! The output is the smallest set of parts LibreOffice, Collabora,
//! ONLYOFFICE, Calligra and WPS open, byte-for-byte the same XML text as the
//! reference writes. Functions are pure: they check the input (`Fault`
//! invalid says what is wrong) and return the zip bytes; the caller saves
//! them atomically with undo (`documents::commit`). Text is XML-escaped and
//! control characters XML cannot hold are dropped.
use super::super::api::{Fault, Result};
use regex::Regex;
use serde_json::Value;
use std::{io::Write, sync::LazyLock};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub(super) const CHART_TYPES: [&str; 5] = ["line", "column", "bar", "area", "pie"];
const MAX_ROWS: usize = 100_000;
const MAX_COLUMNS: usize = 200;
const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub(super) const NS_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub(super) const DECLARATION: &str =
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

pub(super) fn text(value: &str) -> String {
    value
        .chars()
        .filter(|c| !matches!(*c as u32, 0..=8 | 0x0b | 0x0c | 0x0e..=0x1f))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn quoteattr(value: &str) -> String {
    format!("\"{}\"", text(value).replace('"', "&quot;"))
}
/// The zip of `parts`, `[Content_Types].xml` first.
pub(super) fn zip(parts: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let failed = || Fault::failed("The file could not be written.");
    let mut out = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut ordered: Vec<&(String, Vec<u8>)> = parts.iter().collect();
    ordered.sort_by_key(|(name, _)| name != "[Content_Types].xml");
    for (name, data) in ordered {
        out.start_file(name.as_str(), options)
            .map_err(|_| failed())?;
        out.write_all(data).map_err(|_| failed())?;
    }
    Ok(out.finish().map_err(|_| failed())?.into_inner())
}
/// A .rels part from `(id, type suffix, target)`.
pub(super) fn relationships(items: &[(&str, &str, &str)]) -> String {
    let body: String = items
        .iter()
        .map(|(id, kind, target)| {
            format!(
                "<Relationship Id=\"{id}\" Type=\"{NS_REL}/{kind}\" Target={}/>",
                quoteattr(target)
            )
        })
        .collect();
    format!("{DECLARATION}<Relationships xmlns=\"{NS_PKG}\">{body}</Relationships>")
}
fn column(index: usize) -> String {
    let mut name = String::new();
    let mut n = index + 1;
    while n > 0 {
        let rest = (n - 1) % 26;
        n = (n - 1) / 26;
        name.insert(0, (b'A' + rest as u8) as char);
    }
    name
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cell {
    Number(f64, String),
    Text(String),
}
impl Cell {
    fn number(&self) -> bool {
        matches!(self, Cell::Number(..))
    }
}
/// Python's `repr` of a JSON number: integers as written, floats with a
/// fractional part or exponent.
fn number_text(n: &serde_json::Number) -> String {
    if n.is_f64() {
        let f = n.as_f64().unwrap_or_default();
        if f.fract() == 0.0 && f.abs() < 1e16 {
            format!("{f:.1}")
        } else {
            f.to_string()
        }
    } else {
        n.to_string()
    }
}
pub(super) fn checked_rows(rows: &Value) -> Result<Vec<Vec<Cell>>> {
    let bad = || {
        Fault::invalid(
            "rows must be a list of rows, each a list of cells; the first row is the header",
        )
    };
    let list = rows.as_array().filter(|r| !r.is_empty()).ok_or_else(bad)?;
    let rows: Vec<&Vec<Value>> = list
        .iter()
        .map(Value::as_array)
        .collect::<Option<_>>()
        .ok_or_else(bad)?;
    if rows.len() > MAX_ROWS || rows.iter().map(|r| r.len()).max().unwrap_or(0) > MAX_COLUMNS {
        return Err(Fault::invalid(format!(
            "at most {MAX_ROWS} rows of {MAX_COLUMNS} columns"
        )));
    }
    Ok(rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| match cell {
                    Value::Number(n) if n.as_f64().is_some_and(f64::is_finite) => {
                        Cell::Number(n.as_f64().unwrap_or_default(), number_text(n))
                    }
                    Value::Null => Cell::Text(String::new()),
                    Value::String(s) => Cell::Text(s.clone()),
                    Value::Bool(b) => Cell::Text(if *b { "True" } else { "False" }.into()),
                    other => Cell::Text(other.to_string()),
                })
                .collect()
        })
        .collect())
}
pub(super) fn sheet_name(name: &str) -> String {
    static BAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\[\]:*?/\\]").unwrap());
    let cleaned: String = BAD
        .replace_all(name, " ")
        .trim()
        .trim_matches('\'')
        .chars()
        .take(31)
        .collect();
    if cleaned.is_empty() {
        "Sheet1".into()
    } else {
        cleaned
    }
}
fn chart_xml(kind: &str, title: &str, sheet: &str, rows: usize, series: &[usize]) -> String {
    let quoted = format!("'{}'", sheet.replace('\'', "''"));
    let categories = format!("{quoted}!$A$2:$A${rows}");
    let parts: Vec<String> = series
        .iter()
        .enumerate()
        .map(|(order, col)| {
            let letter = column(*col);
            format!(
                "<c:ser><c:idx val=\"{order}\"/><c:order val=\"{order}\"/><c:tx><c:strRef><c:f>{q}!${letter}$1</c:f></c:strRef></c:tx>{marker}<c:cat><c:strRef><c:f>{cat}</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>{q}!${letter}$2:${letter}${rows}</c:f></c:numRef></c:val>{smooth}</c:ser>",
                q = text(&quoted),
                cat = text(&categories),
                marker = if kind == "line" { "<c:marker><c:symbol val=\"none\"/></c:marker>" } else { "" },
                smooth = if kind == "line" { "<c:smooth val=\"0\"/>" } else { "" },
            )
        })
        .collect();
    let axes = "<c:axId val=\"500000001\"/><c:axId val=\"500000002\"/>";
    let (plot, axis_parts) = if kind == "pie" {
        (
            format!(
                "<c:pieChart><c:varyColors val=\"1\"/>{}</c:pieChart>",
                parts[0]
            ),
            String::new(),
        )
    } else {
        let element = match kind {
            "line" => "lineChart",
            "area" => "areaChart",
            _ => "barChart",
        };
        let direction = if element == "barChart" {
            format!(
                "<c:barDir val=\"{}\"/><c:grouping val=\"clustered\"/>",
                if kind == "bar" { "bar" } else { "col" }
            )
        } else {
            "<c:grouping val=\"standard\"/>".into()
        };
        let bar = kind == "bar";
        (
            format!(
                "<c:{element}>{direction}<c:varyColors val=\"0\"/>{}{axes}</c:{element}>",
                parts.join("")
            ),
            format!(
                "<c:catAx><c:axId val=\"500000001\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{}\"/><c:crossAx val=\"500000002\"/></c:catAx><c:valAx><c:axId val=\"500000002\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{}\"/><c:majorGridlines/><c:crossAx val=\"500000001\"/></c:valAx>",
                if bar { "l" } else { "b" },
                if bar { "b" } else { "l" }
            ),
        )
    };
    let heading = if title.is_empty() {
        "<c:autoTitleDeleted val=\"1\"/>".into()
    } else {
        format!(
            "<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>",
            text(title)
        )
    };
    format!(
        "{DECLARATION}<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"{NS_REL}\"><c:chart>{heading}<c:plotArea><c:layout/>{plot}{axis_parts}</c:plotArea><c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>"
    )
}
fn drawing_xml(col: usize) -> String {
    format!(
        "{DECLARATION}<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><xdr:twoCellAnchor><xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>21</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"2\" name=\"Chart 1\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:r=\"{NS_REL}\" r:id=\"rId1\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>",
        col + 9
    )
}
const STYLES: &str = "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>";

pub(super) fn part(name: &str, text: String) -> (String, Vec<u8>) {
    (name.into(), text.into_bytes())
}
/// The spreadsheet's bytes; `chart` is `{"type","title"}` or null.
pub(super) fn xlsx(sheet: &str, rows: &[Vec<Cell>], chart: &Value) -> Result<Vec<u8>> {
    let sheet = sheet_name(sheet);
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut series: Vec<usize> = vec![];
    let kind = chart["type"].as_str().unwrap_or("line");
    if chart.is_object() {
        if !CHART_TYPES.contains(&kind) {
            return Err(Fault::invalid(format!(
                "chart type must be one of {}",
                CHART_TYPES.join(", ")
            )));
        }
        if rows.len() < 2 {
            return Err(Fault::invalid(
                "a chart needs a header row and at least one row of data",
            ));
        }
        series = (1..width)
            .filter(|c| {
                rows[1..]
                    .iter()
                    .any(|r| r.get(*c).is_some_and(Cell::number))
            })
            .collect();
        if series.is_empty() {
            return Err(Fault::invalid(
                "a chart needs at least one column of numbers after the first (label) column",
            ));
        }
        if kind == "pie" {
            series.truncate(1);
        }
    }
    let mut cells = String::new();
    for (i, row) in rows.iter().enumerate() {
        let number = i + 1;
        let look = if number == 1 { " s=\"1\"" } else { "" };
        cells.push_str(&format!("<row r=\"{number}\">"));
        for (c, value) in row.iter().enumerate() {
            let reference = format!("{}{number}", column(c));
            match value {
                Cell::Number(_, shown) => cells.push_str(&format!("<c r=\"{reference}\"{look}><v>{shown}</v></c>")),
                Cell::Text(t) if !t.is_empty() => cells.push_str(&format!(
                    "<c r=\"{reference}\"{look} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    text(t)
                )),
                _ => (),
            }
        }
        cells.push_str("</row>");
    }
    let charted = !series.is_empty();
    let mut parts = vec![
        part(
            "[Content_Types].xml",
            format!(
                "{DECLARATION}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>{}</Types>",
                if charted {
                    "<Override PartName=\"/xl/drawings/drawing1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawing+xml\"/><Override PartName=\"/xl/charts/chart1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>"
                } else {
                    ""
                }
            ),
        ),
        part(
            "_rels/.rels",
            relationships(&[("rId1", "officeDocument", "xl/workbook.xml")]),
        ),
        part(
            "xl/workbook.xml",
            format!(
                "{DECLARATION}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"><sheets><sheet name={} sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
                quoteattr(&sheet)
            ),
        ),
        part(
            "xl/_rels/workbook.xml.rels",
            relationships(&[
                ("rId1", "worksheet", "worksheets/sheet1.xml"),
                ("rId2", "styles", "styles.xml"),
            ]),
        ),
        part("xl/styles.xml", format!("{DECLARATION}{STYLES}")),
        part(
            "xl/worksheets/sheet1.xml",
            format!(
                "{DECLARATION}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"><sheetData>{cells}</sheetData>{}</worksheet>",
                if charted {
                    "<drawing r:id=\"rId1\"/>"
                } else {
                    ""
                }
            ),
        ),
    ];
    if charted {
        parts.push(part(
            "xl/worksheets/_rels/sheet1.xml.rels",
            relationships(&[("rId1", "drawing", "../drawings/drawing1.xml")]),
        ));
        parts.push(part("xl/drawings/drawing1.xml", drawing_xml(width + 1)));
        parts.push(part(
            "xl/drawings/_rels/drawing1.xml.rels",
            relationships(&[("rId1", "chart", "../charts/chart1.xml")]),
        ));
        parts.push(part(
            "xl/charts/chart1.xml",
            chart_xml(
                kind,
                chart["title"].as_str().unwrap_or(""),
                &sheet,
                rows.len(),
                &series,
            ),
        ));
    }
    zip(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn read(bytes: &[u8], name: &str) -> String {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(archive.by_index(0).unwrap().name(), "[Content_Types].xml");
        std::io::read_to_string(archive.by_name(name).unwrap()).unwrap()
    }
    #[test]
    fn spreadsheet_with_chart() {
        let rows = checked_rows(&json!([
            ["Category", "Amount"],
            ["Supplies", 12],
            ["Rent <&>", 1.5],
            ["None", null]
        ]))
        .unwrap();
        let bytes = xlsx(
            "Costs: 2026",
            &rows,
            &json!({"type":"column","title":"Costs"}),
        )
        .unwrap();
        let sheet = read(&bytes, "xl/worksheets/sheet1.xml");
        assert!(sheet.contains("<c r=\"B2\"><v>12</v></c>"));
        assert!(sheet.contains("<c r=\"B3\"><v>1.5</v></c>"));
        assert!(sheet.contains("Rent &lt;&amp;&gt;"));
        assert!(sheet.contains("<c r=\"A1\" s=\"1\" t=\"inlineStr\">"));
        assert!(read(&bytes, "xl/workbook.xml").contains("name=\"Costs  2026\""));
        let chart = read(&bytes, "xl/charts/chart1.xml");
        assert!(chart.contains("<c:barDir val=\"col\"/>"), "{chart}");
        assert!(chart.contains("'Costs  2026'!$B$2:$B$4"), "{chart}");
        assert_eq!(column(27), "AB");
        assert!(xlsx("S", &rows[..1], &json!({"type":"line"})).is_err());
        assert!(checked_rows(&json!([1, 2])).is_err());
    }
}
