"""ADR 16: data fields as a catalog, used by tasks in the modeler, entered, shown and fixed."""
import datetime
import os
import json
import subprocess
import urllib.error
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}


def call(method, url, body=None, headers=DEV, content_type="application/json", raw=False):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**headers, "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    return text.decode() if raw else (json.loads(text) if text else None)


def preview(user, admin, roles):
    subprocess.run([f"{HERE}/preview.sh", user, admin, roles], check=True)


def add_field(page, label, kind, options=None):
    form = page.locator("#new-data-field form")
    form.get_by_label("Bezeichnung").fill(label)
    form.get_by_label("Art").select_option(label=kind)
    if options:
        form.get_by_label("Auswahlwerte").fill(options)
    form.get_by_role("button", name="Anlegen").click()
    expect(page.locator("#data-fields-notice")).to_have_text(f"Datenfeld „{label}“ angelegt.")


def use_field(page, label):
    panel = page.locator("#task-data")
    picker = panel.get_by_label("Datenfeld hinzufügen …")
    picker.click()
    picker.fill(label)
    listbox = picker.get_attribute("aria-controls")
    page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(label, exact=True)).first.click()
    return panel.locator(".task-data-row", has_text=label)


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    # 1. The catalog of data fields.
    preview("dev", "false", "everyone,antragsteller")
    page = browser.new_page(viewport={"width": 1760, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#more")
    # Only admins set the working hours (issue #151).
    expect(page.locator('#view-more button[data-view="working-hours"]')).to_be_hidden()
    page.get_by_role("button", name="Datenfelder").click()
    add_field(page, "Urlaubstage", "Zahl")
    add_field(page, "Art", "Auswahl", "Urlaub, Sonderurlaub")
    add_field(page, "Betrag", "Betrag (€)")
    add_field(page, "Beginn", "Datum")
    expect(page.locator("#data-field-list .element-item")).to_have_count(4)
    expect(page.locator("#data-field-list")).to_contain_text("urlaubstage")

    # 2. The tasks of a flow use them, set up in the modeler.
    call("POST", "http://localhost:8080/elements", {"key": "antrag-stellen", "name": "Antrag stellen"})
    process = call("POST", "http://localhost:8080/processes", {"name": "Urlaub mit Daten", "ownerRole": "antragsteller"})
    xml = open(f"{HERE}/leave.bpmn").read()
    call("PUT", f"http://localhost:8080/processes/{process['id']}/draft", xml.encode(), content_type="application/xml")
    page.goto(BASE + "/#processes")
    page.reload()
    page.locator(".process-item", has_text="Urlaub mit Daten").click()
    page.locator('#modeler [data-element-id="Request"]').click()
    expect(page.locator("#task-data")).to_contain_text("Daten dieser Aufgabe")
    days = use_field(page, "Urlaubstage")
    days.get_by_text("Pflicht").click()
    use_field(page, "Art")
    use_field(page, "Betrag")
    use_field(page, "Beginn").get_by_text("Pflicht").click()
    # A new field right here.
    page.locator("#task-data").get_by_role("button", name="Neues Datenfeld").click()
    form = page.locator("#task-data form")
    form.get_by_label("Bezeichnung").fill("Notiz")
    form.get_by_label("Art").select_option(label="Text, mehrzeilig")
    form.get_by_role("button", name="Anlegen").click()
    expect(page.locator("#task-data .task-data-row")).to_have_count(5)
    page.locator("#task-data .task-data-row", has_text="Art").get_by_text("festschreiben").click()
    page.screenshot(path=f"{HERE}/90-task-data-panel.png")

    # The approval shows days and kind and changes the days.
    page.locator('#modeler [data-element-id="Review"]').click()
    # Art is fixed in "Antrag stellen": here it can only be read (#69).
    kind = use_field(page, "Art")
    expect(kind.get_by_label("Verwendung von Art")).to_be_disabled()
    expect(kind.get_by_label("Verwendung von Art")).to_have_value("show")
    expect(kind).to_contain_text("nur lesen – fest ab „Antrag stellen“")
    expect(kind.get_by_text("festschreiben")).to_be_hidden()
    use_field(page, "Urlaubstage").get_by_text("Pflicht").click()
    # Working days for the tasks and the flow's longest way (ADR 22, issue #82).
    page.fill("#task-duration", "2")
    page.press("#task-duration", "Enter")
    page.locator('#modeler [data-element-id="Request"]').click()
    expect(page.locator("#task-duration")).to_have_value("")
    # Hours instead of days (issue #151): 4 of an 8-hour working day.
    page.select_option("#task-duration-unit", "hours")
    page.fill("#task-duration", "4")
    page.press("#task-duration", "Enter")
    expect(page.locator("#flow-duration")).to_have_text("Durchlaufzeit bis zu 2,5 Arbeitstage (2 Aufgaben ohne Zeit)")
    page.screenshot(path=f"{HERE}/92-duration.png")
    page.locator('#modeler [data-element-id="Review"]').click()
    expect(page.locator("#task-duration")).to_have_value("2")
    page.keyboard.press("Control+s")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    draft = call("GET", f"http://localhost:8080/processes/{process['id']}/draft", raw=True)
    # Saved in the standard form (issue #93): a required field is an output that is not optional.
    assert '<bpmn:targetRef>Field_urlaubstage</bpmn:targetRef>' in draft and '<flowy:fixed field="art"' in draft, draft
    assert '<bpmn:dataObject id="Field_urlaubstage"' in draft and "flowy:data" not in draft, draft
    assert "_enter_urlaubstage</bpmn:optionalOutputRefs>" not in draft, draft
    # The field's type and that it is fixed, in words (issue #100).
    assert "Datenfeld „Notiz“ aus dem Katalog (Schlüssel notiz), Art: Text, mehrzeilig." in draft, draft
    assert "Festgeschrieben: Sobald ein Wert erfasst ist" in draft, draft
    assert 'flowy:duration="PT4H"' in draft and "Bearbeitungszeit 4 Stunden (Montag bis Freitag)" in draft, draft
    # Opened again, the standard form shows the same fields, required or not.
    page.reload()
    page.locator(".process-item", has_text="Urlaub mit Daten").click()
    page.locator('#modeler [data-element-id="Request"]').click()
    rows = page.locator("#task-data .task-data-row")
    expect(rows).to_have_count(5)
    expect(rows.filter(has_text="Urlaubstage").get_by_role("checkbox", name="Pflicht")).to_be_checked()
    expect(rows.filter(has_text="Notiz").get_by_role("checkbox", name="Pflicht")).not_to_be_checked()
    expect(rows.filter(has_text="Art").get_by_role("checkbox", name="festschreiben")).to_be_checked()
    page.click("#deploy")
    expect(page.locator("#notice")).to_have_text("Version 1 ist veröffentlicht.")
    # The editor's drawing of the version passes the Store's check and stays with it (ADR 25).
    flow = [p for p in call("GET", "http://localhost:8080/processes") if p["name"] == "Urlaub mit Daten"][0]
    svg = None
    for _ in range(20):
        try:
            svg = call("GET", f"http://localhost:8080/processes/{flow['id']}/versions/1/diagram", raw=True)
            break
        except urllib.error.HTTPError:
            page.wait_for_timeout(250)
    assert svg is not None and "<svg" in svg and "Antrag stellen" in svg and "<!DOCTYPE" not in svg, svg and svg[:200]

    # The data view reads which task uses which field (issue #99): fields as
    # rows, tasks as columns in the order of the flow; not for working in.
    page.locator("#mode-switch label", has_text="Daten").click()
    view = page.locator("#data-view")
    expect(view).to_be_visible()
    expect(view.locator("thead th")).to_have_text(["Datenfeld", "Antrag stellen4 Stunden", "Review request2 Arbeitstage"])
    expect(view.locator("tbody tr")).to_have_count(5)
    days_row = view.locator("tbody tr", has_text="Urlaubstage").locator("td")
    expect(days_row).to_have_text(["erfassenPflicht", "erfassenPflicht"])
    kind_row = view.locator("tbody tr", has_text="Art")
    expect(kind_row.locator("th")).to_contain_text("festgeschrieben")
    expect(kind_row.locator("td")).to_have_text(["erfassen", "anzeigen"])
    expect(view.locator("tbody tr", has_text="Notiz").locator("td")).to_have_text(["erfassen", ""])
    expect(view.locator("input, select, textarea, button")).to_have_count(0)
    page.screenshot(path=f"{HERE}/91-data-view.png")
    page.locator("#mode-switch label", has_text="Diagramm").click()
    expect(view).to_be_hidden()
    expect(page.locator('#modeler [data-element-id="Request"]')).to_be_visible()

    # 3. Entering, showing, fixing.
    instance = call("POST", "http://localhost:8082/instances", {"processId": process["id"]})
    page.goto(BASE + "/#tasks")
    card = page.locator(".task-card", has_text="Antrag stellen")
    expect(card.locator(".task-field")).to_have_count(5)
    # 4 hours are due one working day from today, rounded up (ADR 22, issue #151).
    due = datetime.date.today()
    for _ in range(1):
        due += datetime.timedelta(days=1)
        while due.weekday() >= 5:
            due += datetime.timedelta(days=1)
    expect(card.locator(".due-badge")).to_contain_text("fällig am")
    expect(card.locator(".due-badge")).to_contain_text(due.strftime("%d.%m."))
    card.get_by_label("Urlaubstage").fill("3")
    card.get_by_label("Art").select_option("Urlaub")
    card.get_by_label("Betrag").fill("12.5")
    card.get_by_label("Beginn").fill("2027-01-04")
    card.get_by_label("Notiz").fill("Erste Zeile\nZweite Zeile")
    page.screenshot(path=f"{HERE}/91-task-enter.png", full_page=True)
    card.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_contain_text("Antrag stellen")
    page.close()

    preview("boss", "false", "everyone")
    page = browser.new_page(viewport={"width": 390, "height": 844}, is_mobile=True)
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#tasks")
    card = page.locator(".task-card", has_text="Review request")
    # "Art" is shown, not entered; the days can change.
    expect(card.locator(".task-shown")).to_contain_text("Urlaub")
    expect(card.get_by_label("Art")).to_have_count(0)
    expect(card.get_by_label("Urlaubstage")).to_have_value("3")
    card.get_by_label("Urlaubstage").fill("4")
    card.get_by_text("yes").click()
    page.screenshot(path=f"{HERE}/92-task-show-phone.png", full_page=True)
    card.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_contain_text("Review request")

    # 4. The instance lists every field of the flow and every change.
    page.goto(f"{BASE}/#instance?id={instance['id']}")
    # Still running, so it says when it will likely be done.
    expect(page.locator("#instance-meta")).to_contain_text("voraussichtlich fertig am")
    data = page.locator("#instance-data")
    expect(data.locator(".data-entry")).to_have_count(5)
    expect(data.locator(".data-entry", has_text="Urlaubstage")).to_contain_text("4")
    expect(data.locator(".data-entry", has_text="Betrag")).to_contain_text("12,50 €")
    expect(data.locator(".data-entry", has_text="Beginn")).to_contain_text("04.01.2027")
    expect(data.locator(".data-entry", has_text="Art")).to_contain_text("festgeschrieben")
    expect(page.locator("#instance-history")).to_contain_text("Urlaubstage: 3 → 4")
    browser.close()
    assert not errors, errors
print("DATA OK")
