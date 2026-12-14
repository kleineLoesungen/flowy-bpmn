"""#69: reading a flow, folding the panels, deleting unused roles, clearing old instances."""
import os
import re
import json
import subprocess
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}


def call(method, url, body=None, content_type="application/json"):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    return json.loads(text) if text else None


def psql(sql):
    database = os.environ.get("DATABASE_URL", "postgres://flowy:flowy@localhost/flowy")
    subprocess.run(["psql", database, "-q", "-c", sql], check=True, capture_output=True)


call("POST", "http://localhost:8080/elements", {"key": "antrag-stellen", "name": "Antrag stellen", "description": "Was beantragt wird"})
call("POST", "http://localhost:8080/data-fields", {"key": "tage", "label": "Urlaubstage", "type": "number"})
xml = open(f"{HERE}/leave.bpmn").read().replace(
    '<bpmn:userTask id="Request" name="Antrag stellen" flowy:element="antrag-stellen" />',
    '<bpmn:userTask id="Request" name="Antrag stellen" flowy:element="antrag-stellen">'
    '<bpmn:extensionElements><flowy:data field="tage" required="true" /></bpmn:extensionElements></bpmn:userTask>',
)
assert "flowy:data" in xml
process = call("POST", "http://localhost:8080/processes", {"name": "Urlaub lesen", "ownerRole": "antragsteller"})
call("PUT", f"http://localhost:8080/processes/{process['id']}/draft", xml.encode(), content_type="application/xml")
call("POST", f"http://localhost:8080/processes/{process['id']}/versions")
# The flow needs dev's supervisor.
urllib.request.urlopen(urllib.request.Request(
    "http://localhost:8081/directory/users/dev/supervisor", data=json.dumps({"supervisorId": "bob"}).encode(), method="PUT",
    headers={"x-user-id": "root", "x-user-admin": "true", "content-type": "application/json"},
)).read()
# Two ended instances, one of them long ago.
old = call("POST", "http://localhost:8082/instances", {"processId": process["id"]})
call("POST", f"http://localhost:8082/instances/{old['id']}/cancel", {})
recent = call("POST", "http://localhost:8082/instances", {"processId": process["id"]})
call("POST", f"http://localhost:8082/instances/{recent['id']}/cancel", {})
psql(f"UPDATE engine.instances SET completed_at = now() - interval '5 months' WHERE id = '{old['id']}'")

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    # 1. Bob may only read the flow: tapping a task shows what it needs.
    subprocess.run([f"{HERE}/preview.sh", "bob", "false", "everyone"], check=True)
    page = browser.new_page(viewport={"width": 1660, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    page.locator(".process-item", has_text="Urlaub lesen").click()
    expect(page.locator("#viewer")).to_be_visible()
    expect(page.locator("#selection-hint")).to_contain_text("Tippe eine Aufgabe oder Lane an")
    page.locator('#viewer [data-element-id="Request"]').click()
    info = page.locator("#info-bar")
    expect(info).to_be_visible()
    expect(info).to_contain_text("Antrag stellen")
    expect(info).to_contain_text("Was beantragt wird")
    expect(info).to_contain_text("Urlaubstage")
    expect(info).to_contain_text("erfassen · Pflicht")
    expect(page.locator("#viewer .flowy-picked")).to_have_count(1)
    page.screenshot(path=f"{HERE}/110-read-task.png")
    # A lane is picked by its title strip; low down, away from the labels of its elements.
    lane = page.locator('#viewer [data-element-id="Lane_Staff"]')
    lane.click(position={"x": 8, "y": lane.bounding_box()["height"] - 8})
    expect(info).to_contain_text("Antragsteller")

    # On wide screens the column floats instead of folding (issue #111); with
    # something picked, it stays in view.
    page.click("#panel-pin")
    expect(page.locator("#selection-bar")).to_have_class(re.compile(r"\bfloating\b"))
    expect(info).to_be_visible()
    page.click("#panel-pin")
    expect(page.locator("#selection-bar")).not_to_have_class(re.compile(r"\bfloating\b"))
    page.close()

    # 2. Dev (admin) deletes only unused roles; the trash brings them back.
    subprocess.run([f"{HERE}/preview.sh", "dev", "true", "everyone,antragsteller"], check=True)
    page = browser.new_page(viewport={"width": 1660, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("dialog", lambda dialog: dialog.accept())
    page.goto(BASE + "/#roles")
    used = page.locator("#role-list .role-item", has=page.locator("code", has_text="antragsteller"))
    used.get_by_role("button", name="Löschen").click()
    expect(page.locator("#roles-notice")).to_contain_text("„Antragsteller“ wird noch genutzt von: Urlaub lesen")
    page.fill("#new-role-name", "Aushilfen")
    page.locator("#new-role-form").get_by_role("button", name="Anlegen").click()
    temp = page.locator("#role-list .role-item", has=page.locator("code", has_text="aushilfen"))
    expect(temp).to_have_count(1)
    temp.get_by_role("button", name="Löschen").click()
    expect(page.locator("#roles-notice")).to_have_text("„Aushilfen“ liegt eine Woche im Papierkorb.")
    expect(temp).to_have_count(0)
    page.screenshot(path=f"{HERE}/111-roles-delete.png")

    # 3. The trash: the role back, and instances that ended long ago in one go.
    page.goto(BASE + "/#trash")
    section = page.locator(".trash-section", has_text="Rollen")
    expect(section).to_contain_text("Aushilfen")
    expect(page.locator("#cleanup-section")).to_be_visible()
    expect(page.locator("#cleanup-months")).to_have_value("12")
    expect(page.locator("#cleanup-count")).to_have_text("0 Vorgänge")
    expect(page.locator("#cleanup-submit")).to_be_disabled()
    page.select_option("#cleanup-months", "3")
    expect(page.locator("#cleanup-count")).to_have_text("1 Vorgang")
    page.screenshot(path=f"{HERE}/112-cleanup.png")
    page.click("#cleanup-submit")
    expect(page.locator("#trash-notice")).to_have_text("1 Vorgang liegt jetzt im Papierkorb.")
    expect(page.locator(".trash-section", has_text="Vorgänge")).to_contain_text("Urlaub lesen")
    expect(page.locator("#cleanup-count")).to_have_text("0 Vorgänge")
    section.get_by_role("button", name="Aushilfen: Wiederherstellen").click()
    expect(page.locator("#trash-notice")).to_have_text("„Aushilfen“ ist wiederhergestellt.")
    page.goto(BASE + "/#roles")
    expect(page.locator("#role-list .role-item", has=page.locator("code", has_text="aushilfen"))).to_have_count(1)

    # Phone width: the read-only panel stays below 40 % of the height.
    subprocess.run([f"{HERE}/preview.sh", "bob", "false", "everyone"], check=True)
    phone = browser.new_page(viewport={"width": 390, "height": 844})
    phone.on("pageerror", lambda error: errors.append(str(error)))
    phone.goto(BASE + "/#processes")
    phone.locator(".process-item", has_text="Urlaub lesen").click()
    phone.locator('#viewer [data-element-id="Request"]').click()
    expect(phone.locator("#info-bar")).to_be_visible()
    height = phone.locator("#selection-bar").bounding_box()["height"]
    assert height <= 844 * 0.4 + 1, height
    phone.screenshot(path=f"{HERE}/113-read-phone.png")

    assert not errors, errors
    print("READ OK")
    browser.close()
