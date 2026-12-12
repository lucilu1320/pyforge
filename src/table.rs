//! A file of values in rows, such as CSV, read as a table.
//!
//! The text stays the one copy of the data. The table keeps only where each
//! row starts, and reads a row's cells when that row is shown, so a large
//! file costs little memory and nothing per frame beyond the rows in view.

use std::cell::RefCell;
use std::collections::HashMap;

/// No more columns than this are shown. A table is drawn column by column,
/// and a file can claim any number of them.
pub const MAX_COLUMNS: usize = 200;
/// No more characters of a cell than this are shown.
pub const MAX_CELL: usize = 300;
/// How many rows are looked at to size the columns and tell numbers apart.
const SAMPLE: usize = 200;
/// How many rows' cells are remembered at once.
const REMEMBERED: usize = 2_000;

/// Whether a file with this name is opened as a table.
pub fn is_table(name: &str) -> bool {
    matches!(ending(name).as_deref(), Some("csv" | "tsv" | "tab"))
}

/// What follows the last dot of a file's name, in lower case.
fn ending(name: &str) -> Option<String> {
    name.rsplit_once('.')
        .map(|(_, ending)| ending.to_lowercase())
}

/// What separates the values. A `.tsv` file says so by its name. In a `.csv`
/// file it is whichever of the usual separators the first row uses most,
/// outside quotes: a comma in most places, a semicolon where the comma is
/// the decimal mark.
fn delimiter(name: &str, text: &str) -> u8 {
    if matches!(ending(name).as_deref(), Some("tsv" | "tab")) {
        return b'\t';
    }
    let candidates = *b",;\t|";
    let mut counts = [0_usize; 4];
    let mut quoted = false;
    for byte in text.bytes() {
        match byte {
            b'"' => quoted = !quoted,
            b'\n' if !quoted => break,
            _ if !quoted => {
                if let Some(i) = candidates.iter().position(|c| *c == byte) {
                    counts[i] += 1;
                }
            }
            _ => {}
        }
    }
    // The most used wins, and the earlier in the list when two tie.
    let best = (0..candidates.len())
        .max_by_key(|i| (counts[*i], std::cmp::Reverse(*i)))
        .unwrap_or(0);
    candidates[best]
}

/// Reads rows that need not all be the same length, none of them a header.
fn reader(delimiter: u8, bytes: &[u8]) -> csv::Reader<&[u8]> {
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(bytes)
}

/// A cell's text as it is shown: whole, or cut short with an ellipsis.
fn clip(cell: &[u8]) -> String {
    let cell = String::from_utf8_lossy(cell);
    if cell.chars().count() <= MAX_CELL {
        return cell.into_owned();
    }
    let mut short: String = cell.chars().take(MAX_CELL - 1).collect();
    short.push('…');
    short
}

/// Whether a cell holds a number. Words that a number parser also takes,
/// such as "nan" and "inf", do not count.
fn is_number(cell: &str) -> bool {
    let cell = cell.trim();
    cell.parse::<f64>().is_ok() && cell.bytes().any(|b| b.is_ascii_digit())
}

pub struct Table {
    /// Where each row starts in the text, in bytes. The first is the header.
    starts: Vec<usize>,
    /// Where the last row ends.
    end: usize,
    /// How many rows at the top are headings and not data.
    first: usize,
    delimiter: u8,
    /// The header's cells, one for each column shown.
    pub header: Vec<String>,
    /// How many columns the widest row has, shown or not.
    pub columns: usize,
    /// For each column shown, about how many characters wide its cells are.
    pub widths: Vec<usize>,
    /// For each column shown, whether it holds numbers.
    pub numeric: Vec<bool>,
    /// The cells of rows already read. The table is drawn many times a
    /// second and a row can be as long as the file, so a row on screen is
    /// read from the text once, not once a frame.
    seen: RefCell<HashMap<usize, Vec<String>>>,
}

/// The letters a spreadsheet heads a column with: A to Z, then AA, AB and on.
pub fn letters(column: usize) -> String {
    // Not quite counting in base 26: there is no zero, so after Z comes AA.
    let mut name = Vec::new();
    let mut left = column + 1;
    while left > 0 {
        left -= 1;
        name.push(b'A' + (left % 26) as u8);
        left /= 26;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

impl Table {
    /// Reads one sheet of a workbook, handed over as comma-separated text.
    /// A sheet has no heading row of its own: its columns are headed by
    /// letters and every row counts, numbered as the spreadsheet numbers them.
    pub fn read_sheet(text: &str) -> Table {
        Table::build(text, 0, b',', 0)
    }

    /// How large the table is, in words: "2 rows  ·  3 columns".
    pub fn size(&self) -> String {
        if self.starts.is_empty() {
            return "Empty".to_string();
        }
        let counted = |n: usize, one: &str| {
            let s = if n == 1 { "" } else { "s" };
            format!("{} {one}{s}", crate::reader::grouped(n))
        };
        format!(
            "{}  ·  {}",
            counted(self.rows(), "row"),
            counted(self.columns, "column")
        )
    }

    /// Reads the table in `text`. `name` is the file's name, which says how
    /// the values are separated when its ending does.
    pub fn read(name: &str, text: &str) -> Table {
        // Some programs start a file with a mark that says it is Unicode.
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        Table::build(text, text.len() - body.len(), delimiter(name, body), 1)
    }

    /// Reads the rows of `text` from byte `skipped` on. `first` is how many
    /// rows at the top are headings and not data: one in a CSV file, none in
    /// a sheet, whose columns are headed by letters.
    fn build(text: &str, skipped: usize, delimiter: u8, first: usize) -> Table {
        let body = &text[skipped..];
        let mut starts = Vec::new();
        let mut columns = 0;
        let mut header: Vec<String> = Vec::new();
        let mut widths: Vec<usize> = Vec::new();
        // For each column: whether any sampled cell held a number, and
        // whether any held something else.
        let mut numbers: Vec<(bool, bool)> = Vec::new();

        let mut rows = reader(delimiter, body.as_bytes());
        let mut record = csv::ByteRecord::new();
        while let Ok(true) = rows.read_byte_record(&mut record) {
            let at = record.position().map_or(0, |p| p.byte() as usize);
            starts.push(skipped + at);
            columns = columns.max(record.len());
            let index = starts.len() - 1;
            if index > SAMPLE {
                continue;
            }
            let shown = record.len().min(MAX_COLUMNS);
            if widths.len() < shown {
                widths.resize(shown, 0);
                numbers.resize(shown, (false, false));
            }
            for (column, cell) in record.iter().take(MAX_COLUMNS).enumerate() {
                let cell = clip(cell);
                widths[column] = widths[column].max(cell.chars().count());
                if index < first {
                    header.push(cell);
                } else if index == 0 {
                    // The top row of a sheet is most often headings, so it
                    // does not say whether its column holds numbers.
                } else if !cell.trim().is_empty() {
                    if is_number(&cell) {
                        numbers[column].0 = true;
                    } else {
                        numbers[column].1 = true;
                    }
                }
            }
        }
        // Every column shown has a heading, if only an empty one.
        let shown = columns.min(MAX_COLUMNS);
        if first == 0 {
            header = (0..shown).map(letters).collect();
        }
        header.resize(shown, String::new());
        widths.resize(shown, 0);
        numbers.resize(shown, (false, false));
        Table {
            starts,
            end: text.len(),
            first,
            delimiter,
            header,
            columns,
            widths,
            numeric: numbers
                .iter()
                .map(|(some, other)| *some && !*other)
                .collect(),
            seen: RefCell::new(HashMap::new()),
        }
    }

    /// How many rows there are below the header.
    pub fn rows(&self) -> usize {
        self.starts.len().saturating_sub(self.first)
    }

    /// The cells of one row below the header, counted from 0. `text` is the
    /// text the table was read from.
    pub fn row(&self, text: &str, index: usize) -> Vec<String> {
        if let Some(cells) = self.seen.borrow().get(&index) {
            return cells.clone();
        }
        let Some(&from) = self.starts.get(index + self.first) else {
            return Vec::new();
        };
        let to = self
            .starts
            .get(index + self.first + 1)
            .copied()
            .unwrap_or(self.end);
        // Text that has changed since the table was read may no longer line
        // up with it. Then the row is empty until the table is read again.
        let Some(line) = text.as_bytes().get(from..to) else {
            return Vec::new();
        };
        let mut record = csv::ByteRecord::new();
        let Ok(true) = reader(self.delimiter, line).read_byte_record(&mut record) else {
            return Vec::new();
        };
        let cells: Vec<String> = record.iter().take(MAX_COLUMNS).map(clip).collect();
        let mut seen = self.seen.borrow_mut();
        if seen.len() >= REMEMBERED {
            seen.clear();
        }
        seen.insert(index, cells.clone());
        cells
    }

    /// The line of `text`, counted from 1, that a row below the header
    /// starts on. Not simply the row's number: a cell can hold line breaks.
    pub fn line_of(&self, text: &str, index: usize) -> usize {
        let start = self
            .starts
            .get(index + self.first)
            .copied()
            .unwrap_or(self.end);
        let before = text.as_bytes().get(..start).unwrap_or(text.as_bytes());
        before.iter().filter(|b| **b == b'\n').count() + 1
    }

    /// One line saying what the file is and how large, for above the table.
    pub fn summary(&self) -> String {
        format!("Table  ·  {}", self.size())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_separated_values_are_tables() {
        for name in ["sales.csv", "SALES.CSV", "genes.tsv", "export.tab"] {
            assert!(is_table(name), "{name}");
        }
        for name in ["notes.txt", "main.py", "csv", "data.csv.bak", "table.json"] {
            assert!(!is_table(name), "{name}");
        }
    }

    #[test]
    fn rows_and_cells_are_read_as_a_spreadsheet_would_read_them() {
        // A comma, a quote and a line break inside quotes all belong to the cell.
        let text = "name,note,qty\n\"Rao, A.\",\"said \"\"hi\"\"\",2\n\"two\nlines\",,10\n";
        let table = Table::read("a.csv", text);
        assert_eq!(table.header, ["name", "note", "qty"]);
        assert_eq!(table.columns, 3);
        assert_eq!(table.rows(), 2);
        assert_eq!(table.row(text, 0), ["Rao, A.", "said \"hi\"", "2"]);
        assert_eq!(table.row(text, 1), ["two\nlines", "", "10"]);
        // Past the end there is nothing, not a crash.
        assert!(table.row(text, 2).is_empty());
    }

    #[test]
    fn a_row_knows_the_line_of_the_text_it_starts_on() {
        // The second row's first cell spans two lines of the file.
        let text = "name,qty\nnut,1\n\"two\nlines\",2\nrod,3\n";
        let table = Table::read("a.csv", text);
        assert_eq!(table.line_of(text, 0), 2);
        assert_eq!(table.line_of(text, 1), 3);
        assert_eq!(table.line_of(text, 2), 5);
    }

    #[test]
    fn a_row_is_read_from_the_text_once_and_then_remembered() {
        // The table is drawn many times a second, and a row can be as long
        // as the file. Reading it again for every frame would be felt.
        let text = "a,b\n1,2\n3,4\n";
        let table = Table::read("a.csv", text);
        assert_eq!(table.row(text, 1), ["3", "4"]);
        // Asked again, it does not go back to the text at all.
        assert_eq!(table.row("", 1), ["3", "4"]);
        // A row not read before still has to.
        assert!(table.row("", 0).is_empty());
    }

    #[test]
    fn columns_are_lettered_as_a_spreadsheet_letters_them() {
        for (column, name) in [
            (0, "A"),
            (1, "B"),
            (25, "Z"),
            (26, "AA"),
            (27, "AB"),
            (51, "AZ"),
            (52, "BA"),
            (701, "ZZ"),
            (702, "AAA"),
        ] {
            assert_eq!(letters(column), name, "column {column}");
        }
    }

    #[test]
    fn a_sheet_keeps_every_row_and_heads_its_columns_with_letters() {
        let text = "name,qty\nnut,3\n,\nrod,12\n";
        let sheet = Table::read_sheet(text);
        assert_eq!(sheet.header, ["A", "B"]);
        // The first row is a row like any other, and is row 1.
        assert_eq!(sheet.rows(), 4);
        assert_eq!(sheet.row(text, 0), ["name", "qty"]);
        assert_eq!(sheet.row(text, 1), ["nut", "3"]);
        assert_eq!(sheet.row(text, 2), ["", ""]);
        assert_eq!(sheet.row(text, 3), ["rod", "12"]);
        assert!(sheet.row(text, 4).is_empty());
        assert_eq!(sheet.size(), "4 rows  ·  2 columns");
        // A column is numbers if all but its first cell are: that one is
        // most often a heading.
        assert_eq!(sheet.numeric, [false, true]);
        // A sheet is always separated by commas, whatever its cells hold.
        let semis = "a;b;c,1\n";
        assert_eq!(Table::read_sheet(semis).row(semis, 0), ["a;b;c", "1"]);
        assert_eq!(Table::read_sheet("").size(), "Empty");
    }

    #[test]
    fn rows_of_different_lengths_are_all_kept() {
        let text = "a,b\n1\n1,2,3,4\n\n5,6\n";
        let table = Table::read("a.csv", text);
        assert_eq!(table.columns, 4);
        assert_eq!(table.rows(), 3);
        assert_eq!(table.row(text, 0), ["1"]);
        assert_eq!(table.row(text, 1), ["1", "2", "3", "4"]);
        assert_eq!(table.row(text, 2), ["5", "6"]);
        // The header is as wide as the table, so every column has a heading.
        assert_eq!(table.header, ["a", "b", "", ""]);
    }

    #[test]
    fn the_separator_is_told_from_the_name_or_the_first_row() {
        let semis = "city;pop\nPune;7,4\n";
        let table = Table::read("a.csv", semis);
        assert_eq!(table.header, ["city", "pop"]);
        assert_eq!(table.row(semis, 0), ["Pune", "7,4"]);

        let tabs = "city\tpop\nPune\t7.4\n";
        assert_eq!(Table::read("a.csv", tabs).header, ["city", "pop"]);
        // A .tsv file is separated by tabs whatever else its first row holds.
        let named = "a,b\tc\n1,2\t3\n";
        let table = Table::read("a.tsv", named);
        assert_eq!(table.header, ["a,b", "c"]);
        assert_eq!(table.row(named, 0), ["1,2", "3"]);
        // A separator inside quotes does not count towards the guess.
        let quoted = "\"a;b;c;d\",x,y\n1,2,3\n";
        assert_eq!(Table::read("a.csv", quoted).header, ["a;b;c;d", "x", "y"]);
    }

    #[test]
    fn an_empty_file_and_a_lone_header_are_tables_without_rows() {
        let empty = Table::read("a.csv", "");
        assert_eq!((empty.rows(), empty.columns), (0, 0));
        assert!(empty.header.is_empty());

        let lone = Table::read("a.csv", "only,this");
        assert_eq!((lone.rows(), lone.columns), (0, 2));
        assert_eq!(lone.header, ["only", "this"]);
    }

    #[test]
    fn the_mark_some_programs_put_first_in_a_file_is_not_part_of_a_heading() {
        let text = "\u{feff}id,name\n1,a\n";
        assert_eq!(Table::read("a.csv", text).header, ["id", "name"]);
    }

    #[test]
    fn a_file_cannot_make_the_table_arbitrarily_wide_or_a_cell_arbitrarily_long() {
        let wide = format!("{}\n", vec!["x"; 5 * MAX_COLUMNS].join(","));
        let text = format!("{wide}{wide}");
        let table = Table::read("a.csv", &text);
        // All the columns are counted, and only so many are shown.
        assert_eq!(table.columns, 5 * MAX_COLUMNS);
        assert_eq!(table.header.len(), MAX_COLUMNS);
        assert_eq!(table.row(&text, 0).len(), MAX_COLUMNS);
        assert_eq!(table.widths.len(), MAX_COLUMNS);

        let long = format!("h\n{}\n", "é".repeat(10 * MAX_CELL));
        let cell = &Table::read("a.csv", &long).row(&long, 0)[0];
        assert_eq!(cell.chars().count(), MAX_CELL);
        assert!(cell.ends_with('…'));
    }

    #[test]
    fn a_column_of_numbers_is_known_as_one() {
        let text =
            "item,qty,price,code,when\nnut,3,0.25,A1,2026\nbolt,,1.5,7,soon\nrod,-12,1e3,B2,\n";
        let table = Table::read("a.csv", text);
        // Blanks do not stop a column being numbers; one word does.
        assert_eq!(table.numeric, [false, true, true, false, false]);
        // A column is about as wide as its longest cell or its heading.
        assert_eq!(table.widths, [4, 3, 5, 4, 4]);
    }

    #[test]
    fn the_summary_says_what_the_file_is_and_how_large() {
        let text = "a,b,c\n1,2,3\n4,5,6\n";
        assert_eq!(
            Table::read("a.csv", text).summary(),
            "Table  ·  2 rows  ·  3 columns"
        );
        assert_eq!(
            Table::read("a.csv", "a\n1\n").summary(),
            "Table  ·  1 row  ·  1 column"
        );
        assert_eq!(Table::read("a.csv", "").summary(), "Table  ·  Empty");
        let many = format!("n\n{}", "1\n".repeat(12_345));
        assert_eq!(
            Table::read("a.csv", &many).summary(),
            "Table  ·  12,345 rows  ·  1 column"
        );
    }
}
