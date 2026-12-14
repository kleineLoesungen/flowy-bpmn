"""#80: role tasks are assigned to a member of the role; the tasks page filters and highlights them."""
import json
import os
import subprocess
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {}
BASE = "http://localhost:4173"
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}


def call(method, url, body=None, content_type="application/json"):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    return json.loads(text) if text else None


call("POST", "http://localhost:8080/elements", {"key": "antrag-stellen", "name": "Antrag stellen"})
process = call("POST", "http://localhost:8080/processes", {"name": "Urlaub", "ownerRole": "antragsteller"})
xml = open(f"{HERE}/leave.bpmn").read().encode()
call("PUT", f"http://localhost:8080/processes/{process['id']}/draft", xml, content_type="application/xml")
call("POST", f"http://localhost:8080/processes/{process['id']}/versions")
instance = call("POST", "http://localhost:8082/instances", {"processId": process["id"], "name": "Urlaub Ostern"})


def tasks_page(browser, user, errors):
    subprocess.run([f"{HERE}/preview.sh", user, "false", "everyone,antragsteller"], check=True)
    page = browser.new_page(viewport={"width": 1200, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#tasks")
    return page


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    # 1. Bob takes the task: it stands out and shows under "Mir zugewiesen".
    page = tasks_page(browser, "bob", errors)
    card = page.locator(".task-card", has_text="Antrag stellen")
    expect(card.locator(".task-assignment")).to_contain_text("Niemand zugewiesen")
    expect(page.locator("[data-filter-count=unassigned]")).to_have_text("1")
    card.get_by_role("button", name="Mir zuweisen").click()
    expect(page.locator("#tasks-notice")).to_contain_text("ist jetzt Bob zugewiesen")
    card = page.locator(".task-card.assigned-to-me", has_text="Antrag stellen")
    expect(card.locator(".assigned-badge")).to_have_text("Dir zugewiesen")
    page.locator("#task-filter").get_by_text("Mir zugewiesen").click()
    expect(page.locator(".task-card")).to_have_count(1)
    page.locator("#task-filter").get_by_text("Nicht zugewiesen").click()
    expect(page.locator(".task-card")).to_have_count(0)
    expect(page.locator("#task-list")).to_contain_text("Keine Aufgaben in dieser Auswahl.")
    page.locator("#task-filter").get_by_text("Alle").click()

    # 2. Bob gives it to Dev, a member of the role too; Bob still sees it.
    card = page.locator(".task-card", has_text="Antrag stellen")
    card.get_by_role("button", name="Zuweisen an …").click()
    person = card.get_by_label("„Antrag stellen“ zuweisen an")
    person.fill("Dev")
    page.locator("#" + person.get_attribute("aria-controls")).get_by_role("option", name="Dev").click()
    expect(page.locator("#tasks-notice")).to_contain_text("ist jetzt Dev zugewiesen")
    expect(card.locator(".task-assignment")).to_contain_text("Zugewiesen an Dev")
    page.screenshot(path=f"{HERE}/130-assigned.png")
    page.close()

    # 3. Dev sees it as hers, may hand it back; the instance tells the story.
    page = tasks_page(browser, "dev", errors)
    card = page.locator(".task-card.assigned-to-me", has_text="Antrag stellen")
    expect(card.locator(".assigned-badge")).to_have_text("Dir zugewiesen")
    page.goto(f"{BASE}/#instance?id={instance['id']}")
    expect(page.locator("#view-instance")).to_contain_text("Zugewiesen an Dev")
    history = page.locator("#instance-history")
    expect(history).to_contain_text("hat „Antrag stellen“ Bob zugewiesen")
    expect(history).to_contain_text("hat „Antrag stellen“ Dev zugewiesen")
    page.goto(BASE + "/#tasks")
    card = page.locator(".task-card", has_text="Antrag stellen")
    card.get_by_role("button", name="Zuweisung aufheben").click()
    expect(page.locator("#tasks-notice")).to_contain_text("ist niemandem mehr zugewiesen")
    expect(card.locator(".task-assignment")).to_contain_text("Niemand zugewiesen")

    browser.close()
    assert not errors, errors
print("ASSIGN OK")
