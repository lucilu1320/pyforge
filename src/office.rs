//! Reading office files. Stoke shows them and does not change them.
//!
//! An Excel workbook is a zip of XML, and one can be built to cost far more
//! time and memory to read than its size suggests. So a workbook is never
//! read in the window's own process. Stoke starts a second copy of itself as
//! a helper (`src/book.rs`), which reads the file here, writes what it found
//! to its output and ends. If the helper runs too long or grows too large it
//! is stopped, and the window carries on either way.

use std::io::{Read, Seek};
use std::path::Path;

use calamine::{DataRef, ExcelDateTime, Reader, SheetType, SheetVisible, Xlsx};

use crate::table::{MAX_CELL, MAX_COLUMNS};

/// No more sheets of a workbook than this are read.
pub const MAX_SHEETS: usize = 50;
/// No more rows of a sheet than this are read.
pub const MAX_ROWS: usize = 200_000;
/// A sheet's rows are read until they come to this much text.
pub const MAX_SHEET_BYTES: usize = 24 * 1024 * 1024;
/// And all the sheets of a workbook together until they come to this much.
pub const MAX_BOOK_BYTES: usize = 64 * 1024 * 1024;

/// No more characters of a sheet's name than this are kept.
pub const MAX_NAME: usize = 100;

/// One sheet of a workbook, as comma-separated text.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Sheet {
    pub name: String,
    /// Whether the workbook keeps the sheet out of sight.
    pub hidden: bool,
    /// Whether rows, columns or sheets were left out to stay within limits.
    pub cut: bool,
    pub csv: String,
}

/// Whether a file with this name is opened as a workbook.
pub fn is_workbook(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ending)| matches!(ending.to_lowercase().as_str(), "xlsx" | "xlsm"))
}

/// What is said of a file that turns out not to be a readable workbook.
fn unreadable() -> String {
    "This file is not an Excel workbook that Stoke can read.".to_string()
}

/// Reads a workbook's sheets. Only the helper process calls this.
pub fn read_workbook(path: &Path) -> Result<Vec<Sheet>, String> {
    read_within(path, MAX_SHEET_BYTES, MAX_BOOK_BYTES)
}

/// Reads a workbook's sheets, each to at most `sheet_bytes` of text and all
/// of them together to at most `total_bytes`.
pub fn read_within(
    path: &Path,
    sheet_bytes: usize,
    total_bytes: usize,
) -> Result<Vec<Sheet>, String> {
    let file =
        std::fs::File::open(path).map_err(|e| format!("The file could not be opened: {e}."))?;
    let mut book: Xlsx<_> = Xlsx::new(std::io::BufReader::new(file)).map_err(|_| unreadable())?;
    let listed = book.sheets_metadata().to_vec();
    let mut sheets: Vec<Sheet> = Vec::new();
    let mut left = total_bytes;
    // Only worksheets hold cells. A chart on a sheet of its own does not.
    for about in listed.iter().filter(|s| s.typ == SheetType::WorkSheet) {
        if sheets.len() == MAX_SHEETS {
            if let Some(last) = sheets.last_mut() {
                last.cut = true;
            }
            break;
        }
        let (csv, cut) = sheet_text(&mut book, &about.name, sheet_bytes.min(left))?;
        left -= csv.len();
        sheets.push(Sheet {
            name: tidy_name(&about.name),
            hidden: about.visible != SheetVisible::Visible,
            cut,
            csv,
        });
    }
    Ok(sheets)
}

/// A sheet's name as it is shown on its tab: on one line, and no longer than
/// a tab can hold. A file can give a sheet a name of any length, and laying
/// out a very long one costs the window dearly, every frame.
fn tidy_name(name: &str) -> String {
    let mut shown: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_NAME + 1)
        .collect();
    if shown.chars().count() > MAX_NAME {
        shown = shown.chars().take(MAX_NAME - 1).collect();
        shown.push('…');
    }
    shown
}

/// Writes one row, unless that would take the text past `budget`. Returns
/// whether it fitted. `kept` is how much of the text is rows that did.
fn put(
    out: &mut csv::Writer<Vec<u8>>,
    row: &[String],
    budget: usize,
    kept: &mut usize,
) -> Result<bool, String> {
    // A row with nothing in it is written as one empty cell, so that it is
    // still a row and the rows after it keep their numbers.
    let written = if row.is_empty() {
        out.write_record([""])
    } else {
        out.write_record(row)
    };
    written.map_err(|_| unreadable())?;
    out.flush().map_err(|_| unreadable())?;
    if out.get_ref().len() > budget {
        return Ok(false);
    }
    *kept = out.get_ref().len();
    Ok(true)
}

/// One sheet as comma-separated text of at most `budget` bytes, and whether
/// any of the sheet was left out.
///
/// The cells are taken one at a time, in the order the file gives them, and
/// never laid out as a whole sheet: two cells a million rows apart would
/// make that sheet seventeen thousand million cells large.
fn sheet_text<RS: Read + Seek>(
    book: &mut Xlsx<RS>,
    name: &str,
    budget: usize,
) -> Result<(String, bool), String> {
    let mut cells = book
        .worksheet_cells_reader(name)
        .map_err(|_| unreadable())?;
    let mut out = csv::WriterBuilder::new()
        .flexible(true)
        .from_writer(Vec::new());
    let mut kept = 0;
    let mut cut = false;
    let mut row: Vec<String> = Vec::new();
    let mut at: u32 = 0;
    let mut seen = false;
    'cells: loop {
        let cell = match cells.next_cell() {
            Ok(Some(cell)) => cell,
            Ok(None) => break,
            Err(_) => return Err(unreadable()),
        };
        let (r, c) = cell.get_position();
        if r as usize >= MAX_ROWS {
            cut = true;
            break;
        }
        let text = shown(cell.get_value());
        // A cell out of order, or with nothing to show, changes nothing.
        if r < at || text.is_empty() {
            continue;
        }
        // A new row: write the one gathered, and the empty ones before this.
        while at < r {
            if !put(&mut out, &row, budget, &mut kept)? {
                cut = true;
                row.clear();
                break 'cells;
            }
            row.clear();
            at += 1;
        }
        seen = true;
        let c = c as usize;
        if c >= MAX_COLUMNS {
            cut = true;
            continue;
        }
        if row.len() <= c {
            row.resize(c + 1, String::new());
        }
        row[c] = text;
    }
    if seen && !row.is_empty() && !put(&mut out, &row, budget, &mut kept)? {
        cut = true;
    }
    let mut text = out.into_inner().map_err(|_| unreadable())?;
    // Only whole rows that fitted are handed on.
    text.truncate(kept);
    Ok((String::from_utf8(text).map_err(|_| unreadable())?, cut))
}

/// A cell's value as a spreadsheet shows it.
fn shown(value: &DataRef<'_>) -> String {
    let text = match value {
        DataRef::Int(n) => n.to_string(),
        DataRef::Float(n) => number(*n),
        DataRef::String(s) => s.clone(),
        DataRef::SharedString(s) => (*s).to_string(),
        DataRef::Bool(true) => "TRUE".to_string(),
        DataRef::Bool(false) => "FALSE".to_string(),
        DataRef::DateTime(when) => date(when),
        DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => s.clone(),
        DataRef::Error(error) => error.to_string(),
        DataRef::Empty => String::new(),
    };
    if text.chars().count() <= MAX_CELL {
        return text;
    }
    let mut short: String = text.chars().take(MAX_CELL - 1).collect();
    short.push('…');
    short
}

/// A number without a needless decimal point: 12, not 12.0.
fn number(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// A date, a time of day, both, or a length of time, whichever the cell is.
fn date(when: &ExcelDateTime) -> String {
    let days = when.as_f64();
    if when.is_duration() {
        let seconds = (days * 86_400.0).round() as i64;
        return format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        );
    }
    let (year, month, day, hour, minute, second, _) = when.to_ymd_hms_milli();
    let clock = format!("{hour:02}:{minute:02}:{second:02}");
    if (0.0..1.0).contains(&days) {
        clock
    } else if (hour, minute, second) == (0, 0, 0) {
        format!("{year:04}-{month:02}-{day:02}")
    } else {
        format!("{year:04}-{month:02}-{day:02} {clock}")
    }
}

/// The first line of what the helper writes, so that anything else is known
/// for what it is.
const OPENING: &str = "STOKE-BOOK 1\n";
/// The last line, which shows that the helper got to the end.
const CLOSING: &str = "E\n";

/// Writes sheets as the bytes the helper hands to the window.
pub fn encode(sheets: &[Sheet]) -> Vec<u8> {
    let mut out = OPENING.as_bytes().to_vec();
    for sheet in sheets {
        // Each sheet says how long its name and its text are, and they
        // follow as they are, whatever characters they hold.
        out.extend_from_slice(
            format!(
                "S {} {} {} {}\n",
                u8::from(sheet.hidden),
                u8::from(sheet.cut),
                sheet.name.len(),
                sheet.csv.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(sheet.name.as_bytes());
        out.extend_from_slice(sheet.csv.as_bytes());
    }
    out.extend_from_slice(CLOSING.as_bytes());
    out
}

/// Reads what `encode` wrote. Anything else is refused: the helper may have
/// been stopped part of the way through, or have failed in some other way.
pub fn decode(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    let garbled = || "The workbook could not be read.".to_string();
    let mut rest = bytes.strip_prefix(OPENING.as_bytes()).ok_or_else(garbled)?;
    let mut sheets = Vec::new();
    loop {
        if rest == CLOSING.as_bytes() {
            return Ok(sheets);
        }
        let end = rest
            .iter()
            .take(64)
            .position(|b| *b == b'\n')
            .ok_or_else(garbled)?;
        let line = std::str::from_utf8(&rest[..end]).map_err(|_| garbled())?;
        if line.split(' ').next() != Some("S") {
            return Err(garbled());
        }
        let mut fields = line.split(' ').skip(1).map(|w| w.parse::<usize>().ok());
        let (Some(Some(hidden)), Some(Some(cut)), Some(Some(name)), Some(Some(csv)), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err(garbled());
        };
        // The lengths are the helper's word for it. They are believed only
        // as far as there are bytes to back them.
        let body = &rest[end + 1..];
        let total = name.checked_add(csv).ok_or_else(garbled)?;
        if total > body.len() || hidden > 1 || cut > 1 {
            return Err(garbled());
        }
        // What the helper itself would never send is not taken from it: the
        // helper has been reading a file that may have been made to mislead.
        // A character is at most four bytes long.
        if sheets.len() == MAX_SHEETS || name > 4 * MAX_NAME {
            return Err(garbled());
        }
        let text = |part: &[u8]| String::from_utf8(part.to_vec()).map_err(|_| garbled());
        sheets.push(Sheet {
            name: text(&body[..name])?,
            hidden: hidden == 1,
            cut: cut == 1,
            csv: text(&body[name..total])?,
        });
        rest = &body[total..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::{MAX_CELL, MAX_COLUMNS, Table};
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    #[test]
    fn workbooks_are_known_by_their_endings() {
        for name in ["sales.xlsx", "SALES.XLSX", "macro.xlsm"] {
            assert!(is_workbook(name), "{name}");
        }
        // Older and other formats are not read here.
        for name in ["old.xls", "open.ods", "data.csv", "xlsx", "notes.xlsx.txt"] {
            assert!(!is_workbook(name), "{name}");
        }
    }

    #[test]
    fn a_workbook_is_read_sheet_by_sheet_as_its_cells_show() {
        let sheets = read_workbook(&fixture("sample.xlsx")).unwrap();
        let names: Vec<&str> = sheets.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Hiring", "Notes", "Empty"]);
        let hidden: Vec<bool> = sheets.iter().map(|s| s.hidden).collect();
        assert_eq!(hidden, [false, true, false]);
        assert!(sheets.iter().all(|s| !s.cut));

        let text = sheets[0].csv.as_str();
        let table = Table::read_sheet(text);
        assert_eq!(table.rows(), 5);
        assert_eq!(
            table.row(text, 0),
            ["Company", "Openings", "Posted", "Remote", "Ratio"]
        );
        // A whole number without a decimal point, a date as a date, yes as
        // TRUE, and a formula that failed as the error the sheet shows.
        assert_eq!(
            table.row(text, 1),
            ["Kite Labs", "12", "2026-12-11", "TRUE", "#DIV/0!"]
        );
        // A comma in a cell stays in the cell, and a gap in a row stays a gap.
        assert_eq!(table.row(text, 2), ["Rao, A.", "3.5", "", "FALSE"]);
        // The sheet's fourth row is empty, and is still its fourth row.
        assert_eq!(table.row(text, 3), [""]);
        // Text written in the cell itself, and a formula's last result.
        assert_eq!(table.row(text, 4), ["inline text", "15.5"]);

        assert_eq!(
            Table::read_sheet(&sheets[1].csv).row(&sheets[1].csv, 0),
            ["hidden note"]
        );
        assert_eq!(sheets[2].csv, "");
    }

    #[test]
    fn a_sheet_spread_over_a_million_rows_is_cut_short_and_not_laid_out() {
        let sheets = read_workbook(&fixture("sparse.xlsx")).unwrap();
        assert_eq!(sheets.len(), 1);
        let text = sheets[0].csv.as_str();
        let table = Table::read_sheet(text);
        assert_eq!(table.row(text, 0), ["1"]);
        assert!(table.rows() <= MAX_ROWS);
        assert!(sheets[0].cut);
        assert!(text.len() <= MAX_SHEET_BYTES);
    }

    #[test]
    fn a_wide_row_and_a_long_cell_are_cut_to_what_can_be_shown() {
        let sheets = read_workbook(&fixture("wide.xlsx")).unwrap();
        let text = sheets[0].csv.as_str();
        let row = Table::read_sheet(text).row(text, 0);
        assert_eq!(row.len(), MAX_COLUMNS);
        assert_eq!(row[0].chars().count(), MAX_CELL);
        assert_eq!(row[1], "1");
        assert!(sheets[0].cut);
    }

    #[test]
    fn all_the_sheets_together_stay_within_one_budget() {
        // The first sheet of the sample comes to 115 bytes of text.
        let whole = read_workbook(&fixture("sample.xlsx")).unwrap();
        assert_eq!(whole[0].csv.len(), 115);

        // With room for it and a little more, the first sheet is whole and
        // the next is marked as cut short instead of being read past the end.
        let sheets = read_within(&fixture("sample.xlsx"), 1000, 120).unwrap();
        assert_eq!(sheets.len(), 3);
        assert_eq!(sheets[0].csv, whole[0].csv);
        assert!(!sheets[0].cut);
        assert!(sheets[1].cut && sheets[1].csv.is_empty());
        let total: usize = sheets.iter().map(|s| s.csv.len()).sum();
        assert!(total <= 120);

        // One sheet may not take more than its own share either.
        let sheets = read_within(&fixture("sample.xlsx"), 60, 1000).unwrap();
        assert!(sheets[0].cut && sheets[0].csv.len() <= 60);
    }

    #[test]
    fn a_sheets_name_is_kept_short_and_on_one_line() {
        // A name is drawn on a tab, every frame. One a megabyte long would
        // cost the window hundreds of megabytes to lay out.
        let sheets = read_workbook(&fixture("names.xlsx")).unwrap();
        let names: Vec<&str> = sheets.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names[0], "A B C");
        assert_eq!(names[1].chars().count(), MAX_NAME);
        assert!(names[1].ends_with('…'));

        // The window does not take the helper's word for it either.
        let sheet = |name: String| Sheet {
            name,
            hidden: false,
            cut: false,
            csv: String::new(),
        };
        assert!(decode(&encode(&[sheet("x".repeat(4 * MAX_NAME))])).is_ok());
        assert!(decode(&encode(&[sheet("x".repeat(4 * MAX_NAME + 1))])).is_err());
        let many: Vec<Sheet> = (0..=MAX_SHEETS).map(|i| sheet(i.to_string())).collect();
        assert!(decode(&encode(&many[..MAX_SHEETS])).is_ok());
        assert!(decode(&encode(&many)).is_err());
    }

    #[test]
    fn a_file_that_is_no_workbook_is_refused_in_plain_words() {
        for name in ["not-a-workbook.xlsx", "there-is-no-such-file.xlsx"] {
            let why = read_workbook(&fixture(name)).expect_err("not a workbook");
            assert!(!why.is_empty() && !why.contains('\n'), "{name}: {why:?}");
            assert!(why.ends_with('.'), "{name}: {why:?}");
        }
    }

    #[test]
    fn sheets_survive_the_trip_from_the_helper_to_the_window() {
        let sheets = vec![
            Sheet {
                name: "Übersicht\nzwei".to_string(),
                hidden: true,
                cut: false,
                csv: "a,\"b\nc\"\n1,2\n".to_string(),
            },
            Sheet {
                name: String::new(),
                hidden: false,
                cut: true,
                csv: String::new(),
            },
        ];
        let bytes = encode(&sheets);
        assert_eq!(decode(&bytes).unwrap(), sheets);
        assert_eq!(decode(&encode(&[])).unwrap(), Vec::<Sheet>::new());

        // Anything else is refused, not guessed at: nothing, other bytes,
        // and a message that stops part of the way through.
        assert!(decode(b"").is_err());
        assert!(decode(b"hello, I am not a workbook").is_err());
        for end in [bytes.len() - 1, bytes.len() / 2, 12] {
            assert!(decode(&bytes[..end]).is_err(), "cut at {end}");
        }
        // A length that claims more than there is must not be believed.
        let mut lying = bytes.clone();
        let at = lying.iter().position(|b| *b == b'\n').unwrap() + 1;
        lying.truncate(at);
        lying.extend_from_slice(b"S 0 0 4000000000 4000000000\nx");
        assert!(decode(&lying).is_err());
    }
}
