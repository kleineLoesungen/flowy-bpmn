"""Start a leave request, complete it, approve as deputy of the supervisor, book as HR."""
import os
import json
import subprocess
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

def pick(page, selector, label):
    """Chooses `label` in a search picker: type it, then click the exact entry."""
    page.click(selector)
    page.fill(selector, label)
    listbox = page.locator(selector).get_attribute("aria-controls")
    page.locator(f"#{listbox} [role=option]").filter(has=page.get_by_text(label, exact=True)).first.click()


def go(page, view):
    """Opens a view from the bottom bar, or from "Mehr"."""
    if view in ("elements", "deputies", "roles"):
        page.click('#app-nav button[data-view="more"]')
        page.click(f'.menu-item[data-view="{view}"]')
    else:
        page.click(f'#app-nav button[data-view="{view}"]')


BASE = "http://localhost:4173"


def preview(user, admin, roles):
    subprocess.run([f"{HERE}/preview.sh", user, admin, roles], check=True)


def page_for(browser, errors, user, roles):
    preview(user, "false", roles)
    page = browser.new_page(viewport={"width": 1300, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(BASE + "/#processes")
    return page


def tasks_page(page):
    go(page, "tasks")
    expect(page.locator("#view-tasks")).to_be_visible()


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []

    # Dev starts and does the first task; search finds the process by its element.
    page = page_for(browser, errors, "dev", "everyone,antragsteller")
    page.fill("#process-search", "antrag stellen")
    expect(page.locator(".process-item")).to_have_count(1)
    expect(page.locator("#filter-element")).to_have_count(0)
    page.fill("#process-search", "")
    pick(page, "#filter-role", "Antragsteller")
    expect(page.locator(".process-item")).to_have_count(1)
    pick(page, "#filter-role", "Alle Rollen")
    page.locator(".process-item", has_text="Urlaubsantrag").click()
    expect(page.locator("#start-instance")).to_be_visible()
    page.click("#start-instance")
    # Issue #83: an optional name; the default is "<flow> - <creator> <date>".
    page.click("#start-confirm")
    # Straight to the first own task (#69).
    expect(page.locator("#tasks-notice")).to_have_text("Gestartet. Das hier ist deine erste Aufgabe.")
    expect(page.locator(".task-card.focused")).to_contain_text("Antrag stellen")
    assert "#tasks?task=" in page.url, page.url
    tasks_page(page)
    card = page.locator(".task-card")
    expect(card).to_have_count(1)
    expect(card).to_contain_text("Für die Rolle Antragsteller")
    expect(card).to_contain_text("gestartet von Dev")
    card.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_have_text("„Antrag stellen“ ist erledigt.")
    expect(page.locator("#task-list")).to_have_text("Keine offenen Aufgaben.")
    go(page, "instances")
    expect(page.locator(".instance-item")).to_contain_text("offen: Review request (Boss)")
    page.close()

    # Boss is away; Dora stands in today.
    req = urllib.request.Request(
        "http://localhost:8081/directory/me/deputies",
        data=json.dumps({"deputyId": "dora", "from": "2026-01-01T00:00:00Z", "until": "2027-12-31T00:00:00Z"}).encode(),
        headers={"x-user-id": "boss", "x-user-roles": "everyone", "content-type": "application/json"},
        method="POST",
    )
    assert urllib.request.urlopen(req).status == 201

    page = page_for(browser, errors, "boss", "everyone")
    tasks_page(page)
    card = page.locator(".task-card")
    expect(card).to_contain_text("Für dich als Vorgesetzten")
    expect(card.locator("legend")).to_have_text("Approved?")
    page.close()

    page = page_for(browser, errors, "dora", "everyone")
    tasks_page(page)
    card = page.locator(".task-card")
    expect(card).to_contain_text("Als Vertretung für Boss")
    # The browser asks for a path before sending.
    card.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_be_hidden()
    card.get_by_label("yes").check()
    page.screenshot(path=f"{HERE}/18-approval.png")
    card.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_have_text("„Review request“ ist erledigt.")
    # Parallel: both tasks of the supervisor's lane are open at once.
    expect(page.locator(".task-card")).to_have_count(2)
    for name in ["Enter in team calendar", "Inform payroll"]:
        page.locator(".task-card", has_text=name).get_by_role("button", name="Erledigt").click()
        expect(page.locator("#tasks-notice")).to_have_text(f"„{name}“ ist erledigt.")
    expect(page.locator("#task-list")).to_have_text("Keine offenen Aufgaben.")
    page.close()

    page = page_for(browser, errors, "dev", "everyone,antragsteller")
    tasks_page(page)
    go(page, "instances")
    expect(page.locator(".instance-item")).to_contain_text("abgeschlossen am")
    page.screenshot(path=f"{HERE}/19-done.png")
    # The flow tells how long its cases and tasks really took (issue #145):
    # seconds of working time, below a day in hours (issue #152).
    go(page, "processes")
    page.locator(".process-item", has_text="Urlaubsantrag").click()
    expect(page.locator("#flow-average")).to_have_text("im Schnitt 0 Stunden (aus 1 Vorgang)")
    page.locator('#modeler [data-element-id="Request"]').click()
    expect(page.locator("#task-average")).to_have_text("Im Schnitt 0 Stunden, aus 1 Durchlauf.")
    page.screenshot(path=f"{HERE}/19b-run-times.png")
    browser.close()
    assert not errors, errors
print("ENGINE OK")
