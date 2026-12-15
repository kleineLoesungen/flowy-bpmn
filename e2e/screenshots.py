"""Photographs a small German example for the product page (issue #40).

Run through screenshots.sh, which fills directory and preview first: Anna Berg
leads a team; Max, Lea and Jan ask for holidays. Writes docs/img/*.jpg.
"""
import datetime
import json
import os
import subprocess
import urllib.request

from playwright.sync_api import expect, sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
IMG = os.path.join(HERE, "..", "docs", "img")
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}
BASE = "http://localhost:4173"
DB = os.environ.get("DATABASE_URL", "postgres://flowy:flowy@localhost/flowy")


def person(user, name):
    return {"x-user-id": user, "x-user-name": name, "x-user-roles": "everyone,mitarbeitende"}


ANNA = {**person("anna", "Anna Berg"), "x-user-admin": "true"}


def call(method, url, body=None, headers=ANNA, content_type="application/json"):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**headers, "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    return json.loads(text) if text else None


def holiday_flow():
    """The leave fixture in German, with data fields and durations."""
    xml = open(os.path.join(HERE, "leave.bpmn")).read()
    for old, new in [
        ('name="Staff" flowy:role="antragsteller"', 'name="Mitarbeitende" flowy:role="mitarbeitende"'),
        ('name="Vorgesetzter des Erstellers"', 'name="Vorgesetzte"'),
        ('name="Holiday wanted"', 'name="Urlaub gewünscht"'),
        ('<bpmn:userTask id="Request" name="Antrag stellen" flowy:element="antrag-stellen" />',
         '<bpmn:userTask id="Request" name="Urlaub beantragen" flowy:duration="1"><bpmn:extensionElements>'
         '<flowy:data field="beginn" required="true" /><flowy:data field="ende" required="true" />'
         '<flowy:data field="art" required="true" /><flowy:data field="notiz" /></bpmn:extensionElements></bpmn:userTask>'),
        ('<bpmn:userTask id="Review" name="Review request" />',
         '<bpmn:userTask id="Review" name="Antrag prüfen" flowy:duration="2"><bpmn:extensionElements>'
         '<flowy:data field="beginn" use="show" /><flowy:data field="ende" use="show" />'
         '<flowy:data field="art" use="show" /><flowy:data field="notiz" use="show" /></bpmn:extensionElements></bpmn:userTask>'),
        ('name="Approved?"', 'name="Genehmigt?"'),
        ('name="Rejected"', 'name="Abgelehnt"'),
        ('<bpmn:userTask id="Calendar" name="Enter in team calendar" />',
         '<bpmn:userTask id="Calendar" name="Im Teamkalender eintragen" flowy:duration="1" />'),
        ('<bpmn:userTask id="Payroll" name="Inform payroll" />',
         '<bpmn:userTask id="Payroll" name="Lohnbüro informieren" flowy:duration="2"><bpmn:extensionElements>'
         '<flowy:data field="beginn" use="show" /><flowy:data field="ende" use="show" /></bpmn:extensionElements></bpmn:userTask>'),
        ('name="Approved"', 'name="Genehmigt"'),
        ('name="no"', 'name="nein"'),
        ('name="yes"', 'name="ja"'),
        ("Annotations are fine.", "Mindestens zwei Wochen vorher beantragen."),
    ]:
        assert old in xml, old
        xml = xml.replace(old, new)
    return xml


def seed():
    for field in [
        {"key": "beginn", "label": "Erster Urlaubstag", "type": "date"},
        {"key": "ende", "label": "Letzter Urlaubstag", "type": "date"},
        {"key": "art", "label": "Art", "type": "choice", "options": ["Erholungsurlaub", "Sonderurlaub", "Gleitzeit"]},
        {"key": "notiz", "label": "Notiz", "type": "long-text"},
    ]:
        call("POST", "http://localhost:8080/data-fields", field)
    flow = call("POST", "http://localhost:8080/processes", {"name": "Urlaubsantrag", "ownerRole": "mitarbeitende"})
    call("PUT", f"http://localhost:8080/processes/{flow['id']}/draft", holiday_flow().encode(), content_type="application/xml")
    call("POST", f"http://localhost:8080/processes/{flow['id']}/versions")
    for name in ["Laptop bestellen", "Reisekosten abrechnen", "Neue Mitarbeiterin"]:
        call("POST", "http://localhost:8080/processes", {"name": name, "ownerRole": "mitarbeitende"})

    today = datetime.date.today()
    instances = {}
    for user, name, start, days, kind, note in [
        ("max", "Max Keller", 14, 5, "Erholungsurlaub", "Familienbesuch in Hamburg"),
        ("lea", "Lea Wolf", 30, 2, "Sonderurlaub", "Umzug"),
        ("jan", "Jan Roth", 45, 10, "Erholungsurlaub", ""),
    ]:
        headers = person(user, name)
        instance = call("POST", "http://localhost:8082/instances", {"processId": flow["id"]}, headers)
        task = [t for t in call("GET", "http://localhost:8082/tasks", headers=headers) if t["instanceId"] == instance["id"]][0]
        begin = today + datetime.timedelta(days=start)
        values = {"beginn": begin.isoformat(), "ende": (begin + datetime.timedelta(days=days)).isoformat(), "art": kind}
        if note:
            values["notiz"] = note
        call("POST", f"http://localhost:8082/tasks/{task['id']}/complete", {"values": values}, headers)
        instances[user] = instance["id"]
    # Lea's waits since last week, Jan's is due today: the badges show both.
    for user, due in [("lea", today - datetime.timedelta(days=3)), ("jan", today)]:
        subprocess.run(["psql", DB, "-q", "-c",
                        f"UPDATE engine.tasks SET due_on = '{due}' WHERE instance_id = '{instances[user]}' AND completed_at IS NULL"],
                       check=True)
    return instances["max"]


def shoot(page, name, height=None, width=None):
    """Saves what the page shows, or its top left `width` × `height` pixels."""
    page.wait_for_timeout(600)
    size = page.viewport_size
    clip = {"x": 0, "y": 0, "width": width or size["width"], "height": height or size["height"]} if height or width else None
    page.screenshot(path=os.path.join(IMG, f"{name}.jpg"), type="jpeg", quality=82, clip=clip)


def main():
    max_instance = seed()
    os.makedirs(IMG, exist_ok=True)
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
        page = browser.new_page(viewport={"width": 1440, "height": 860}, color_scheme="light")

        page.goto(f"{BASE}/#tasks")
        expect(page.locator(".task-card")).to_have_count(3)
        shoot(page, "aufgaben")

        # Without the list of flows the diagram gets room; the editor fits it
        # when it opens a flow, so open it again.
        page.goto(f"{BASE}/#processes")
        page.locator(".process-item", has_text="Urlaubsantrag").click()
        page.locator("#flows-pin").click()
        page.reload()
        page.locator(".process-item", has_text="Urlaubsantrag").click()
        expect(page.locator("#flow-duration")).to_be_visible()
        page.locator('#modeler [data-element-id="Review"]').click()
        shoot(page, "flow", 560)

        page.locator("#panel-pin").click()
        page.locator("#mode-switch label").nth(1).click()
        expect(page.locator("#data-view table")).to_be_visible()
        shoot(page, "daten", 440, 960)

        page.goto(f"{BASE}/#instance?id={max_instance}")
        expect(page.locator("#instance-meta")).to_contain_text("voraussichtlich")
        shoot(page, "vorgang")

        phone = browser.new_page(viewport={"width": 390, "height": 760}, is_mobile=True, has_touch=True, device_scale_factor=2)
        phone.goto(f"{BASE}/#tasks")
        expect(phone.locator(".task-card")).to_have_count(3)
        shoot(phone, "handy")
        browser.close()


if __name__ == "__main__":
    main()
