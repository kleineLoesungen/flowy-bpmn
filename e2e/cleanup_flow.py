"""#66: deleting into the trash, hints for deleted entries in use, restoring; "Mehr" split in Benutzer and App."""
import os
import json
import re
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


subprocess.run([f"{HERE}/preview.sh", "dev", "true", "everyone,antragsteller"], check=True)
call("POST", "http://localhost:8080/elements", {"key": "antrag-stellen", "name": "Antrag stellen"})
call("POST", "http://localhost:8080/data-fields", {"key": "notiz", "label": "Notiz", "type": "text"})
call("POST", "http://localhost:8080/tags", {"key": "alt", "name": "Alt"})
process = call("POST", "http://localhost:8080/processes", {"name": "Urlaub", "ownerRole": "antragsteller"})
call("PUT", f"http://localhost:8080/processes/{process['id']}/draft", open(f"{HERE}/leave.bpmn").read().encode(), content_type="application/xml")
call("POST", f"http://localhost:8080/processes/{process['id']}/versions")
instance = call("POST", "http://localhost:8082/instances", {"processId": process["id"]})
call("POST", f"http://localhost:8082/instances/{instance['id']}/cancel", {})

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    page = browser.new_page(viewport={"width": 1300, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("dialog", lambda dialog: dialog.accept())

    # "Mehr" is split into the user's own settings and the app's.
    page.goto(BASE + "/#more")
    expect(page.locator("#view-more .menu-heading")).to_have_text(["Benutzer", "App"])
    page.screenshot(path=f"{HERE}/96-more.png")

    # Admins delete catalog entries; the element is still used by a flow.
    page.get_by_role("button", name="Elemente").click()
    page.get_by_role("button", name="Antrag stellen löschen").click()
    expect(page.locator("#elements-notice")).to_have_text("„Antrag stellen“ liegt im Papierkorb.")
    expect(page.locator("#element-list .element-item")).to_have_count(0)
    page.goto(BASE + "/#data-fields")
    page.get_by_role("button", name="Notiz löschen").click()
    expect(page.locator("#data-fields-notice")).to_contain_text("Papierkorb")
    page.goto(BASE + "/#tags")
    page.get_by_role("button", name="Alt löschen").click()
    expect(page.locator("#tags-notice")).to_contain_text("Papierkorb")

    # An ended instance goes to the trash from its page.
    page.goto(f"{BASE}/#instance?id={instance['id']}")
    page.get_by_role("button", name="Vorgang löschen").click()
    expect(page).to_have_url(BASE + "/#instances?deleted=1")
    expect(page.locator("#instances-notice")).to_have_text("Der Vorgang liegt im Papierkorb.")

    # The trash lists all four; the element waits for its flow.
    page.goto(BASE + "/#more")
    page.get_by_role("button", name="Papierkorb").click()
    trash = page.locator("#trash-list")
    expect(trash.locator(".trash-item")).to_have_count(4)
    expect(trash.locator(".trash-item", has_text="Antrag stellen")).to_contain_text("noch in einem Flow")
    expect(trash.locator(".trash-item", has_text="Notiz")).to_contain_text("endgültig weg ab")
    page.screenshot(path=f"{HERE}/97-trash.png", full_page=True)
    trash.get_by_role("button", name="Notiz: Wiederherstellen").click()
    expect(page.locator("#trash-notice")).to_have_text("„Notiz“ ist wiederhergestellt.")
    expect(trash.locator(".trash-item")).to_have_count(3)
    trash.get_by_role("button", name=re.compile(r"^Urlaub - .*: Wiederherstellen$")).click()
    expect(trash.locator(".trash-item")).to_have_count(2)
    page.goto(f"{BASE}/#instance?id={instance['id']}")
    expect(page.locator("#instance-title")).to_have_text(re.compile(r"^Urlaub - "))

    # The flow keeps working; checking hints at the deleted element.
    page.goto(BASE + "/#processes")
    page.reload()
    page.locator(".process-item", has_text="Urlaub").click()
    page.select_option("#version-select", "draft")
    page.click("#check")
    expect(page.locator("#notice")).to_contain_text("Keine Probleme")
    expect(page.locator("#problems-title")).to_have_text("1 Hinweis")
    expect(page.locator("#problems")).to_contain_text("gelöscht")
    browser.close()
    assert not errors, errors
print("CLEANUP OK")
