"""Keeps the BPMN the browser flows saved and checks it against the OMG schema (issue #95, ADR 21).

    check_xsd.py keep <flow>   after a flow: copies every draft and version from
                               the Store into $LOGS/xml/<flow>/
    check_xsd.py check         validates the fixtures of e2e/ and all kept files
                               against BPMN20.xsd; exits 1 if one is invalid

The schema is the OMG's BPMN 2.0 schema (https://www.omg.org/spec/BPMN/2.0/),
as bpmn-moddle ships it with the editor, so `npm ci` in apps/bpmn/editor
must have run. Flows wipe the database between them, which is why each
flow's files are kept right after it.
"""
import base64
import glob
import os
import subprocess
import sys

from lxml import etree

HERE = os.path.dirname(os.path.abspath(__file__))
XSD = os.path.join(HERE, "..", "apps/bpmn/editor/node_modules/bpmn-moddle/resources/bpmn/xsd/BPMN20.xsd")
DB = os.environ.get("DATABASE_URL", "postgres://flowy:flowy@localhost/flowy")
KEPT = os.path.join(os.environ.get("LOGS", "/tmp"), "xml")

# Base64 on one line, so line breaks in the XML don't split rows.
QUERY = """
SELECT id || '-draft', translate(encode(convert_to(draft_xml, 'UTF8'), 'base64'), E'\\n', '')
  FROM store.processes WHERE draft_xml IS NOT NULL
UNION ALL
SELECT process_id || '-v' || number, translate(encode(convert_to(xml, 'UTF8'), 'base64'), E'\\n', '')
  FROM store.versions
"""


def keep(flow: str) -> None:
    rows = subprocess.run(
        ["psql", DB, "-At", "-F", "\t", "-c", QUERY], check=True, capture_output=True, text=True
    ).stdout
    folder = os.path.join(KEPT, flow)
    os.makedirs(folder, exist_ok=True)
    for row in rows.split("\n"):
        if "\t" not in row:
            continue
        name, data = row.split("\t", 1)
        with open(os.path.join(folder, f"{name}.bpmn"), "wb") as file:
            file.write(base64.b64decode(data))


def check() -> int:
    schema = etree.XMLSchema(etree.parse(XSD))
    files = sorted(glob.glob(os.path.join(HERE, "*.bpmn"))) + sorted(glob.glob(os.path.join(KEPT, "*", "*.bpmn")))
    invalid = 0
    for path in files:
        if not schema.validate(etree.parse(path)):
            invalid += 1
            print(f"invalid {os.path.relpath(path, KEPT if path.startswith(KEPT) else HERE)}")
            for error in schema.error_log:
                print(f"  line {error.line}: {error.message}")
    print(f"{len(files) - invalid} of {len(files)} BPMN files valid against BPMN20.xsd")
    return 1 if invalid else 0


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "keep":
        keep(sys.argv[2])
    elif len(sys.argv) == 2 and sys.argv[1] == "check":
        sys.exit(check())
    else:
        sys.exit(__doc__)
