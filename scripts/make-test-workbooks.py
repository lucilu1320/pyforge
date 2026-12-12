#!/usr/bin/env python3
"""Writes the small Excel workbooks the tests read, into tests/fixtures.

    python3 scripts/make-test-workbooks.py

An .xlsx file is a zip of XML. These are written by hand with the standard
library, so the tests need no spreadsheet program and no extra package. The
files are checked in: run this only to change them.
"""
import datetime
import pathlib
import zipfile

OUT = pathlib.Path(__file__).resolve().parent.parent / "tests" / "fixtures"

CONTENT_TYPES = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
{sheets}
<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"""

ROOT_RELS = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"""

# Style 0 is plain. Style 1 is the built-in date format, number 14.
STYLES = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>
<fills count="1"><fill><patternFill patternType="none"/></fill></fills>
<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="14" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs>
</styleSheet>"""


def workbook(path, sheets, strings=()):
    """sheets: [(name, hidden, rows_xml)]; strings: the shared strings."""
    names = "".join(
        f'<sheet name="{name}" sheetId="{i}" r:id="rId{i}"' + (' state="hidden"' if hidden else "") + "/>"
        for i, (name, hidden, _) in enumerate(sheets, 1)
    )
    rels = "".join(
        f'<Relationship Id="rId{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i}.xml"/>'
        for i in range(1, len(sheets) + 1)
    )
    n = len(sheets)
    rels += (
        f'<Relationship Id="rId{n + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>'
        f'<Relationship Id="rId{n + 2}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>'
    )
    overrides = "\n".join(
        f'<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        for i in range(1, n + 1)
    )
    shared = "".join(f"<si><t>{s}</t></si>" for s in strings)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        # A fixed date, so that writing the file again gives the same bytes.
        def put(name, text):
            z.writestr(zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0)), text, zipfile.ZIP_DEFLATED)

        put("[Content_Types].xml", CONTENT_TYPES.format(sheets=overrides))
        put("_rels/.rels", ROOT_RELS)
        put(
            "xl/workbook.xml",
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
            f"<sheets>{names}</sheets></workbook>",
        )
        put(
            "xl/_rels/workbook.xml.rels",
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            f"{rels}</Relationships>",
        )
        put(
            "xl/sharedStrings.xml",
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            f'count="{len(strings)}" uniqueCount="{len(strings)}">{shared}</sst>',
        )
        put("xl/styles.xml", STYLES)
        for i, (_, _, rows) in enumerate(sheets, 1):
            put(
                f"xl/worksheets/sheet{i}.xml",
                '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                f"<sheetData>{rows}</sheetData></worksheet>",
            )


def document(path, body):
    """A Word document holding `body`, the XML of its paragraphs and tables."""
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:

        def put(name, text):
            z.writestr(zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0)), text, zipfile.ZIP_DEFLATED)

        put(
            "[Content_Types].xml",
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
            "</Types>",
        )
        put(
            "_rels/.rels",
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
            "</Relationships>",
        )
        put(
            "word/document.xml",
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
            f"<w:body>{body}</w:body></w:document>",
        )


def para(*runs, style=None, level=None):
    """One paragraph. A run is text, or (text, "b"), (text, "i"), (text, "bi")."""
    props = ""
    if style:
        props += f'<w:pStyle w:val="{style}"/>'
    if level is not None:
        props += f'<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="1"/></w:numPr>'
    out = f"<w:pPr>{props}</w:pPr>" if props else ""
    for run in runs:
        text, marks = run if isinstance(run, tuple) else (run, "")
        made = "".join(f"<w:{m}/>" for m in marks)
        made = f"<w:rPr>{made}</w:rPr>" if made else ""
        out += f'<w:r>{made}<w:t xml:space="preserve">{text}</w:t></w:r>'
    return f"<w:p>{out}</w:p>"


def main():
    OUT.mkdir(parents=True, exist_ok=True)

    # A document with every kind of thing Stoke shows: a title, a heading,
    # bold and italic, a list with a second level, and a table. Then text
    # that would be Markdown if it were let through as it is, a run that
    # says it is not bold, a field's instruction and deleted text.
    cell = lambda text: f"<w:tc>{para(text)}</w:tc>"
    row = lambda *cells: "<w:tr>" + "".join(cell(c) for c in cells) + "</w:tr>"
    body = (
        para("Hiring report", style="Title")
        + para("Summary", style="Heading2")
        + para("Openings rose ", ("12%", "b"), " in ", ("Pune", "i"), ", R&amp;D led.")
        + para("First point", level=0)
        + para("Nested point", level=1)
        + "<w:tbl>" + row("City", "Roles") + row("Pune", "40 | 50") + "</w:tbl>"
        + para("![x](secret.png) [click](https://evil.example) &lt;b&gt; # not a heading * _ ` ~")
        + '<w:p><w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t>Not bold.</w:t></w:r>'
        + '<w:r><w:instrText>HYPERLINK "x"</w:instrText></w:r><w:r><w:delText>gone</w:delText></w:r></w:p>'
        + "<w:p/>"
    )
    document(OUT / "sample.docx", body)
    day = (datetime.date(2026, 12, 11) - datetime.date(1899, 12, 30)).days

    # Every kind of cell: text, numbers, a date, yes and no, an error, a
    # formula with its last result, text written in place, and an empty row.
    strings = ["Company", "Openings", "Posted", "Remote", "Ratio", "Kite Labs", "Rao, A.", "hidden note"]
    hiring = (
        '<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c>'
        '<c r="D1" t="s"><v>3</v></c><c r="E1" t="s"><v>4</v></c></row>'
        f'<row r="2"><c r="A2" t="s"><v>5</v></c><c r="B2"><v>12</v></c><c r="C2" s="1"><v>{day}</v></c>'
        '<c r="D2" t="b"><v>1</v></c><c r="E2" t="e"><f>B2/0</f><v>#DIV/0!</v></c></row>'
        '<row r="3"><c r="A3" t="s"><v>6</v></c><c r="B3"><v>3.5</v></c><c r="D3" t="b"><v>0</v></c></row>'
        '<row r="5"><c r="A5" t="inlineStr"><is><t>inline text</t></is></c><c r="B5"><f>SUM(B2:B3)</f><v>15.5</v></c></row>'
    )
    notes = '<row r="1"><c r="A1" t="s"><v>7</v></c></row>'
    workbook(OUT / "sample.xlsx", [("Hiring", False, hiring), ("Notes", True, notes), ("Empty", False, "")], strings)

    # Two cells as far apart as a sheet allows. A reader that lays the sheet
    # out whole would need room for seventeen thousand million cells.
    sparse = '<row r="1"><c r="A1"><v>1</v></c></row><row r="1048576"><c r="XFD1048576"><v>2</v></c></row>'
    workbook(OUT / "sparse.xlsx", [("Far", False, sparse)])

    # One row of 300 columns, the first cell 5,000 characters long.
    def ref(i):
        name = ""
        i += 1
        while i:
            i, r = divmod(i - 1, 26)
            name = chr(65 + r) + name
        return name + "1"

    cells = f'<c r="A1" t="inlineStr"><is><t>{"x" * 5000}</t></is></c>'
    cells += "".join(f'<c r="{ref(i)}"><v>{i}</v></c>' for i in range(1, 300))
    workbook(OUT / "wide.xlsx", [("Wide", False, f'<row r="1">{cells}</row>')])

    # Sheet names no spreadsheet program would write: one with a line break
    # and a tab in it, and one 5,000 characters long.
    one = '<row r="1"><c r="A1"><v>1</v></c></row>'
    workbook(OUT / "names.xlsx", [("A&#10;B&#9;C", False, one), ("N" * 5000, False, one)])

    (OUT / "not-a-workbook.xlsx").write_text("this is a text file with the wrong ending\n")
    for f in sorted(OUT.iterdir()):
        print(f"{f.stat().st_size:6d}  {f.name}")


if __name__ == "__main__":
    main()
