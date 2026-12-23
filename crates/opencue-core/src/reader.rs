//! Turning a shared file into text a model can read: plain text and code, JSON, CSV, Jupyter
//! notebooks, PDF, Word, Excel and PowerPoint. Everything happens on this computer, from the bytes
//! of the file; nothing in it is run (macros, formulas and scripts are only read).

use std::io::{Cursor, Read};

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use serde_json::Value;

/// The most text kept from one file.
const MAX_CHARS: usize = 2_000_000;
/// The most a part of an Office file may take once unpacked.
const MAX_PART: u64 = 64 * 1024 * 1024;

fn ext(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, e)) => e.to_ascii_lowercase(),
        None => String::new(),
    }
}

/// Whether [`text_of`] has to work to get the text out (so it is worth keeping).
pub fn is_document(name: &str) -> bool {
    matches!(
        ext(name).as_str(),
        "pdf"
            | "docx"
            | "docm"
            | "xlsx"
            | "xlsm"
            | "xlsb"
            | "xls"
            | "ods"
            | "pptx"
            | "pptm"
            | "ipynb"
    )
}

/// The text of a file, or why it can't be read.
pub fn text_of(name: &str, bytes: &[u8]) -> anyhow::Result<String> {
    let text = match ext(name).as_str() {
        "pdf" => pdf(bytes)?,
        "docx" | "docm" => docx(bytes)?,
        "pptx" | "pptm" => pptx(bytes)?,
        "xlsx" | "xlsm" | "xlsb" | "xls" | "ods" => sheets(bytes)?,
        "ipynb" => notebook(bytes)?,
        "doc" | "ppt" => {
            anyhow::bail!(
                "this is the old Office format: save it as .docx or .pptx and share it again"
            )
        }
        "zip" => listing(bytes)?,
        _ => plain(bytes)
            .ok_or_else(|| anyhow::anyhow!("this kind of file has no text that can be read"))?,
    };
    Ok(if text.chars().count() > MAX_CHARS {
        text.chars().take(MAX_CHARS).collect()
    } else {
        text
    })
}

/// Text in the encodings people actually have: UTF-8, UTF-16 with its mark, and Latin-1.
fn plain(bytes: &[u8]) -> Option<String> {
    let wide = |le: bool| {
        let units = bytes[2..].as_chunks::<2>().0.iter().map(|c| {
            if le {
                u16::from_le_bytes(*c)
            } else {
                u16::from_be_bytes(*c)
            }
        });
        char::decode_utf16(units)
            .map(|c| c.unwrap_or('\u{fffd}'))
            .collect::<String>()
    };
    match bytes {
        [0xff, 0xfe, ..] => return Some(wide(true)),
        [0xfe, 0xff, ..] => return Some(wide(false)),
        [0xef, 0xbb, 0xbf, rest @ ..] => return Some(String::from_utf8_lossy(rest).into_owned()),
        _ => {}
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (!s.contains('\0')).then(|| s.to_string());
    }
    let odd = bytes
        .iter()
        .filter(|b| **b < 9 || (14..32).contains(*b))
        .count();
    (odd == 0).then(|| bytes.iter().map(|b| *b as char).collect())
}

// ---------- PDF ----------

fn pdf(bytes: &[u8]) -> anyhow::Result<String> {
    // The library panics on some broken files.
    let pages = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem_by_pages(bytes))
        .map_err(|_| anyhow::anyhow!("this PDF is damaged or uses something that can't be read"))?
        .map_err(|e| {
            let e = e.to_string();
            if e.to_lowercase().contains("crypt") || e.to_lowercase().contains("password") {
                anyhow::anyhow!("this PDF is protected with a password")
            } else {
                anyhow::anyhow!("this PDF can't be read: {e}")
            }
        })?;
    let blank = regex::Regex::new(r"\n\s*\n\s*\n+").expect("regex");
    let mut out = String::new();
    let mut any = false;
    for (i, page) in pages.iter().enumerate() {
        let page = page.replace('\0', "");
        let page = page
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
        let page = blank.replace_all(page.trim(), "\n\n");
        any |= !page.is_empty();
        out.push_str(&format!("[page {}]\n{page}\n\n", i + 1));
        if out.len() > MAX_CHARS * 2 {
            break;
        }
    }
    anyhow::ensure!(
        any,
        "this PDF has {} pages but no text: they are probably scanned pictures. Ask for a version with text, or for a picture of the page that matters",
        pages.len()
    );
    Ok(out.trim_end().to_string())
}

// ---------- Office files ----------

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

fn open(bytes: &[u8]) -> anyhow::Result<Zip<'_>> {
    zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| anyhow::anyhow!("this file is damaged, or protected with a password"))
}

fn part(zip: &mut Zip, name: &str) -> anyhow::Result<String> {
    let file = zip
        .by_name(name)
        .map_err(|_| anyhow::anyhow!("this file is missing a part of its contents"))?;
    let mut out = Vec::new();
    file.take(MAX_PART).read_to_end(&mut out)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn attr(e: &BytesStart, local: &str) -> Option<String> {
    e.attributes()
        .with_checks(false)
        .flatten()
        .find_map(|a| (a.key.local_name().as_ref() == local).then(|| a.value.into_owned()))
}

/// The paragraphs of a Word or PowerPoint part, with headings, lists and tables marked the way
/// Markdown does.
fn paragraphs(xml: &str) -> anyhow::Result<String> {
    let mut r = Reader::from_str(xml);
    let mut out = String::new();
    let mut line = String::new();
    let mut lead = String::new();
    let mut in_text = false;
    let mut cells = 0usize; // depth of table cells
    loop {
        match r.read_event() {
            Err(e) => anyhow::bail!("this file is damaged: {e}"),
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                "t" => in_text = true,
                "tc" => cells += 1,
                "tr" => out.push_str("| "),
                "p" if cells == 0 => {
                    line.clear();
                    lead.clear();
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                "tab" => line.push('\t'),
                "br" | "cr" => line.push('\n'),
                "numPr" | "buChar" | "buAutoNum" if lead.is_empty() => lead = "- ".into(),
                "pStyle" => {
                    let style = attr(&e, "val").unwrap_or_default();
                    let level = style.chars().last().and_then(|c| c.to_digit(10));
                    let low = style.to_lowercase();
                    if low == "title" || low.starts_with("tit") && level.is_none() {
                        lead = "# ".into();
                    } else if ["heading", "tulo", "titre", "berschrift"]
                        .iter()
                        .any(|h| low.contains(h))
                    {
                        lead = format!("{} ", "#".repeat(level.unwrap_or(1).clamp(1, 6) as usize));
                    } else if low.contains("list") {
                        lead = "- ".into();
                    }
                }
                _ => {}
            },
            Ok(Event::Text(t)) if in_text => line.push_str(&t),
            Ok(Event::GeneralRef(g)) if in_text => {
                if let Ok(Some(c)) = g.resolve_char_ref() {
                    line.push(c);
                } else if let Some(s) = quick_xml::escape::resolve_predefined_entity(&g) {
                    line.push_str(s);
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                "t" => in_text = false,
                // Word writes list marks inside the paragraph's own properties.
                "numPr" if lead.is_empty() => lead = "- ".into(),
                "p" if cells == 0 => {
                    let t = line.trim_end();
                    if !t.trim().is_empty() {
                        out.push_str(&lead);
                        out.push_str(t);
                        out.push('\n');
                    } else if !out.is_empty() && !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    line.clear();
                }
                "p" => line.push(' '),
                "tc" => {
                    cells = cells.saturating_sub(1);
                    if cells == 0 {
                        out.push_str(&line.split_whitespace().collect::<Vec<_>>().join(" "));
                        out.push_str(" | ");
                        line.clear();
                    }
                }
                "tr" => {
                    out.truncate(out.trim_end().len());
                    out.push('\n');
                }
                _ => {}
            },
            _ => {}
        }
        if out.len() > MAX_CHARS * 2 {
            break;
        }
    }
    Ok(out.trim().to_string())
}

fn docx(bytes: &[u8]) -> anyhow::Result<String> {
    let mut zip = open(bytes)?;
    let mut out = paragraphs(&part(&mut zip, "word/document.xml")?)?;
    for (name, title) in [
        ("word/footnotes.xml", "Footnotes"),
        ("word/comments.xml", "Comments"),
    ] {
        if let Ok(xml) = part(&mut zip, name) {
            let t = paragraphs(&xml)?;
            if !t.is_empty() {
                out.push_str(&format!("\n\n[{title}]\n{t}"));
            }
        }
    }
    anyhow::ensure!(
        !out.trim().is_empty(),
        "this document has no text (it may be made of pictures)"
    );
    Ok(out)
}

fn pptx(bytes: &[u8]) -> anyhow::Result<String> {
    let mut zip = open(bytes)?;
    let number = |n: &str| {
        n.strip_prefix("ppt/slides/slide")?
            .strip_suffix(".xml")?
            .parse::<u32>()
            .ok()
    };
    let mut slides: Vec<u32> = zip
        .file_names()
        .flatten()
        .filter_map(|n| number(&n))
        .collect();
    slides.sort_unstable();
    anyhow::ensure!(!slides.is_empty(), "this presentation has no slides");
    let notes = regex::Regex::new(r#"Target="[^"]*?(notesSlides/notesSlide\d+\.xml)""#)?;
    let mut out = String::new();
    for (i, n) in slides.iter().enumerate() {
        let text = paragraphs(&part(&mut zip, &format!("ppt/slides/slide{n}.xml"))?)?;
        out.push_str(&format!("[slide {}]\n{text}\n", i + 1));
        let rels =
            part(&mut zip, &format!("ppt/slides/_rels/slide{n}.xml.rels")).unwrap_or_default();
        if let Some(target) = notes.captures(&rels).map(|c| format!("ppt/{}", &c[1])) {
            let t = part(&mut zip, &target)
                .and_then(|x| paragraphs(&x))
                .unwrap_or_default();
            // The notes page repeats the slide number on its own line.
            let t = t
                .lines()
                .filter(|l| l.trim().parse::<u32>().is_err())
                .collect::<Vec<_>>()
                .join("\n");
            if !t.trim().is_empty() {
                out.push_str(&format!("[notes]\n{}\n", t.trim()));
            }
        }
        out.push('\n');
    }
    Ok(out.trim_end().to_string())
}

fn sheets(bytes: &[u8]) -> anyhow::Result<String> {
    use calamine::{open_workbook_auto_from_rs, Data, Reader as _};
    // Broken files make the library panic now and then.
    std::panic::catch_unwind(|| {
        let mut book = open_workbook_auto_from_rs(Cursor::new(bytes))
            .map_err(|e| anyhow::anyhow!("this spreadsheet can't be read: {e}"))?;
        let mut out = String::new();
        for name in book.sheet_names() {
            let Ok(range) = book.worksheet_range(&name) else {
                continue;
            };
            let (rows, cols) = range.get_size();
            out.push_str(&format!("[sheet {name}: {rows} rows, {cols} columns]\n"));
            for row in range.rows() {
                let line = row
                    .iter()
                    .map(|c| match c {
                        Data::Empty => String::new(),
                        Data::DateTime(d) if d.is_datetime() => d
                            .as_datetime()
                            .map(|d| {
                                d.format("%Y-%m-%d %H:%M:%S")
                                    .to_string()
                                    .trim_end_matches(" 00:00:00")
                                    .to_string()
                            })
                            .unwrap_or_else(|| c.to_string()),
                        other => other.to_string().replace(['\t', '\n', '\r'], " "),
                    })
                    .collect::<Vec<_>>()
                    .join("\t");
                out.push_str(line.trim_end());
                out.push('\n');
                if out.len() > MAX_CHARS * 2 {
                    return Ok(out);
                }
            }
            out.push('\n');
        }
        anyhow::ensure!(!out.is_empty(), "this spreadsheet has no sheets with data");
        Ok(out.trim_end().to_string())
    })
    .map_err(|_| anyhow::anyhow!("this spreadsheet is damaged"))?
}

fn listing(bytes: &[u8]) -> anyhow::Result<String> {
    let zip = open(bytes)?;
    let mut names: Vec<_> = zip.file_names().flatten().collect();
    names.sort_unstable();
    Ok(format!(
        "[a ZIP with {} files; share the ones that matter on their own to read them]\n{}",
        names.len(),
        names.into_iter().take(500).collect::<Vec<_>>().join("\n")
    ))
}

// ---------- notebooks ----------

/// A notebook as its cells: what each one says and, for code, the text it printed.
fn notebook(bytes: &[u8]) -> anyhow::Result<String> {
    let v: Value = serde_json::from_slice(bytes)
        .map_err(|e| anyhow::anyhow!("this notebook is damaged: {e}"))?;
    let joined = |v: &Value| match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect::<String>(),
        Value::String(s) => s.clone(),
        _ => String::new(),
    };
    let cells = v["cells"]
        .as_array()
        .or_else(|| v.pointer("/worksheets/0/cells").and_then(Value::as_array))
        .ok_or_else(|| anyhow::anyhow!("this notebook has no cells"))?;
    let colors = regex::Regex::new("\u{1b}\\[[0-9;]*m").expect("regex");
    let mut out = String::new();
    for (i, c) in cells.iter().enumerate() {
        let source = joined(if c["source"].is_null() {
            &c["input"]
        } else {
            &c["source"]
        });
        out.push_str(&format!(
            "[cell {}, {}]\n{}\n",
            i + 1,
            c["cell_type"].as_str().unwrap_or("code"),
            source.trim_end()
        ));
        for o in c["outputs"].as_array().into_iter().flatten() {
            let mut text = joined(&o["text"]);
            if text.is_empty() {
                text = joined(&o["data"]["text/plain"]);
            }
            if text.is_empty() && o["ename"].is_string() {
                text = format!(
                    "{}: {}\n{}",
                    o["ename"].as_str().unwrap_or_default(),
                    o["evalue"].as_str().unwrap_or_default(),
                    colors.replace_all(
                        &o["traceback"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n"),
                        ""
                    )
                );
            }
            let picture = o["data"]
                .as_object()
                .is_some_and(|d| d.keys().any(|k| k.starts_with("image/")));
            if !text.trim().is_empty() {
                let long = text.chars().count() > 8_000;
                let text: String = text.chars().take(8_000).collect();
                out.push_str(&format!(
                    "[output]\n{}{}\n",
                    text.trim_end(),
                    if long { "\n…" } else { "" }
                ));
            }
            if picture {
                out.push_str("[output: a picture]\n");
            }
        }
        out.push('\n');
    }
    Ok(out.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        // Compressed, like the files Office itself writes.
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, text) in parts {
            w.start_file(*name, o).unwrap();
            w.write_all(text.as_bytes()).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_word_with_headings_lists_and_tables() {
        let xml = r#"<w:document xmlns:w="w"><w:body>
<w:p><w:pPr><w:pStyle w:val="Ttulo1"/></w:pPr><w:r><w:t>Informe &amp; más</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Hola </w:t></w:r><w:r><w:t>mundo</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>uno</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:t>fin</w:t></w:r></w:p></w:body></w:document>"#;
        let t = text_of("Informe.DOCX", &zipped(&[("word/document.xml", xml)])).unwrap();
        assert_eq!(t, "# Informe & más\nHola mundo\n- uno\n| A | B |\nfin");
    }

    #[test]
    fn reads_slides_in_order_with_their_notes() {
        let slide = |t: &str| {
            format!(
                r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:sld>"#
            )
        };
        let bytes = zipped(&[
            ("ppt/slides/slide10.xml", &slide("diez")),
            ("ppt/slides/slide2.xml", &slide("dos")),
            (
                "ppt/slides/_rels/slide2.xml.rels",
                r#"<Relationships><Relationship Target="../notesSlides/notesSlide1.xml"/></Relationships>"#,
            ),
            ("ppt/notesSlides/notesSlide1.xml", &slide("decir esto")),
        ]);
        assert_eq!(
            text_of("a.pptx", &bytes).unwrap(),
            "[slide 1]\ndos\n[notes]\ndecir esto\n\n[slide 2]\ndiez"
        );
    }

    #[test]
    fn reads_what_opencue_itself_writes() {
        let table = r#"{"sheets":[{"name":"Ventas","rows":[["Item","Cant"],["Lápiz",3]]}]}"#;
        let t = text_of(
            "v.xlsx",
            &crate::office::xlsx(&crate::office::parse_sheets(table).unwrap()).unwrap(),
        )
        .unwrap();
        assert!(t.contains("[sheet Ventas: 2 rows, 2 columns]"), "{t}");
        assert!(t.contains("Item\tCant\nLápiz\t3"), "{t}");
        let t = text_of(
            "d.pdf",
            &crate::office::pdf("# Hello\n\nA paragraph.", "Title").unwrap(),
        )
        .unwrap();
        assert!(t.starts_with("[page 1]"), "{t}");
        assert!(t.contains("Hello") && t.contains("A paragraph."), "{t}");
    }

    #[test]
    fn reads_notebooks_with_their_outputs() {
        let nb = r##"{"cells":[{"cell_type":"markdown","source":["# T\n","x"]},
          {"cell_type":"code","source":"print(1)","outputs":[{"output_type":"stream","text":["1\n"]},
          {"output_type":"display_data","data":{"image/png":"AAAA"}},
          {"output_type":"error","ename":"KeyError","evalue":"'a'","traceback":["\u001b[0;31mKeyError\u001b[0m"]}]}]}"##;
        let t = text_of("n.ipynb", nb.as_bytes()).unwrap();
        assert!(t.contains("[cell 1, markdown]\n# T\nx"));
        assert!(t.contains("[cell 2, code]\nprint(1)\n[output]\n1\n[output: a picture]"));
        assert!(t.contains("KeyError: 'a'\nKeyError"));
        assert!(!t.contains("AAAA"));
    }

    #[test]
    fn reads_plain_text_in_any_usual_encoding_and_refuses_binaries() {
        assert_eq!(text_of("a.csv", "ñ,1".as_bytes()).unwrap(), "ñ,1");
        assert_eq!(text_of("a.txt", b"\xff\xfeh\0i\0").unwrap(), "hi");
        assert_eq!(text_of("a.txt", b"a\xf1o").unwrap(), "año");
        assert_eq!(text_of("Makefile", b"all:").unwrap(), "all:");
        assert!(text_of("a.bin", b"\x00\x01\x02").is_err());
        for broken in ["a.pdf", "a.docx", "a.xlsx", "a.pptx", "a.ipynb"] {
            assert!(text_of(broken, b"not one").is_err(), "{broken}");
        }
        assert!(text_of("old.doc", b"x")
            .unwrap_err()
            .to_string()
            .contains(".docx"));
    }
}
