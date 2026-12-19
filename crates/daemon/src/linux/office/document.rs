//! The Office Open XML document writer: a .docx from Markdown headings
//! (#, ##, ###), paragraphs with **bold** and *italic*, bullet and numbered
//! lists (drawn as indented lines, so no numbering definitions are needed)
//! and pipe tables (reference `office_files.write_docx`). Pure: returns the
//! zip bytes, or `Fault` invalid for empty text.
use super::{
    super::api::{Fault, Result},
    files::{DECLARATION, NS_REL, part, relationships, text, zip},
};
use regex::Regex;
use std::sync::LazyLock;

const NS_WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
fn runs(line: &str, bold: bool, size: u32) -> String {
    static INLINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\*\*[^*]+\*\*|\*[^*]+\*").unwrap());
    let mut pieces = vec![];
    let mut last = 0;
    for m in INLINE.find_iter(line) {
        pieces.push(&line[last..m.start()]);
        pieces.push(m.as_str());
        last = m.end();
    }
    pieces.push(&line[last..]);
    pieces
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|piece| {
            let strong = bold || piece.starts_with("**");
            let emphasis = piece.starts_with('*') && !piece.starts_with("**");
            let shown = if strong && piece.starts_with("**") || emphasis {
                piece.trim_matches('*')
            } else {
                piece
            };
            let look = format!(
                "{}{}{}",
                if strong { "<w:b/>" } else { "" },
                if emphasis { "<w:i/>" } else { "" },
                if size > 0 {
                    format!("<w:sz w:val=\"{size}\"/>")
                } else {
                    String::new()
                }
            );
            let props = if look.is_empty() {
                String::new()
            } else {
                format!("<w:rPr>{look}</w:rPr>")
            };
            format!(
                "<w:r>{props}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
                text(shown)
            )
        })
        .collect()
}
fn paragraph(body: &str, after: u32, indent: u32) -> String {
    let ind = if indent > 0 {
        format!("<w:ind w:left=\"{indent}\" w:hanging=\"280\"/>")
    } else {
        String::new()
    };
    format!("<w:p><w:pPr><w:spacing w:after=\"{after}\"/>{ind}</w:pPr>{body}</w:p>")
}
fn table(lines: &[&str]) -> String {
    static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\|?\s*:?-{2,}.*$").unwrap());
    let rows: Vec<Vec<&str>> = lines
        .iter()
        .filter(|l| !RULE.is_match(l))
        .map(|l| {
            l.trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect()
        })
        .collect();
    let border: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
        .iter()
        .map(|s| format!("<w:{s} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"999999\"/>"))
        .collect();
    let body: String = rows
        .iter()
        .enumerate()
        .map(|(n, row)| {
            format!(
                "<w:tr>{}</w:tr>",
                row.iter()
                    .map(|c| format!("<w:tc><w:p>{}</w:p></w:tc>", runs(c, n == 0, 0)))
                    .collect::<String>()
            )
        })
        .collect();
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders>{border}</w:tblBorders></w:tblPr>{body}</w:tbl>{}",
        paragraph("", 120, 0)
    )
}
/// The document's bytes from Markdown.
pub(super) fn docx(markdown: &str) -> Result<Vec<u8>> {
    static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,3})\s+(.*)$").unwrap());
    static BULLET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-*+]\s+(.*)$").unwrap());
    static NUMBERED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*(\d+)[.)]\s+(.*)$").unwrap());
    if markdown.trim().is_empty() {
        return Err(Fault::invalid("the document needs some text"));
    }
    let normalized = markdown.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut blocks = String::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        if line.trim_start().starts_with('|') {
            let start = i;
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                i += 1;
            }
            blocks.push_str(&table(&lines[start..i]));
            continue;
        }
        if let Some(h) = HEADING.captures(line) {
            let size = [36, 30, 26][h[1].len() - 1];
            blocks.push_str(&paragraph(&runs(&h[2], true, size), 160, 0));
        } else if let Some(b) = BULLET.captures(line) {
            blocks.push_str(&paragraph(
                &runs(&format!("•\t{}", &b[1]), false, 0),
                60,
                560,
            ));
        } else if let Some(n) = NUMBERED.captures(line) {
            blocks.push_str(&paragraph(
                &runs(&format!("{}.\t{}", &n[1], &n[2]), false, 0),
                60,
                560,
            ));
        } else if !line.trim().is_empty() {
            blocks.push_str(&paragraph(&runs(line.trim(), false, 0), 120, 0));
        }
        i += 1;
    }
    zip(&[
        part(
            "[Content_Types].xml",
            format!(
                "{DECLARATION}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>"
            ),
        ),
        part(
            "_rels/.rels",
            relationships(&[("rId1", "officeDocument", "word/document.xml")]),
        ),
        part(
            "word/document.xml",
            format!(
                "{DECLARATION}<w:document xmlns:w=\"{NS_WORD}\" xmlns:r=\"{NS_REL}\"><w:body>{blocks}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
            ),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(bytes: &[u8], name: &str) -> String {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        std::io::read_to_string(archive.by_name(name).unwrap()).unwrap()
    }
    #[test]
    fn document_from_markdown() {
        let bytes = docx(
            "# Title\nSome **bold** and *it*\n- one\n2. two\n| a | b |\n|---|---|\n| 1 | 2 |\n",
        )
        .unwrap();
        let doc = read(&bytes, "word/document.xml");
        assert!(doc.contains(
            "<w:rPr><w:b/><w:sz w:val=\"36\"/></w:rPr><w:t xml:space=\"preserve\">Title</w:t>"
        ));
        assert!(doc.contains("<w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">bold</w:t>"));
        assert!(doc.contains("<w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">it</w:t>"));
        assert!(doc.contains("•\tone") && doc.contains("2.\ttwo"));
        assert_eq!(doc.matches("<w:tr>").count(), 2);
        assert!(docx("  ").is_err());
    }
}
