"""#62: a flow starts another flow: modelled in the modeler, started from the task list, results back."""
import os
import json
import re
import subprocess
import time
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}


def call(method, url, body=None, content_type="application/json", raw=False):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    if raw:
        return text.decode()
    return json.loads(text) if text else None


def select(page, task_id):
    """Selects a task; a click on the selected one would deselect it."""
    shape = page.locator(f'#modeler .djs-element[data-element-id="{task_id}"]')
    if "selected" not in (shape.get_attribute("class") or ""):
        shape.click()


subprocess.run([f"{HERE}/preview.sh", "dev", "true", "everyone,antragsteller"], check=True)
call("POST", "http://localhost:8080/data-fields", {"key": "betrag", "label": "Betrag", "type": "text"})
call("POST", "http://localhost:8080/data-fields", {"key": "status", "label": "Status", "type": "text"})
call("POST", "http://localhost:8080/data-fields", {"key": "beginn", "label": "Beginn am", "type": "date"})
call("POST", "http://localhost:8080/data-fields", {"key": "bis", "label": "Bereitstellen bis", "type": "date"})
child = call("POST", "http://localhost:8080/processes", {"name": "Laptop bestellen", "ownerRole": "antragsteller"})
call("PUT", f"http://localhost:8080/processes/{child['id']}/draft", open(f"{HERE}/called.bpmn").read().encode(), content_type="application/xml")
call("POST", f"http://localhost:8080/processes/{child['id']}/versions")
parent = call("POST", "http://localhost:8080/processes", {"name": "Neue Mitarbeiterin", "ownerRole": "antragsteller"})
call("PUT", f"http://localhost:8080/processes/{parent['id']}/draft", open(f"{HERE}/calling.bpmn").read().encode(), content_type="application/xml")

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    page = browser.new_page(viewport={"width": 1400, "height": 1000})
    page.on("pageerror", lambda error: errors.append(str(error)))

    # 1. In the modeler, the plain task becomes "Vorgang starten" of the laptop flow.
    page.goto(BASE + "/#processes")
    page.locator(".process-item", has_text="Neue Mitarbeiterin").click()
    select(page, "Laptop")
    page.locator('.djs-context-pad .entry[data-action="replace"]').click()
    page.locator('.djs-popup .entry[data-id="replace-with-call"]').click()
    bar = page.locator("#call-bar")
    expect(bar).to_be_visible()
    expect(page.locator("#task-bar")).to_be_hidden()
    flow = bar.get_by_label("Flow")
    flow.click()
    flow.fill("Laptop")
    listbox = flow.get_attribute("aria-controls")
    page.locator(f"#{listbox} [role=option]", has_text="Laptop bestellen").click()
    # Issue #84: the task had no name and now carries its flow's.
    expect(page.locator('#modeler .djs-element[data-element-id="Laptop"]')).to_contain_text("Laptop bestellen")
    # It takes as long as the flow it starts (ADR 22): nothing to set by hand.
    expect(page.locator("#duration-derived")).to_have_text("Bearbeitungszeit: bis zu 4 Arbeitstage, so lange dauert „Laptop bestellen“.")
    expect(page.locator("#task-duration")).to_be_hidden()
    expect(page.locator("#flow-duration")).to_have_text("Durchlaufzeit bis zu 4 Arbeitstage (1 Aufgabe ohne Zeit)")
    bar.get_by_text("Datei schreiben").click()
    # What comes back: the status, entered in the laptop flow.
    picker = page.locator("#task-data").get_by_label("Datenfeld hinzufügen …")
    picker.click()
    picker.fill("Status")
    listbox = picker.get_attribute("aria-controls")
    page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text("Status", exact=True)).first.click()
    # Issue #72: "Beginn am" goes over as "Bereitstellen bis", a week earlier.
    send = bar.locator(".call-mappings").first
    send.get_by_role("button", name="+ Zuordnung").click()
    def choose(field, label):
        field.click()
        field.fill(label)
        listbox = field.get_attribute("aria-controls")
        page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(label, exact=True)).first.click()
    here = send.get_by_label("Feld hier")
    here.click()
    here_list = page.locator("#" + here.get_attribute("aria-controls"))
    expect(here_list).to_contain_text("Betrag")
    expect(here_list).not_to_contain_text("Bereitstellen bis")  # not used in this flow (issue #84)
    choose(here, "Beginn am")
    there = send.get_by_label("Feld im gestarteten Flow")
    there.click()
    listbox = page.locator("#" + there.get_attribute("aria-controls"))
    expect(listbox).not_to_contain_text("Status")  # only dates fit a date
    expect(listbox).not_to_contain_text("Beginn am")  # not used by the called flow (issue #84)
    choose(there, "Bereitstellen bis")
    send.get_by_label("Versatz").fill("-7")
    send.get_by_label("Versatz").press("Tab")
    expect(send).to_contain_text("Tage")
    page.screenshot(path=f"{HERE}/120-call-task.png")
    page.keyboard.press("Control+s")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    draft = call("GET", f"http://localhost:8080/processes/{parent['id']}/draft", raw=True)
    for part in ["<bpmn:callActivity", f'calledElement="{child["key"]}"', 'flowy:documents="Datei"', '<bpmn:targetRef>Field_status</bpmn:targetRef>',
                 '<flowy:send from="beginn" to="bis" offset="-7"']:
        assert part in draft, (part, draft)
    # The standard names the called flow by its key, and the process id is this flow's key (issue #98).
    assert "flowy:process" not in draft, draft
    assert f'<bpmn:process id="{parent["key"]}"' in draft, draft
    # The data view shows the call task too, with what goes there and comes back (issue #120).
    page.locator("#mode-switch label", has_text="Daten").click()
    view = page.locator("#data-view")
    expect(view.locator("thead th")).to_have_text(["Datenfeld", "Antrag stellen", "Laptop bestellenbis zu 4 Arbeitstageruft „Laptop bestellen“ auf"])
    expect(view.locator("tbody tr", has_text="Betrag").locator("td")).to_have_text(["erfassen", "übergibt"])
    expect(view.locator("tbody tr", has_text="Beginn am").locator("td")).to_have_text(["erfassen", "übergibt an „Bereitstellen bis“"])
    expect(view.locator("tbody tr", has_text="Status").locator("td")).to_have_text(["", "übergibtkommt zurück"])
    page.screenshot(path=f"{HERE}/121-call-data-view.png")
    page.locator("#mode-switch label", has_text="Diagramm").click()
    assert "die Aufgabe wartet, bis er endet" in draft and "(Versatz -7)" in draft, draft
    page.click("#deploy")
    expect(page.locator("#notice")).to_have_text("Version 1 ist veröffentlicht.")

    # 2. Started: straight to the request; then the call task waits in the list.
    page.click("#start-instance")
    page.click("#start-confirm")
    card = page.locator(".task-card.focused")
    expect(card).to_contain_text("Antrag stellen")
    card.get_by_label("Betrag").fill("1.200 €")
    card.get_by_label("Beginn am").fill("2027-03-01")
    card.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_contain_text("Antrag stellen")
    call_card = page.locator(".task-card.call-card")
    deadline = time.time() + 15
    while time.time() < deadline and call_card.count() == 0:
        time.sleep(1)
        page.reload()
    expect(call_card).to_contain_text("Startet einen eigenen Vorgang „Laptop bestellen“")
    page.screenshot(path=f"{HERE}/121-call-card.png")
    call_card.get_by_role("button", name="„Laptop bestellen“ starten").click()

    # 3. On in the laptop flow, with the amount handed over.
    order = page.locator(".task-card.focused")
    expect(order).to_contain_text("Bestellen")
    expect(order).to_contain_text("1.200 €")
    expect(order).to_contain_text("22.02.2027")
    expect(page.locator(".task-card.call-card")).to_have_count(0)
    order.get_by_label("Status").fill("bestellt")
    order.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_contain_text("Bestellen")

    # 4. The first flow goes on with the result and ends.
    instances = call("GET", "http://localhost:8082/instances?scope=visible")
    first = next(item for item in instances["items"] if item["process"]["name"] == "Neue Mitarbeiterin")
    deadline = time.time() + 20
    while time.time() < deadline and call("GET", f"http://localhost:8082/instances/{first['id']}")["status"] != "completed":
        time.sleep(0.5)
    page.goto(f"{BASE}/#instance?id={first['id']}")
    expect(page.locator("#instance-state")).to_contain_text("abgeschlossen")
    expect(page.locator("#instance-data")).to_contain_text("bestellt")
    history = page.locator("#instance-history")
    expect(history).to_contain_text("Dev hat „Laptop bestellen“ gestartet")
    expect(history).to_contain_text("„Laptop bestellen“ ist fertig, das Ergebnis ist übernommen")
    page.locator("#instance-history").scroll_into_view_if_needed()
    page.screenshot(path=f"{HERE}/122-call-parent.png")

    # 5. The laptop instance links back and has the document handed over.
    history.get_by_role("link", name="Gestarteten Vorgang ansehen").first.click()
    expect(page.locator("#instance-title")).to_have_text(re.compile(r"^Laptop bestellen - dev \d{2}\.\d{2}\.\d{4}$"))
    expect(page.locator("#instance-parent")).to_have_text("Gestartet aus „Neue Mitarbeiterin“")
    expect(page.locator("#instance-documents")).to_contain_text("antrag.txt")
    expect(page.locator("#instance-documents")).to_contain_text("mitgegeben")
    page.screenshot(path=f"{HERE}/123-call-child.png")
    page.locator("#instance-parent a").click()
    expect(page.locator("#instance-title")).to_have_text(re.compile(r"^Neue Mitarbeiterin - "))

    # 6. A draft from before keys names the flow by its Store id; saving it in
    #    the editor names it by key instead (issue #98).
    older = call("POST", "http://localhost:8080/processes", {"name": "Altes Onboarding", "ownerRole": "antragsteller"})
    legacy = draft.replace(f'calledElement="{child["key"]}"', f'flowy:process="{child["id"]}"')
    assert legacy != draft
    call("PUT", f"http://localhost:8080/processes/{older['id']}/draft", legacy.encode(), "application/xml")
    page.goto(f"{BASE}/#processes?id={older['id']}")
    expect(page.locator("#process-name")).to_have_text("Altes Onboarding")
    page.click("#save")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    saved = call("GET", f"http://localhost:8080/processes/{older['id']}/draft", raw=True)
    assert f'calledElement="{child["key"]}"' in saved and "flowy:process" not in saved, saved
    assert f'<bpmn:process id="{older["key"]}"' in saved, saved

    assert not errors, errors
    print("CALL OK")
    browser.close()
