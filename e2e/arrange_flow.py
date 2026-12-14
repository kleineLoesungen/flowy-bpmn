"""Anordnen (issue #33): lanes kept, no overlaps, symmetric blocks, loops below, one undo."""
import os
import json
import subprocess
import urllib.request
import xml.etree.ElementTree as ET

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
PID = open(f"{HERE}/chaos.id").read().strip()
NS = {"bpmn": "http://www.omg.org/spec/BPMN/20100524/MODEL", "bpmndi": "http://www.omg.org/spec/BPMN/20100524/DI",
      "dc": "http://www.omg.org/spec/DD/20100524/DC", "di": "http://www.omg.org/spec/DD/20100524/DI"}


def draft():
    request = urllib.request.Request(f"http://localhost:8080/processes/{PID}/draft",
                                     headers={"x-user-id": "dev", "x-user-roles": "everyone,antragsteller"})
    return ET.fromstring(urllib.request.urlopen(request).read())


def geometry(root):
    shapes = {s.get("bpmnElement"): {k: float(v) for k, v in s.find("dc:Bounds", NS).attrib.items()}
              for s in root.iter(f"{{{NS['bpmndi']}}}BPMNShape")}
    edges = {e.get("bpmnElement"): [(float(p.get("x")), float(p.get("y"))) for p in e.findall("di:waypoint", NS)]
             for e in root.iter(f"{{{NS['bpmndi']}}}BPMNEdge")}
    lanes = {lane.get("id"): [r.text for r in lane.findall("bpmn:flowNodeRef", NS)] for lane in root.iter(f"{{{NS['bpmn']}}}lane")}
    return shapes, edges, lanes


def mid(b):
    return b["x"] + b["width"] / 2, b["y"] + b["height"] / 2


before_shapes, _, before_lanes = geometry(draft())
with sync_playwright() as playwright:
    subprocess.run([f"{HERE}/preview.sh", "dev", "true", "everyone,antragsteller"], check=True)
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    page = browser.new_page(viewport={"width": 1400, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    page.locator(".process-item", has_text="Bestellung (Chaos)").click()
    expect(page.locator('#modeler [data-element-id="Lane_H"]')).to_be_visible()
    page.screenshot(path=f"{HERE}/30-before.png")
    page.click("#arrange")
    expect(page.locator("#notice")).to_contain_text("Diagramm angeordnet")
    page.wait_for_timeout(300)
    page.screenshot(path=f"{HERE}/31-after.png")
    page.click("#save")
    page.wait_for_timeout(800)

    shapes, edges, lanes = geometry(draft())
    assert lanes == before_lanes, "lane membership changed"
    nodes = [n for refs in lanes.values() for n in refs]
    # Every node inside its lane, lanes in their order.
    for lane, refs in lanes.items():
        lb = shapes[lane]
        for ref in refs:
            b = shapes[ref]
            assert lb["y"] <= b["y"] and b["y"] + b["height"] <= lb["y"] + lb["height"], (ref, lane)
            assert lb["x"] <= b["x"] and b["x"] + b["width"] <= lb["x"] + lb["width"], (ref, lane)
    assert shapes["Lane_A"]["y"] < shapes["Lane_H"]["y"]
    assert shapes["Lane_A"]["y"] + shapes["Lane_A"]["height"] == shapes["Lane_H"]["y"]
    # No overlaps.
    for i, a in enumerate(nodes):
        for b in nodes[i + 1:]:
            p, q = shapes[a], shapes[b]
            apart = p["x"] + p["width"] <= q["x"] or q["x"] + q["width"] <= p["x"] or p["y"] + p["height"] <= q["y"] or q["y"] + q["height"] <= p["y"]
            assert apart, (a, b)
    # Columns grow along the flow; the parallel block is symmetric.
    for s, t in [("Start", "Fill"), ("Fill", "Check"), ("Check", "G1"), ("G1", "Split"), ("Split", "A"), ("A", "Join"), ("Join", "G2"), ("G2", "Ask"), ("Ask", "Merge"), ("Merge", "EndYes")]:
        assert mid(shapes[s])[0] < mid(shapes[t])[0], (s, t)
    assert mid(shapes["Split"])[1] == mid(shapes["Join"])[1]
    assert mid(shapes["A"])[1] + mid(shapes["B"])[1] == 2 * mid(shapes["Split"])[1]
    assert mid(shapes["A"])[0] == mid(shapes["B"])[0]
    # Right angles everywhere; the loop Fix -> Check runs below both.
    for flow, points in edges.items():
        if flow.startswith("F"):
            for (x1, y1), (x2, y2) in zip(points, points[1:]):
                assert x1 == x2 or y1 == y2, (flow, points)
    loop = edges["F5"]
    low = max(y for _, y in loop)
    assert low > shapes["Fix"]["y"] + shapes["Fix"]["height"] and low > shapes["Check"]["y"] + shapes["Check"]["height"], loop
    assert low < shapes["Lane_H"]["y"] + shapes["Lane_H"]["height"], "loop leaves the pool"
    # The note moved with "Prüfen".
    note_shift = (mid(shapes["Note"])[0] - mid(before_shapes["Note"])[0], mid(shapes["Note"])[1] - mid(before_shapes["Note"])[1])
    check_shift = (mid(shapes["Check"])[0] - mid(before_shapes["Check"])[0], mid(shapes["Check"])[1] - mid(before_shapes["Check"])[1])
    assert all(abs(a - b) < 1 for a, b in zip(note_shift, check_shift)), (note_shift, check_shift)

    # One undo restores everything.
    page.locator("#modeler").click(position={"x": 5, "y": 5})
    page.keyboard.press("Control+z")
    page.click("#save")
    page.wait_for_timeout(800)
    undone, _, _ = geometry(draft())
    for element in nodes + ["Lane_A", "Lane_H", "Participant_1", "Note"]:
        assert undone[element] == before_shapes[element], element
    page.keyboard.press("Control+y")

    # Align and distribute are offered for several elements.
    page.click("#arrange")
    page.locator('#modeler [data-element-id="A"]').click()
    page.locator('#modeler [data-element-id="B"]').click(modifiers=["Shift"])
    expect(page.locator('.djs-context-pad .entry[data-action="align-elements"]')).to_be_visible()
    browser.close()
    assert not errors, errors
print("ARRANGE OK")
