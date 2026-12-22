//! The presentation writer (.pptx), as Happy Bot writes it for every office
//! suite (reference `office_slides.py`).
//!
//! `pptx(slides)` takes `{"title","points","picture"}` slides where
//! `picture` is already a checked file's bytes: the first slide is a title
//! slide (its points are subtitle lines), the others a title with bullet
//! points. A picture (PNG, JPEG or GIF; `picture_kind`) sits beside the
//! points, or fills the slide under the title when there are none, scaled to
//! keep its proportions (`picture_box`). A PowerPoint file needs a master, a
//! layout and a theme even when every slide draws its own boxes, so this
//! writes the smallest set every supported suite opens, on a 16:9 page in
//! EMUs. Pure: returns the zip bytes for the caller to save.
use super::{
    super::api::{Fault, Result},
    files::{DECLARATION, NS_REL, relationships, text, zip},
};

const WIDTH: i64 = 12_192_000;
const HEIGHT: i64 = 6_858_000;
const EMU_PER_POINT: i64 = 12_700;
pub(super) const POINTS_BESIDE_PICTURE: [i64; 4] = [54, 126, 420, 360];
const PICTURE_BESIDE_POINTS: [i64; 4] = [500, 126, 406, 360];
const PICTURE_ALONE: [i64; 4] = [54, 126, 852, 360];
const MAX_SLIDES: usize = 200;
const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const TREE_START: &str = "<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>";
const TREE_END: &str = "</p:spTree></p:cSld>";
const COLOURS: [(&str, &str); 12] = [
    ("dk1", "000000"),
    ("lt1", "FFFFFF"),
    ("dk2", "1F2937"),
    ("lt2", "E5E7EB"),
    ("accent1", "2563EB"),
    ("accent2", "16A34A"),
    ("accent3", "EA580C"),
    ("accent4", "9333EA"),
    ("accent5", "0891B2"),
    ("accent6", "DB2777"),
    ("hlink", "2563EB"),
    ("folHlink", "7C3AED"),
];

pub(super) struct Slide {
    pub title: String,
    pub points: Vec<String>,
    pub picture: Option<Vec<u8>>,
}
fn root() -> String {
    format!("xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_REL}\" xmlns:p=\"{NS_P}\"")
}
fn theme() -> String {
    let fills = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>".repeat(3);
    let lines =
        "<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>".repeat(3);
    let colours: String = COLOURS
        .iter()
        .map(|(n, v)| format!("<a:{n}><a:srgbClr val=\"{v}\"/></a:{n}>"))
        .collect();
    format!(
        "{DECLARATION}<a:theme xmlns:a=\"{NS_A}\" name=\"Happy Bot\"><a:themeElements><a:clrScheme name=\"Happy Bot\">{colours}</a:clrScheme><a:fontScheme name=\"Happy Bot\"><a:majorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Happy Bot\"><a:fillStyleLst>{fills}</a:fillStyleLst><a:lnStyleLst>{lines}</a:lnStyleLst><a:effectStyleLst>{}</a:effectStyleLst><a:bgFillStyleLst>{fills}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>",
        "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3)
    )
}
fn quote(value: &str) -> String {
    format!("\"{}\"", text(value).replace('"', "&quot;"))
}
#[allow(clippy::too_many_arguments)]
fn text_box(
    id: u32,
    name: &str,
    rect: [i64; 4],
    paragraphs: &[String],
    size: u32,
    bold: bool,
    bullets: bool,
    placeholder: &str,
) -> String {
    let [x, y, cx, cy] = rect;
    let mut body: String = paragraphs
        .iter()
        .map(|line| {
            format!(
                "<a:p>{}<a:r><a:rPr lang=\"en-US\" sz=\"{size}\" b=\"{}\" dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>",
                if bullets { "<a:pPr marL=\"342900\" indent=\"-342900\"><a:buChar char=\"•\"/></a:pPr>" } else { "" },
                u8::from(bold),
                text(line)
            )
        })
        .collect();
    if body.is_empty() {
        body = "<a:p/>".into();
    }
    let shape = if placeholder.is_empty() {
        "<p:cNvSpPr txBox=\"1\"/><p:nvPr/>".to_owned()
    } else {
        format!(
            "<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"{placeholder}\"/></p:nvPr>"
        )
    };
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name={}/>{shape}</p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"square\"><a:normAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>",
        quote(name)
    )
}
/// "png", "jpeg" or "gif" from the first bytes, else "".
pub(super) fn picture_kind(data: &[u8]) -> &'static str {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if data.starts_with(b"\xff\xd8") {
        "jpeg"
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        "gif"
    } else {
        ""
    }
}
pub(super) fn picture_size(data: &[u8]) -> (i64, i64) {
    let be = |a: usize| i64::from(u16::from_be_bytes([data[a], data[a + 1]]));
    match picture_kind(data) {
        "png" if data.len() >= 24 => (
            i64::from(u32::from_be_bytes(data[16..20].try_into().unwrap())),
            i64::from(u32::from_be_bytes(data[20..24].try_into().unwrap())),
        ),
        "gif" if data.len() >= 10 => (
            i64::from(u16::from_le_bytes([data[6], data[7]])),
            i64::from(u16::from_le_bytes([data[8], data[9]])),
        ),
        "jpeg" => {
            let mut i = 2;
            while i + 9 < data.len() {
                if data[i] != 0xff {
                    i += 1;
                    continue;
                }
                let marker = data[i + 1];
                if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                    return (be(i + 7), be(i + 5));
                }
                i += 2 + be(i + 2) as usize;
            }
            (0, 0)
        }
        _ => (0, 0),
    }
}
/// Where the picture goes, in points: the largest box of its proportions.
pub(super) fn picture_box(size: (i64, i64), beside_points: bool) -> [i64; 4] {
    let [x, y, w, h] = if beside_points {
        PICTURE_BESIDE_POINTS
    } else {
        PICTURE_ALONE
    };
    if size.0 <= 0 || size.1 <= 0 {
        return [x, y, w, h];
    }
    let scale = (w as f64 / size.0 as f64).min(h as f64 / size.1 as f64);
    let shown = (
        (size.0 as f64 * scale).round() as i64,
        (size.1 as f64 * scale).round() as i64,
    );
    [
        x + (w - shown.0).div_euclid(2),
        y + (h - shown.1).div_euclid(2),
        shown.0,
        shown.1,
    ]
}
fn emu(b: [i64; 4]) -> [i64; 4] {
    b.map(|v| v * EMU_PER_POINT)
}
fn picture(id: u32, b: [i64; 4]) -> String {
    let [x, y, cx, cy] = emu(b);
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId2\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
    )
}
fn slide_xml(number: usize, s: &Slide) -> String {
    let margin = 685_800;
    let title = std::slice::from_ref(&s.title);
    let shapes = if let Some(data) = &s.picture {
        let mut out = text_box(
            2,
            "Title",
            [margin, 365_000, WIDTH - 2 * margin, 1_100_000],
            title,
            3600,
            true,
            false,
            if number == 1 { "ctrTitle" } else { "title" },
        );
        if !s.points.is_empty() {
            out += &text_box(
                3,
                "Content",
                emu(POINTS_BESIDE_PICTURE),
                &s.points,
                2400,
                false,
                number != 1,
                "",
            );
        }
        out + &picture(4, picture_box(picture_size(data), !s.points.is_empty()))
    } else if number == 1 {
        text_box(
            2,
            "Title",
            [margin, 2_130_000, WIDTH - 2 * margin, 1_470_000],
            title,
            4400,
            true,
            false,
            "ctrTitle",
        ) + &text_box(
            3,
            "Subtitle",
            [margin, 3_700_000, WIDTH - 2 * margin, 1_500_000],
            &s.points,
            2400,
            false,
            false,
            "",
        )
    } else {
        text_box(
            2,
            "Title",
            [margin, 365_000, WIDTH - 2 * margin, 1_100_000],
            title,
            3600,
            true,
            false,
            "title",
        ) + &text_box(
            3,
            "Content",
            [margin, 1_600_000, WIDTH - 2 * margin, HEIGHT - 2_100_000],
            &s.points,
            2400,
            false,
            true,
            "",
        )
    };
    format!(
        "{DECLARATION}<p:sld {}>{TREE_START}{shapes}{TREE_END}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
        root()
    )
}
/// The presentation's bytes.
pub(super) fn pptx(slides: &[Slide]) -> Result<Vec<u8>> {
    if slides.is_empty() {
        return Err(Fault::invalid(
            "slides must be a list of {\"title\", \"points\": [...]}",
        ));
    }
    if slides.len() > MAX_SLIDES {
        return Err(Fault::invalid(format!("at most {MAX_SLIDES} slides")));
    }
    let mut kinds: Vec<&str> = vec![];
    for s in slides {
        if let Some(data) = &s.picture {
            let kind = picture_kind(data);
            if kind.is_empty() {
                return Err(Fault::invalid("slide pictures must be PNG, JPEG or GIF"));
            }
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
    }
    kinds.sort();
    let count = slides.len();
    let defaults: String = kinds
        .iter()
        .map(|k| format!("<Default Extension=\"{k}\" ContentType=\"image/{k}\"/>"))
        .collect();
    let overrides: String = (1..=count)
        .map(|n| format!("<Override PartName=\"/ppt/slides/slide{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"))
        .collect();
    let ids: String = (1..=count)
        .map(|n| format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 255 + n, n + 2))
        .collect();
    let slide_targets: Vec<(String, String)> = (1..=count)
        .map(|n| (format!("rId{}", n + 2), format!("slides/slide{n}.xml")))
        .collect();
    let mut links: Vec<(&str, &str, &str)> = vec![
        ("rId1", "slideMaster", "slideMasters/slideMaster1.xml"),
        ("rId2", "theme", "theme/theme1.xml"),
    ];
    links.extend(
        slide_targets
            .iter()
            .map(|(id, t)| (id.as_str(), "slide", t.as_str())),
    );
    let r = root();
    let mut parts: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), format!("{DECLARATION}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>{defaults}<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>{overrides}</Types>").into_bytes()),
        ("_rels/.rels".into(), relationships(&[("rId1", "officeDocument", "ppt/presentation.xml")]).into_bytes()),
        ("ppt/presentation.xml".into(), format!("{DECLARATION}<p:presentation {r}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx=\"{WIDTH}\" cy=\"{HEIGHT}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>").into_bytes()),
        ("ppt/_rels/presentation.xml.rels".into(), relationships(&links).into_bytes()),
        ("ppt/slideMasters/slideMaster1.xml".into(), format!("{DECLARATION}<p:sldMaster {r}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>{}{TREE_END}<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst></p:sldMaster>", TREE_START.trim_start_matches("<p:cSld>")).into_bytes()),
        ("ppt/slideMasters/_rels/slideMaster1.xml.rels".into(), relationships(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), ("rId2", "theme", "../theme/theme1.xml")]).into_bytes()),
        ("ppt/slideLayouts/slideLayout1.xml".into(), format!("{DECLARATION}<p:sldLayout {r} type=\"blank\" preserve=\"1\">{}{TREE_END}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>", TREE_START.replace("<p:cSld>", "<p:cSld name=\"Blank\">")).into_bytes()),
        ("ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(), relationships(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]).into_bytes()),
        ("ppt/theme/theme1.xml".into(), theme().into_bytes()),
    ];
    for (i, s) in slides.iter().enumerate() {
        let n = i + 1;
        parts.push((
            format!("ppt/slides/slide{n}.xml"),
            slide_xml(n, s).into_bytes(),
        ));
        let mut links = vec![("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml")];
        let media;
        if let Some(data) = &s.picture {
            let kind = picture_kind(data);
            media = format!("../media/image{n}.{kind}");
            parts.push((format!("ppt/media/image{n}.{kind}"), data.clone()));
            links.push(("rId2", "image", media.as_str()));
        }
        parts.push((
            format!("ppt/slides/_rels/slide{n}.xml.rels"),
            relationships(&links).into_bytes(),
        ));
    }
    zip(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slides_with_a_picture() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&200u32.to_be_bytes());
        png.extend_from_slice(&100u32.to_be_bytes());
        assert_eq!(picture_size(&png), (200, 100));
        assert_eq!(picture_box((200, 100), true), [500, 126 + 78, 406, 203]);
        let bytes = pptx(&[
            Slide {
                title: "Trip".into(),
                points: vec!["July".into()],
                picture: None,
            },
            Slide {
                title: "Beach".into(),
                points: vec![],
                picture: Some(png),
            },
        ])
        .unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert!(archive.by_name("ppt/media/image2.png").is_ok());
        let s1 =
            std::io::read_to_string(archive.by_name("ppt/slides/slide1.xml").unwrap()).unwrap();
        assert!(s1.contains("type=\"ctrTitle\"") && s1.contains("<a:t>July</a:t>"));
        let rels =
            std::io::read_to_string(archive.by_name("ppt/slides/_rels/slide2.xml.rels").unwrap())
                .unwrap();
        assert!(rels.contains("../media/image2.png"));
        assert!(
            pptx(&[Slide {
                title: "x".into(),
                points: vec![],
                picture: Some(b"nope".to_vec())
            }])
            .is_err()
        );
    }
}
