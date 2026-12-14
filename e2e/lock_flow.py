"""Visibility of flows (ADR 14, issue #73): public, locked (title only, callable), secret; "Jeder" blocks both; admins see conflicts."""
import os
import json
import subprocess
import time
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
LOCKED = f"Geheim {int(time.time())}"
OPEN = f"Offen {int(time.time())}"


def pick(page, selector, label):
    page.click(selector)
    page.fill(selector, label)
    listbox = page.locator(selector).get_attribute("aria-controls")
    page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(label, exact=True)).first.click()


def preview(user, admin, roles):
    subprocess.run([f"{HERE}/preview.sh", user, admin, roles], check=True)


def new_page(browser, errors):
    page = browser.new_page(viewport={"width": 1300, "height": 800})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    return page


def call(method, url, body=None, content_type="application/json", headers=None):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**(headers or DEV), "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    return json.loads(text) if text else None


DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-roles": "everyone,antragsteller"}


def create(page, name, locked):
    page.click("#new-process")
    pick(page, "#new-process-owner", "Antragsteller")
    page.fill("#new-process-name", name)
    if locked:
        page.select_option("#new-process-visibility", "secret")
    page.click("#new-process-form button[type=submit]")
    expect(page.locator("#process-name")).to_have_text(name)


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    preview("dev", "false", "everyone,antragsteller")
    page = new_page(browser, errors)
    create(page, LOCKED, locked=True)
    expect(page.locator("#lock-badge")).to_have_text("Geheim")
    expect(page.locator(".process-item", has_text=LOCKED).locator(".lock-icon")).to_have_count(1)
    page.click("#flow-settings-toggle")
    expect(page.locator("#visibility-secret")).to_be_checked()
    page.screenshot(path=f"{HERE}/70-flow-settings.png")
    page.click("#flow-settings-toggle")

    # An open flow whose lane lets everyone in cannot be locked.
    create(page, OPEN, locked=False)
    expect(page.locator("#lock-badge")).to_be_hidden()
    page.locator("#modeler").click(position={"x": 700, "y": 400})
    page.keyboard.press("Control+s")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    page.evaluate(
        """async () => {
            const list = await (await fetch('/api/store/processes')).json();
            const id = list.find((p) => p.name === %r).id;
            const draft = await (await fetch(`/api/store/processes/${id}/draft`)).text();
            await fetch(`/api/store/processes/${id}/draft`, {
                method: 'PUT', headers: {'content-type': 'application/xml'},
                body: draft.replaceAll('flowy:role="antragsteller"', 'flowy:role="everyone"'),
            });
        }""" % OPEN
    )
    page.reload()
    page.locator(".process-item", has_text=OPEN).click()
    page.click("#flow-settings-toggle")
    page.check("#visibility-locked")
    expect(page.locator("#notice")).to_contain_text("Sperren oder geheim stellen geht nicht")
    expect(page.locator("#problems")).to_be_visible()
    expect(page.locator("#visibility-public")).to_be_checked()
    expect(page.locator("#lock-badge")).to_be_hidden()
    page.screenshot(path=f"{HERE}/71-lock-refused.png")
    page.close()

    # Someone without a role of the flow does not see the secret one.
    preview("bob", "false", "everyone")
    page = new_page(browser, errors)
    expect(page.locator(".process-item", has_text=OPEN)).to_have_count(1)
    expect(page.locator(".process-item", has_text=LOCKED)).to_have_count(0)
    page.close()

    # Locked: everyone sees the title, but cannot open it (issue #73).
    preview("dev", "false", "everyone,antragsteller")
    page = new_page(browser, errors)
    page.locator(".process-item", has_text=LOCKED).click()
    page.click("#flow-settings-toggle")
    page.check("#visibility-locked")
    expect(page.locator("#notice")).to_contain_text("ist jetzt gesperrt: Alle sehen nur den Titel.")
    expect(page.locator("#lock-badge")).to_have_text("Gesperrt")
    page.close()

    preview("bob", "false", "everyone")
    page = new_page(browser, errors)
    item = page.locator(".process-item.title-only", has_text=LOCKED)
    expect(item).to_have_count(1)
    item.click()
    expect(page.locator("#notice")).to_contain_text("Du siehst nur den Titel")
    expect(page.locator("#process-name")).not_to_have_text(LOCKED)
    page.close()

    # A call to a flow that becomes secret: admins see the conflict on "Mehr".
    call("POST", "http://localhost:8080/elements", {"key": "antrag-stellen", "name": "Antrag stellen"})
    xml = open(f"{HERE}/leave.bpmn").read()
    child = call("POST", "http://localhost:8080/processes", {"name": "Laptop", "ownerRole": "antragsteller"})
    call("PUT", f"http://localhost:8080/processes/{child['id']}/draft", xml.encode(), content_type="application/xml")
    call("POST", f"http://localhost:8080/processes/{child['id']}/versions")
    parent = call("POST", "http://localhost:8080/processes", {"name": "Neue Mitarbeiterin", "ownerRole": "antragsteller"})
    calling = xml.replace(
        '<bpmn:userTask id="Payroll" name="Inform payroll" />',
        f'<bpmn:callActivity id="Payroll" name="Laptop bestellen" flowy:process="{child['id']}" />',
    )
    call("PUT", f"http://localhost:8080/processes/{parent['id']}/draft", calling.encode(), content_type="application/xml")
    call("POST", f"http://localhost:8080/processes/{parent['id']}/versions")
    call("PATCH", f"http://localhost:8080/processes/{child['id']}", {"visibility": "secret"})
    preview("root", "true", "everyone")
    page = new_page(browser, errors)
    badge = page.locator("#conflicts-nav-badge")
    expect(badge).to_have_text("1")
    page.locator("#app-nav button[data-view=more]").click()
    page.locator(".menu-item[data-view=conflicts]").click()
    expect(page.locator("#conflict-list")).to_contain_text(
        "„Laptop bestellen“ in „Neue Mitarbeiterin“ ruft „Laptop“ auf, der jetzt geheim ist."
    )
    page.screenshot(path=f"{HERE}/72-conflicts.png")
    page.close()

    # Others have no conflicts page.
    preview("dev", "false", "everyone,antragsteller")
    page = new_page(browser, errors)
    expect(page.locator(".menu-item[data-view=conflicts]")).to_be_hidden()
    expect(page.locator("#conflicts-nav-badge")).to_be_hidden()
    browser.close()
    assert not errors, errors
print("LOCK OK")
