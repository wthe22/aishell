"""Writes the archives the tests read: `python tests/data/make.py`.

Balm reads zip archives and cannot write them, so these few are made with Python's zipfile and
kept in the repository. Everything in them is made up. The times are fixed, so that a second run
writes the same bytes.
"""
import pathlib
import zipfile

HERE = pathlib.Path(__file__).parent
WHEN = (2026, 1, 1, 0, 0, 0)


def archive(name, files, method=zipfile.ZIP_DEFLATED):
    with zipfile.ZipFile(HERE / name, "w", method) as z:
        for path, body in files:
            info = zipfile.ZipInfo(path, WHEN)
            info.compress_type = zipfile.ZIP_STORED if path.endswith("/") else method
            z.writestr(info, body)


archive("sample.zip", [
    ("hello.txt", "hello\n"),
    ("empty/", ""),
    ("dir/notes.txt", "caf\u00e9 \u00fc\u4e2d\n"),
    ("dir/sub/data.json", '{"a": [1, 2]}\n'),
    ("big.txt", "".join(f"line {n}\n" for n in range(2000))),
])
archive("outside.zip", [("ok.txt", "fine\n"), ("../escaped.txt", "no\n")])

# A workbook as Excel writes one: shared texts, styles for dates, a second sheet with gaps.
CONTENT_TYPES = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>'
WORKBOOK = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><workbookPr defaultThemeVersion="166925"/><sheets><sheet name="Orders" sheetId="1" r:id="rId1"/><sheet name="Notes &amp; gaps" sheetId="2" r:id="rId2"/></sheets></workbook>"""
RELS = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"""
STRINGS = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="9" uniqueCount="9"><si><t>id</t></si><si><t>item</t></si><si><t>qty</t></si><si><t>price</t></si><si><t>day</t></si><si><t>tea, green</t></si><si><r><t>caf\u00e9 </t></r><r><rPr><b/></rPr><t xml:space="preserve">cr\u00e8me</t></r></si><si><t>a &lt; b &amp; c</t></si><si><t xml:space="preserve">two_x000A_lines</t></si></sst>"""
STYLES = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy\\-mm\\-dd\\ hh:mm:ss"/></numFmts><cellStyleXfs count="1"><xf numFmtId="0"/></cellStyleXfs><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="164" applyNumberFormat="1"/><xf numFmtId="4" applyNumberFormat="1"/></cellXfs></styleSheet>"""
SHEET1 = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:E4"/><sheetData><row r="1" spans="1:5"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c><c r="D1" t="s"><v>3</v></c><c r="E1" t="s"><v>4</v></c></row><row r="2" spans="1:5"><c r="A2"><v>1</v></c><c r="B2" t="s"><v>5</v></c><c r="C2"><v>3</v></c><c r="D2" s="3"><v>12.5</v></c><c r="E2" s="1"><v>46082</v></c></row><row r="3" spans="1:5"><c r="A3"><v>2</v></c><c r="B3" t="s"><v>6</v></c><c r="C3"><v>10</v></c><c r="D3" s="3"><v>1234.5</v></c><c r="E3" s="2"><v>46082.586921296293</v></c></row><row r="4" spans="1:5"><c r="A4"><v>3</v></c><c r="B4" t="s"><v>7</v></c><c r="C4"><f>C2+C3</f><v>13</v></c><c r="D4" s="3"/><c r="E4" t="b"><v>1</v></c></row></sheetData></worksheet>"""
SHEET2 = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="2"><c r="B2" t="s"><v>8</v></c></row><row r="4"><c r="A4" t="inlineStr"><is><t>typed here</t></is></c><c r="C4" t="str"><f>"x"&amp;"y"</f><v>xy</v></c><c r="D4" t="e"><v>#DIV/0!</v></c></row></sheetData></worksheet>"""

archive("sample.xlsx", [
    ("[Content_Types].xml", CONTENT_TYPES),
    ("xl/workbook.xml", WORKBOOK),
    ("xl/_rels/workbook.xml.rels", RELS),
    ("xl/sharedStrings.xml", STRINGS),
    ("xl/styles.xml", STYLES),
    ("xl/worksheets/sheet1.xml", SHEET1),
    ("xl/worksheets/sheet2.xml", SHEET2),
])
